// SCStream configuration, retiming, sample output, and finalization for screen_rec_mac.m.
#import "screen_self_filter.h"
#import "hex_overlay_sharing.h"

static uint64_t g_stop_capture_timeout_ns = 6ULL * NSEC_PER_SEC;
static uint64_t g_finish_writing_timeout_ns = 20ULL * NSEC_PER_SEC;

static void hex_screen_rec_configure_writer(AVAssetWriter *writer) {
    // Write directly to recording.mp4 in 10 s fragments instead of staging through
    // a .sb-* scratch file and rewriting the full movie during finishWriting.
    writer.shouldOptimizeForNetworkUse = NO;
    writer.movieFragmentInterval = CMTimeMakeWithSeconds(10, 1);
}

static CMSampleBufferRef hex_rec_copy_shifted_buffer(CMSampleBufferRef sbuf, double shiftSec) {
    if (CMSampleBufferGetNumSamples(sbuf) <= 0) return NULL;
    CMSampleTimingInfo info;
    if (CMSampleBufferGetSampleTimingInfo(sbuf, 0, &info) != noErr) return NULL;
    if (!CMTIME_IS_VALID(info.presentationTimeStamp)) return NULL;
    int32_t timescale = info.presentationTimeStamp.timescale > 0 ? info.presentationTimeStamp.timescale : 1000000000;
    CMTime pts = CMTimeSubtract(info.presentationTimeStamp, CMTimeMakeWithSeconds(shiftSec, timescale));
    if (!CMTIME_IS_VALID(pts)) return NULL;
    if (CMTimeCompare(pts, kCMTimeZero) < 0) pts = kCMTimeZero;
    info.presentationTimeStamp = pts;
    info.decodeTimeStamp = kCMTimeInvalid;
    CMSampleBufferRef out = NULL;
    return (CMSampleBufferCreateCopyWithNewTiming(kCFAllocatorDefault, sbuf, 1, &info, &out) == noErr) ? out : NULL;
}

@implementation HexScreenRecorder (Stream)
- (void)configureWithContent:(SCShareableContent *)content {
    if (![self stillStartingOwner]) return;
    SCContentFilter *filter = nil; CGRect localRect = CGRectZero; BOOL hasSourceRect = NO; pid_t selfPid = getpid();
    NSSet<NSNumber *> *allowedSelf = ssf_capturable_self_window_ids();
    if (_mode == 1) {
        SCWindow *target = nil;
        for (SCWindow *win in content.windows) {
            if (win.windowID == (CGWindowID)_wid &&
                (win.owningApplication.processID != selfPid ||
                 ssf_is_capturable_self_window((uint32_t)win.windowID, allowedSelf))) { target = win; break; }
        }
        if (!target) { hex_rec_set_error("Target window not found", NO); [self abortStartupWithFailed:YES]; return; }
        _captureRect = target.frame;
        filter = [[SCContentFilter alloc] initWithDesktopIndependentWindow:target];
    } else {
        SCDisplay *display = nil;
        if (_mode == 0) {
            if (_wid != 0) {
                for (SCDisplay *d in content.displays) if (d.displayID == (CGDirectDisplayID)_wid) { display = d; break; }
            } else {
                CGDirectDisplayID mainId = CGMainDisplayID();
                for (SCDisplay *d in content.displays) if (d.displayID == mainId) { display = d; break; }
                if (!display) display = content.displays.firstObject;
            }
        } else {
            CGRect area = CGRectMake(_ax, _ay, _aw, _ah);
            if (_aw <= 0.0 || _ah <= 0.0) { hex_rec_set_error("Invalid recording area dimensions", NO); [self abortStartupWithFailed:YES]; return; }
            if (_wid != 0) {
                for (SCDisplay *d in content.displays) if (d.displayID == (CGDirectDisplayID)_wid) { display = d; break; }
            } else {
                double bestArea = 0.0;
                for (SCDisplay *d in content.displays) {
                    CGRect r = CGRectIntersection(d.frame, area);
                    if (!CGRectIsNull(r) && !CGRectIsEmpty(r)) {
                        double a = (double)r.size.width * (double)r.size.height;
                        if (a > bestArea) { bestArea = a; display = d; }
                    }
                }
            }
            if (!display) { hex_rec_set_error("Target display not found for recording area", NO); [self abortStartupWithFailed:YES]; return; }
            CGRect inter = CGRectIntersection(area, display.frame);
            if (!CGRectIsNull(inter) && !CGRectIsEmpty(inter)) localRect = CGRectOffset(inter, -display.frame.origin.x, -display.frame.origin.y);
            else if (_ax >= 0.0 && _ay >= 0.0 && _ax + _aw <= (double)display.width + 0.5 && _ay + _ah <= (double)display.height + 0.5) localRect = area;
            else { hex_rec_set_error("Recording area is outside the target display", NO); [self abortStartupWithFailed:YES]; return; }
            hasSourceRect = YES;
        }
        if (!display) { hex_rec_set_error("Target display not found", NO); [self abortStartupWithFailed:YES]; return; }
        _captureRect = hasSourceRect ? CGRectOffset(localRect, display.frame.origin.x, display.frame.origin.y) : display.frame;
        if (_mode == 2) {
            BOOL showFrame = NO;
            pthread_mutex_lock(&g_rec_mu);
            showFrame = (g_rec == self && g_state == HEX_REC_STARTING && !g_cancel_latched && !_finishInitiated);
            pthread_mutex_unlock(&g_rec_mu);
            if (showFrame) raf_show(display.displayID, _captureRect);
        }
        NSMutableArray<SCWindow *> *excluded = [NSMutableArray array];
        BOOL showOverlays = hg_overlay_show_in_recordings();
        for (SCWindow *win in content.windows) {
            BOOL capSelf = ssf_is_capturable_self_window((uint32_t)win.windowID, allowedSelf);
            if (hex_screen_rec_should_exclude_window(win.owningApplication.processID, selfPid,
                                                     capSelf, win.title, showOverlays)) {
                [excluded addObject:win];
            }
        }
        filter = [[SCContentFilter alloc] initWithDisplay:display excludingWindows:excluded];
    }
    if (!filter) { hex_rec_set_error("Failed to create screen capture filter", NO); [self abortStartupWithFailed:YES]; return; }
    hex_cam_pip_set_selection_rect(_captureRect.origin.x, _captureRect.origin.y,
                                   _captureRect.size.width, _captureRect.size.height);
    double scale = _scale1x ? 1.0 : (double)filter.pointPixelScale; if (!(scale > 0.0)) scale = 1.0;
    double srcW = hasSourceRect ? localRect.size.width * scale : filter.contentRect.size.width * scale;
    double srcH = hasSourceRect ? localRect.size.height * scale : filter.contentRect.size.height * scale;
    if (!isfinite(srcW) || !isfinite(srcH) || !(srcW > 0.0) || !(srcH > 0.0)) {
        hex_rec_set_error("Invalid capture source dimensions", NO);
        [self abortStartupWithFailed:YES]; return;
    }
    uint32_t sw = (srcW >= (double)UINT32_MAX) ? UINT32_MAX : (uint32_t)fmax(1.0, round(srcW));
    uint32_t sh = (srcH >= (double)UINT32_MAX) ? UINT32_MAX : (uint32_t)fmax(1.0, round(srcH));
    uint32_t mh = (_maxHeight > (uint64_t)UINT32_MAX) ? UINT32_MAX : (uint32_t)_maxHeight;
    uint32_t fitW = 0, fitH = 0;
    hex_screen_rec_fit_size(sw, sh, mh, &fitW, &fitH);
    hex_screen_rec_cap_codec(fitW, fitH, _hevc ? 1 : 0, &fitW, &fitH);
    if (fitW == 0 || fitH == 0) {
        hex_rec_set_error("Computed output dimensions are empty", NO);
        [self abortStartupWithFailed:YES]; return;
    }
    size_t outW = (size_t)fitW, outH = (size_t)fitH;
    int fpsInt = (_fps == 24) ? 24 : ((_fps == 60) ? 60 : 30);
    if (_capMic != 0) {
        AVAuthorizationStatus auth = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        if (auth != AVAuthorizationStatusAuthorized) {
            fprintf(stderr, "[blood-hex] screen_rec: microphone permission not authorized (status=%ld); disabling microphone capture\n", (long)auth);
            _capMic = 0;
        }
    }
    SCStreamConfiguration *cfg = [[SCStreamConfiguration alloc] init];
    cfg.width = outW; cfg.height = outH; cfg.minimumFrameInterval = CMTimeMake(1, fpsInt);
    cfg.pixelFormat = kCVPixelFormatType_32BGRA; cfg.queueDepth = 6; cfg.showsCursor = YES;
    cfg.scalesToFit = YES;
    cfg.colorSpaceName = kCGColorSpaceSRGB;
    if (_mode == 1) {
        if (@available(macOS 14.0, *)) cfg.ignoreShadowsSingleWindow = YES;
    }
    cfg.capturesAudio = (_capSys != 0); cfg.excludesCurrentProcessAudio = YES; cfg.sampleRate = 48000; cfg.channelCount = 2;
    BOOL micAvailable = NO;
    if (@available(macOS 15.0, *)) {
        cfg.captureMicrophone = (_capMic != 0);
        micAvailable = YES;
        if (_capMic != 0) {
            char uidBuf[256];
            pthread_mutex_lock(&g_rec_mu);
            memcpy(uidBuf, g_mic_uid, sizeof(uidBuf));
            pthread_mutex_unlock(&g_rec_mu);
            uidBuf[sizeof(uidBuf) - 1u] = '\0';
            if (uidBuf[0] != '\0') {
                NSString *uidStr = [NSString stringWithUTF8String:uidBuf];
                AVCaptureDevice *dev = (uidStr.length > 0u) ? [AVCaptureDevice deviceWithUniqueID:uidStr] : nil;
                if (dev && [dev hasMediaType:AVMediaTypeAudio]) {
                    cfg.microphoneCaptureDeviceID = uidStr;
                }
            }
        }
    }
    if (_capMic != 0 && !micAvailable) {
        hex_rec_set_error("Microphone capture requires macOS 15.0 or later", NO);
        [self abortStartupWithFailed:YES]; return;
    }
    if (hasSourceRect) cfg.sourceRect = localRect;
    NSError *err = nil;
    AVAssetWriter *writer = [[AVAssetWriter alloc] initWithURL:_tempURL fileType:AVFileTypeMPEG4 error:&err];
    if (!writer) {
        hex_rec_fmt_error("Failed to create asset writer", err, NO);
        [self abortStartupWithFailed:YES]; return;
    }
    hex_screen_rec_configure_writer(writer);
    _writer = writer;
    uint32_t qual = atomic_load_explicit(&g_rec_quality, memory_order_acquire);
    double qScale = (qual == 0u) ? 0.6 : ((qual == 2u) ? 1.6 : 1.0);
    int64_t maxBitrate = (qual == 2u) ? 60000000 : ((qual == 0u) ? 25000000 : 40000000);
    double factor = (_hevc ? 0.10 : 0.16) * qScale;
    int64_t bitrate = (int64_t)llround((double)outW * (double)outH * (double)fpsInt * factor);
    if (bitrate < 2000000) bitrate = 2000000;
    if (bitrate > maxBitrate) bitrate = maxBitrate;
    NSMutableDictionary *comp = [@{
        AVVideoAverageBitRateKey: @(bitrate),
        AVVideoExpectedSourceFrameRateKey: @(fpsInt),
        AVVideoMaxKeyFrameIntervalKey: @(fpsInt * 2),
        AVVideoAllowFrameReorderingKey: @NO,
    } mutableCopy];
    if (!_hevc) comp[AVVideoProfileLevelKey] = AVVideoProfileLevelH264HighAutoLevel;
    NSDictionary *colorProps = @{
        AVVideoColorPrimariesKey: AVVideoColorPrimaries_ITU_R_709_2,
        AVVideoTransferFunctionKey: AVVideoTransferFunction_ITU_R_709_2,
        AVVideoYCbCrMatrixKey: AVVideoYCbCrMatrix_ITU_R_709_2,
    };
    NSDictionary *vset = @{
        AVVideoCodecKey: (_hevc ? AVVideoCodecTypeHEVC : AVVideoCodecTypeH264),
        AVVideoWidthKey: @(outW),
        AVVideoHeightKey: @(outH),
        AVVideoColorPropertiesKey: colorProps,
        AVVideoCompressionPropertiesKey: comp,
    };
    if (![writer canApplyOutputSettings:vset forMediaType:AVMediaTypeVideo]) {
        hex_rec_set_error_ns([NSString stringWithFormat:@"Unsupported video output settings (%zux%zu %s)",
                              outW, outH, _hevc ? "HEVC" : "H.264"], NO);
        [self abortStartupWithFailed:YES]; return;
    }
    AVAssetWriterInput *vin = nil;
    @try {
        vin = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeVideo outputSettings:vset sourceFormatHint:nil];
    } @catch (NSException *ex) {
        hex_rec_set_error_ns([NSString stringWithFormat:@"Failed to create video input: %@ (%@)",
                              ex.name ?: @"NSException", ex.reason ?: @""], NO);
        [self abortStartupWithFailed:YES]; return;
    }
    if (!vin) { hex_rec_set_error("Failed to create video writer input", NO); [self abortStartupWithFailed:YES]; return; }
    vin.expectsMediaDataInRealTime = YES;
    if (![writer canAddInput:vin]) {
        hex_rec_set_error("Asset writer cannot add video input", NO);
        [self abortStartupWithFailed:YES]; return;
    }
    [writer addInput:vin]; _videoInput = vin;
    AudioChannelLayout acl;
    memset(&acl, 0, sizeof(acl));
    acl.mChannelLayoutTag = kAudioChannelLayoutTag_Stereo;
    NSData *aclData = [NSData dataWithBytes:&acl length:sizeof(acl)];
    NSDictionary *aset = @{
        AVFormatIDKey: @(kAudioFormatMPEG4AAC),
        AVSampleRateKey: @48000,
        AVNumberOfChannelsKey: @2,
        AVEncoderBitRateKey: @128000,
        AVChannelLayoutKey: aclData,
    };
    if (_capSys != 0) {
        AVAssetWriterInput *ain = nil;
        @try {
            ain = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:aset sourceFormatHint:nil];
        } @catch (NSException *ex) {
            hex_rec_set_error_ns([NSString stringWithFormat:@"Failed to create system audio input: %@ (%@)",
                                  ex.name ?: @"NSException", ex.reason ?: @""], NO);
            [self abortStartupWithFailed:YES]; return;
        }
        if (!ain) { hex_rec_set_error("Failed to create system audio input", NO); [self abortStartupWithFailed:YES]; return; }
        ain.expectsMediaDataInRealTime = YES;
        hex_set_track_name(ain, @"System audio");
        if (![writer canAddInput:ain]) {
            hex_rec_set_error("Asset writer cannot add system audio input", NO);
            [self abortStartupWithFailed:YES]; return;
        }
        [writer addInput:ain]; _sysAudioInput = ain;
    }
    if (_capMic != 0) {
        AVAssetWriterInput *micIn = nil;
        @try {
            micIn = [AVAssetWriterInput assetWriterInputWithMediaType:AVMediaTypeAudio outputSettings:aset sourceFormatHint:nil];
        } @catch (NSException *ex) {
            hex_rec_set_error_ns([NSString stringWithFormat:@"Failed to create microphone input: %@ (%@)",
                                  ex.name ?: @"NSException", ex.reason ?: @""], NO);
            [self abortStartupWithFailed:YES]; return;
        }
        if (!micIn) { hex_rec_set_error("Failed to create microphone input", NO); [self abortStartupWithFailed:YES]; return; }
        micIn.expectsMediaDataInRealTime = YES;
        hex_set_track_name(micIn, @"Microphone");
        if (![writer canAddInput:micIn]) {
            hex_rec_set_error("Asset writer cannot add microphone input", NO);
            [self abortStartupWithFailed:YES]; return;
        }
        [writer addInput:micIn]; _micAudioInput = micIn;
    }
    SCStream *stream = [[SCStream alloc] initWithFilter:filter configuration:cfg delegate:self];
    if (!stream) { hex_rec_set_error("Failed to create SCStream", NO); [self abortStartupWithFailed:YES]; return; }
    NSError *addErr = nil;
    if (![stream addStreamOutput:self type:SCStreamOutputTypeScreen sampleHandlerQueue:_outputQueue error:&addErr]) {
        hex_rec_fmt_error("Failed to attach screen stream output", addErr, NO);
        [self abortStartupWithFailed:YES]; return;
    }
    if (_capSys != 0 && ![stream addStreamOutput:self type:SCStreamOutputTypeAudio sampleHandlerQueue:_outputQueue error:&addErr]) {
        hex_rec_fmt_error("Failed to attach system audio stream output", addErr, NO);
        [self detachStreamOutputs:stream];
        [self abortStartupWithFailed:YES]; return;
    }
    if (_capMic != 0) {
        BOOL micOk = NO;
        if (@available(macOS 15.0, *)) {
            micOk = [stream addStreamOutput:self type:SCStreamOutputTypeMicrophone sampleHandlerQueue:_outputQueue error:&addErr];
        }
        if (!micOk) {
            hex_rec_fmt_error("Failed to attach microphone stream output", addErr, NO);
            [self detachStreamOutputs:stream];
            [self abortStartupWithFailed:YES]; return;
        }
    }
    _stream = stream;
    HexScreenRecorder *keep = self;
    [stream startCaptureWithCompletionHandler:^(NSError *startError) {
        dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [keep handleStartCompletion:startError]; } });
    }];
}
- (CMTime)adjustedStopPTS {
    double t = hex_host_seconds(), shift = 0.0;
    @synchronized(self) {
        if (_stopHostSec >= 0.0 && _stopHostSec < t) t = _stopHostSec;
        if (_pauseStart >= 0.0 && t > _pauseStart) t = _pauseStart;
        for (NSData *d in _pauses) {
            const HexPauseInterval *p = (const HexPauseInterval *)d.bytes;
            if (p->end <= t) shift += (p->end - p->start);
        }
    }
    double adj = t - shift;
    if (adj < 0.0) adj = 0.0;
    return CMTimeMakeWithSeconds(adj, 1000000000);
}
- (void)cancelStopTimerOnCtrl {
    if (_stopTimer) {
        dispatch_source_cancel(_stopTimer);
        _stopTimer = nil;
    }
}
- (void)cancelFinishTimerOnCtrl {
    if (_finishTimer) {
        dispatch_source_cancel(_finishTimer);
        _finishTimer = nil;
    }
}
- (void)releaseWriterAndRemoveTempOnCtrl {
    @autoreleasepool {
        _videoInput = nil;
        _sysAudioInput = nil;
        _micAudioInput = nil;
        _writer = nil;
    }
    if (!atomic_load(&_finishWritingInFlight)) {
        [self removeTemp];
    }
}
- (void)scheduleFinishOnce {
    if (atomic_exchange(&_finishScheduled, true)) return;
    HexScreenRecorder *keep = self;
    dispatch_async(_outputQueue, ^{ @autoreleasepool { [keep finishOnOutputQueue]; } });
}
- (void)stopCaptureNowOnCtrl {
    atomic_store(&_accepting, false);
    if (atomic_load(&_stopInitiated) || _finishInitiated) return;
    atomic_store(&_stopInitiated, true);
    SCStream *stream = _stream;
    if (!stream) {
        [self abortStartupWithFailed:NO];
        return;
    }
    HexScreenRecorder *keep = self;
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, hex_ctrl_queue());
    if (timer) {
        dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, (int64_t)g_stop_capture_timeout_ns),
                                  DISPATCH_TIME_FOREVER, 50ULL * NSEC_PER_MSEC);
        dispatch_source_set_event_handler(timer, ^{
            @autoreleasepool {
                [keep cancelStopTimerOnCtrl];
                if (keep->_finishInitiated) return;
                fprintf(stderr, "[blood-hex] screen_rec: stopCapture timed out; detaching outputs and finalizing\n");
                [keep detachStreamOutputs:stream];
                [keep scheduleFinishOnce];
            }
        });
        _stopTimer = timer;
        dispatch_resume(timer);
    }
    [stream stopCaptureWithCompletionHandler:^(NSError *stopError) {
        @autoreleasepool {
            if (stopError) {
                fprintf(stderr, "[blood-hex] screen_rec: stopCapture warning: %s (%s %ld)\n",
                        stopError.localizedDescription.UTF8String ?: "unknown",
                        stopError.domain.UTF8String ?: "err", (long)stopError.code);
            }
            dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [keep cancelStopTimerOnCtrl]; } });
            [keep scheduleFinishOnce];
        }
    }];
}
- (void)cancelInFlightFinishOnCtrlWithError:(const char *)errMsg state:(uint64_t)finalState {
    [self cancelFinishTimerOnCtrl];
    if (_finishInitiated) return;
    _finishInitiated = YES;
    @autoreleasepool {
        AVAssetWriter *w = _writer;
        if (w && w.status == AVAssetWriterStatusWriting) {
            [w cancelWriting];
        }
    }
    if (errMsg) hex_rec_set_error(errMsg, NO);
    [self completeOnCtrlWithState:finalState];
}
- (void)armFinishTimerOnCtrl {
    if (_finishInitiated || !atomic_load(&_finishWritingInFlight)) return;
    _finishCancelReady = YES;
    if ([self isCancelledLockedCheck:NULL isOwner:NULL]) {
        [self cancelInFlightFinishOnCtrlWithError:NULL state:HEX_REC_IDLE];
        return;
    }
    [self cancelFinishTimerOnCtrl];
    HexScreenRecorder *keep = self;
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, hex_ctrl_queue());
    if (!timer) return;
    dispatch_source_set_timer(timer, dispatch_time(DISPATCH_TIME_NOW, (int64_t)g_finish_writing_timeout_ns),
                              DISPATCH_TIME_FOREVER, 50ULL * NSEC_PER_MSEC);
    dispatch_source_set_event_handler(timer, ^{
        @autoreleasepool {
            [keep cancelInFlightFinishOnCtrlWithError:"Timed out finalizing recording" state:HEX_REC_FAILED];
        }
    });
    _finishTimer = timer;
    dispatch_resume(timer);
}
- (void)requestCancelWhileStoppingOnCtrl {
    if (_finishInitiated) return;
    if (_finishCancelReady && atomic_load(&_finishWritingInFlight)) {
        [self cancelInFlightFinishOnCtrlWithError:NULL state:HEX_REC_IDLE];
    }
}
- (void)finishOnOutputQueue {
    AVAssetWriter *writer = _writer;
    pthread_mutex_lock(&g_rec_mu);
    BOOL owner = (g_rec == self);
    BOOL cancelled = owner ? g_cancel_latched : YES;
    BOOL failedAlready = _failed;
    pthread_mutex_unlock(&g_rec_mu);
    if (!owner || cancelled || failedAlready || !_sessionStarted || !writer || writer.status != AVAssetWriterStatusWriting) {
        if (owner && !cancelled && !failedAlready) {
            if (!writer) hex_rec_set_error("Asset writer missing on finish", NO);
            else if (writer.status == AVAssetWriterStatusFailed) hex_rec_fmt_error("Asset writer failed", writer.error, NO);
            else if (!_sessionStarted) hex_rec_set_error("No video frames were captured", NO);
            else hex_rec_set_error("Asset writer not in writing state", NO);
        }
        if (writer && writer.status == AVAssetWriterStatusWriting) [writer cancelWriting];
        writer = nil;
        uint64_t finalState = cancelled ? HEX_REC_IDLE : HEX_REC_FAILED;
        HexScreenRecorder *keep = self;
        dispatch_async(hex_ctrl_queue(), ^{
            @autoreleasepool {
                if (keep->_finishInitiated) return;
                keep->_finishInitiated = YES;
                [keep completeOnCtrlWithState:finalState];
            }
        });
        return;
    }
    if (_videoInput && !_videoFinished) {
        _videoFinished = YES;
        [_videoInput markAsFinished];
    }
    if (_sysAudioInput && !_sysFinished) {
        _sysFinished = YES;
        [_sysAudioInput markAsFinished];
    }
    if (_micAudioInput && !_micFinished) {
        _micFinished = YES;
        [_micAudioInput markAsFinished];
    }
    CMTime endPTS = [self adjustedStopPTS];
    if (!CMTIME_IS_VALID(endPTS) || CMTimeCompare(endPTS, _lastPTS) < 0) endPTS = _lastPTS;
    if (CMTIME_IS_VALID(endPTS) && CMTimeCompare(endPTS, _sessionStartPTS) >= 0) {
        [writer endSessionAtSourceTime:endPTS];
    }
    HexScreenRecorder *keep = self;
    __weak AVAssetWriter *weakWriter = writer;
    atomic_store(&_finishWritingInFlight, true);
    [writer finishWritingWithCompletionHandler:^{
        AVAssetWriterStatus wStatus = AVAssetWriterStatusUnknown;
        NSError *wErr = nil;
        @autoreleasepool {
            AVAssetWriter *w = weakWriter;
            if (w) {
                wStatus = w.status;
                wErr = w.error;
            }
        }
        dispatch_async(hex_ctrl_queue(), ^{
            @autoreleasepool {
                atomic_store(&keep->_finishWritingInFlight, false);
                [keep cancelFinishTimerOnCtrl];
                if (keep->_finishInitiated) {
                    [keep releaseWriterAndRemoveTempOnCtrl];
                    return;
                }
                keep->_finishInitiated = YES;
                BOOL shouldCommit = NO, c = NO;
                pthread_mutex_lock(&g_rec_mu);
                BOOL own = (g_rec == keep);
                c = own ? g_cancel_latched : YES;
                if (own && !c && !keep->_failed && wStatus == AVAssetWriterStatusCompleted && wErr == nil) {
                    g_committing = YES;
                    shouldCommit = YES;
                }
                pthread_mutex_unlock(&g_rec_mu);
                BOOL ok = NO;
                if (shouldCommit) {
                    const char *tmp = keep->_tempURL.path.fileSystemRepresentation;
                    const char *dst = keep->_finalURL.path.fileSystemRepresentation;
                    int pubErr = 0;
                    if (!tmp || !dst) {
                        hex_rec_set_error("Invalid temporary or destination path", NO);
                    } else if (hex_rec_publish_partial_excl(tmp, dst, &pubErr)) {
                        ok = YES;
                    } else if (pubErr == EEXIST) {
                        hex_rec_set_error("Destination file already exists", NO);
                    } else {
                        hex_rec_set_error_ns([NSString stringWithFormat:@"Failed to save recording: %s", strerror(pubErr)], NO);
                    }
                    if (ok && (keep->_effectsStarted || keep->_camTrackStarted)) {
                        double stopSec = -1.0;
                        @synchronized(keep) { stopSec = keep->_stopHostSec; }
                        HexCamSpan *camSpans = NULL;
                        uint32_t camCount = 0u;
                        int camMirrored = 0;
                        int camOk = 0;
                        if (keep->_camTrackStarted) {
                            camSpans = (HexCamSpan *)malloc(HEX_REC_MAX_CAM_SPANS * sizeof(HexCamSpan));
                            camOk = hex_ctw_finish(dst, camSpans != NULL, stopSec,
                                                   camSpans, camSpans ? HEX_REC_MAX_CAM_SPANS : 0u,
                                                   &camCount, &camMirrored);
                            keep->_camTrackStarted = NO;
                        }
                        if (keep->_effectsStarted) {
                            hex_rec_effects_finish_with_cam(dst, true, stopSec,
                                                            camOk != 0, camMirrored != 0,
                                                            camSpans, camCount);
                            keep->_effectsStarted = NO;
                        }
                        free(camSpans);
                    }
                } else if (!c) {
                    if (wErr) hex_rec_fmt_error("Failed to finalize recording", wErr, NO);
                    else hex_rec_set_error("Failed to finalize recording", NO);
                }
                uint64_t finalState = c ? HEX_REC_IDLE : (ok ? HEX_REC_IDLE : HEX_REC_FAILED);
                [keep completeOnCtrlWithState:finalState];
            }
        });
    }];
    writer = nil;
    dispatch_async(hex_ctrl_queue(), ^{ @autoreleasepool { [keep armFinishTimerOnCtrl]; } });
}
- (void)notifyFailure {
    atomic_store(&_accepting, false);
    HexScreenRecorder *keep = self;
    dispatch_async(hex_ctrl_queue(), ^{
        @autoreleasepool {
            if (keep->_finishInitiated) return;
            pthread_mutex_lock(&g_rec_mu);
            BOOL own = (g_rec == keep);
            BOOL active = (own && (g_state == HEX_REC_STARTING || g_state == HEX_REC_RECORDING || g_state == HEX_REC_PAUSED));
            if (own) keep->_failed = YES;
            if (active) hex_state_set_locked(HEX_REC_STOPPING);
            pthread_mutex_unlock(&g_rec_mu);
            if (!active) return;
            raf_hide();
            if (!keep->_stream) { [keep abortStartupWithFailed:YES]; return; }
            if (keep->_startCompleted) [keep stopCaptureNowOnCtrl];
        }
    });
}
- (BOOL)setUserPaused:(BOOL)wantPaused {
    BOOL toggled = NO;
    double edgeSec = -1.0;
    @synchronized(self) {
        pthread_mutex_lock(&g_rec_mu);
        if (g_rec == self) {
            if (wantPaused && g_state == HEX_REC_RECORDING) {
                edgeSec = hex_host_seconds();
                _pauseStart = edgeSec;
                atomic_store(&_accepting, false);
                atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
                atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
                hex_state_set_locked(HEX_REC_PAUSED);
                uint64_t now = hex_now_ms();
                if (now > g_run_since_ms) g_elapsed_ms += now - g_run_since_ms;
                toggled = YES;
            } else if (!wantPaused && g_state == HEX_REC_PAUSED) {
                edgeSec = hex_host_seconds();
                if (_pauseStart >= 0.0 && edgeSec > _pauseStart) {
                    HexPauseInterval iv = { _pauseStart, edgeSec };
                    [_pauses addObject:[NSData dataWithBytes:&iv length:sizeof(iv)]];
                }
                _pauseStart = -1.0;
                g_run_since_ms = hex_now_ms();
                atomic_store(&_accepting, true);
                hex_state_set_locked(HEX_REC_RECORDING);
                toggled = YES;
            }
        }
        pthread_mutex_unlock(&g_rec_mu);
    }
    if (toggled && edgeSec >= 0.0) {
        hex_rec_effects_set_paused(wantPaused, edgeSec);
        hex_ctw_set_paused(wantPaused, edgeSec);
    }
    return toggled;
}
- (CMSampleBufferRef)copyRetimedBuffer:(CMSampleBufferRef)sbuf {
    if (CMSampleBufferGetNumSamples(sbuf) <= 0) return NULL;
    CMSampleTimingInfo info;
    if (CMSampleBufferGetSampleTimingInfo(sbuf, 0, &info) != noErr) return NULL;
    if (!CMTIME_IS_VALID(info.presentationTimeStamp)) return NULL;
    double t = CMTimeGetSeconds(info.presentationTimeStamp), shift = 0.0;
    BOOL drop = NO;
    @synchronized(self) {
        for (NSData *d in _pauses) {
            const HexPauseInterval *p = (const HexPauseInterval *)d.bytes;
            if (t >= p->start && t < p->end) { drop = YES; break; }
            if (p->end <= t) shift += (p->end - p->start);
        }
        if (!drop && _pauseStart >= 0.0 && t >= _pauseStart) drop = YES;
    }
    if (drop) return NULL;
    if (shift == 0.0) return (CMSampleBufferRef)CFRetain(sbuf);
    return hex_rec_copy_shifted_buffer(sbuf, shift);
}
- (void)stream:(SCStream *)stream didOutputSampleBuffer:(CMSampleBufferRef)sampleBuffer ofType:(SCStreamOutputType)type {
    (void)stream;
    @autoreleasepool {
        if (!atomic_load(&_accepting) || !CMSampleBufferDataIsReady(sampleBuffer)) return;
        BOOL isMic = NO;
        if (@available(macOS 15.0, *)) isMic = (type == SCStreamOutputTypeMicrophone);
        if (type == SCStreamOutputTypeAudio) {
            if (atomic_load_explicit(&g_sys_muted, memory_order_acquire) != 0u) {
                atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
                return;
            }
            hex_rec_update_audio_level(sampleBuffer, &g_sys_level_bits);
            if (_sysFailed || !_sessionStarted) return;
        } else if (isMic) {
            if (atomic_load_explicit(&g_mic_muted, memory_order_acquire) != 0u) {
                atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
                return;
            }
            hex_rec_update_audio_level(sampleBuffer, &g_mic_level_bits);
            if (_micFailed || !_sessionStarted) return;
        } else if (type == SCStreamOutputTypeScreen) {
            CFArrayRef atts = CMSampleBufferGetSampleAttachmentsArray(sampleBuffer, false);
            if (!atts || CFArrayGetCount(atts) == 0) return;
            NSDictionary *info = (__bridge NSDictionary *)CFArrayGetValueAtIndex(atts, 0);
            id statusObj = [info isKindOfClass:[NSDictionary class]] ? info[SCStreamFrameInfoStatus] : nil;
            if (![statusObj isKindOfClass:[NSNumber class]]) return;
            NSInteger stVal = [statusObj integerValue];
            if (stVal != (NSInteger)SCFrameStatusComplete && stVal != (NSInteger)SCFrameStatusStarted) return;
        } else {
            return;
        }

        CMSampleBufferRef srcBuf = sampleBuffer;
        CMSampleBufferRef micShifted = NULL;
        if (isMic) {
            CMTime rawPts = CMSampleBufferGetPresentationTimeStamp(sampleBuffer);
            if (!CMTIME_IS_VALID(rawPts)) return;
            if (!_hasMicOffset) {
                double diff = CMTimeGetSeconds(rawPts) - hex_host_seconds();
                _micOffsetSec = (isfinite(diff) && fabs(diff) > 0.5) ? diff : 0.0;
                _hasMicOffset = YES;
            }
            if (_micOffsetSec != 0.0) {
                micShifted = hex_rec_copy_shifted_buffer(sampleBuffer, _micOffsetSec);
                if (!micShifted) return;
                srcBuf = micShifted;
            }
        }
        CMSampleBufferRef retimed = [self copyRetimedBuffer:srcBuf];
        if (micShifted) CFRelease(micShifted);
        if (!retimed) return;

        if (type == SCStreamOutputTypeScreen) {
            if (CMSampleBufferGetImageBuffer(retimed) == NULL) { CFRelease(retimed); return; }
            if (!_sessionStarted) {
                if (!_writer || !_videoInput) { CFRelease(retimed); return; }
                if (_writer.status == AVAssetWriterStatusUnknown) {
                    if (![_writer startWriting]) {
                        hex_rec_fmt_error("Failed to start asset writer", _writer.error, NO);
                        CFRelease(retimed); [self notifyFailure]; return;
                    }
                    const char *tmpFs = _tempURL.path.fileSystemRepresentation;
                    if (tmpFs && tmpFs[0] != '\0') (void)chmod(tmpFs, S_IRUSR | S_IWUSR);
                }
                if (_writer.status == AVAssetWriterStatusFailed) {
                    hex_rec_fmt_error("Asset writer failed", _writer.error, NO);
                    CFRelease(retimed); [self notifyFailure]; return;
                }
                if (_writer.status != AVAssetWriterStatusWriting || !_videoInput.isReadyForMoreMediaData) {
                    CFRelease(retimed); return;
                }
                CMTime startPTS = CMSampleBufferGetPresentationTimeStamp(retimed);
                if (!CMTIME_IS_VALID(startPTS)) { CFRelease(retimed); return; }
                [_writer startSessionAtSourceTime:startPTS];
                if (_writer.status != AVAssetWriterStatusWriting) {
                    hex_rec_fmt_error("Failed to start writer session", _writer.error, NO);
                    CFRelease(retimed); [self notifyFailure]; return;
                }
                if (![_videoInput appendSampleBuffer:retimed]) {
                    hex_rec_fmt_error("Failed to append initial video frame", _writer.error, NO);
                    CFRelease(retimed); [self notifyFailure]; return;
                }
                _sessionStartPTS = startPTS;
                _lastPTS = startPTS;
                _lastVideoPTS = startPTS;
                _hasLastVideoPTS = YES;
                _sessionStarted = YES;
                double anchorSec = CMTimeGetSeconds(startPTS);
                hex_rec_effects_anchor_frame(anchorSec);
                hex_ctw_anchor_frame(anchorSec);
                uint64_t nowMs = hex_now_ms();
                atomic_store_explicit(&g_video_offset_ms, (nowMs > _startReqMs) ? (nowMs - _startReqMs) : 0u, memory_order_release);
                CFRelease(retimed);
                return;
            }
        }
        AVAssetWriterInput *input = (type == SCStreamOutputTypeScreen) ? _videoInput
                                  : (type == SCStreamOutputTypeAudio) ? _sysAudioInput
                                  : isMic ? _micAudioInput : nil;
        if (!input || !_writer) { CFRelease(retimed); return; }
        if (_writer.status == AVAssetWriterStatusFailed) {
            hex_rec_fmt_error("Asset writer failed", _writer.error, NO);
            CFRelease(retimed); [self notifyFailure]; return;
        }
        if (_writer.status != AVAssetWriterStatusWriting) { CFRelease(retimed); return; }
        CMTime pts = CMSampleBufferGetPresentationTimeStamp(retimed);
        if (!CMTIME_IS_VALID(pts)) { CFRelease(retimed); return; }
        if (type != SCStreamOutputTypeScreen && CMTimeCompare(pts, _sessionStartPTS) < 0) {
            CFRelease(retimed); return;
        }
        BOOL *hasLast = (type == SCStreamOutputTypeScreen) ? &_hasLastVideoPTS
                      : (type == SCStreamOutputTypeAudio) ? &_hasLastSysPTS : &_hasLastMicPTS;
        CMTime *lastTrack = (type == SCStreamOutputTypeScreen) ? &_lastVideoPTS
                          : (type == SCStreamOutputTypeAudio) ? &_lastSysPTS : &_lastMicPTS;
        if (*hasLast && CMTimeCompare(pts, *lastTrack) <= 0) {
            CFRelease(retimed); return;
        }
        if (input.isReadyForMoreMediaData) {
            if ([input appendSampleBuffer:retimed]) {
                *hasLast = YES;
                *lastTrack = pts;
                if (type == SCStreamOutputTypeScreen && CMTimeCompare(pts, _lastPTS) > 0) _lastPTS = pts;
            } else if (type == SCStreamOutputTypeScreen) {
                hex_rec_fmt_error("Failed to append video frame", _writer.error, NO);
                [self notifyFailure];
            } else if (_writer.status == AVAssetWriterStatusFailed) {
                hex_rec_fmt_error("Asset writer failed appending audio", _writer.error, NO);
                [self notifyFailure];
            } else if (_writer.status == AVAssetWriterStatusWriting) {
                if (type == SCStreamOutputTypeAudio && !_sysFailed) {
                    _sysFailed = YES;
                    if (!_sysFinished) {
                        _sysFinished = YES;
                        [_sysAudioInput markAsFinished];
                    }
                    atomic_store_explicit(&g_sys_level_bits, 0u, memory_order_relaxed);
                    fprintf(stderr, "[blood-hex] screen_rec: system audio append failed; continuing without system audio\n");
                } else if (isMic && !_micFailed) {
                    _micFailed = YES;
                    if (!_micFinished) {
                        _micFinished = YES;
                        [_micAudioInput markAsFinished];
                    }
                    atomic_store_explicit(&g_mic_level_bits, 0u, memory_order_relaxed);
                    fprintf(stderr, "[blood-hex] screen_rec: microphone append failed; continuing without microphone audio\n");
                }
            }
        }
        CFRelease(retimed);
    }
}
- (void)stream:(SCStream *)stream didStopWithError:(NSError *)error {
    (void)stream;
    @autoreleasepool {
        if (error) {
            fprintf(stderr, "[blood-hex] screen_rec: stream didStopWithError: %s (%s %ld)\n",
                    error.localizedDescription.UTF8String ?: "unknown",
                    error.domain.UTF8String ?: "err", (long)error.code);
        }
        BOOL stopInit = atomic_load(&_stopInitiated);
        pthread_mutex_lock(&g_rec_mu);
        BOOL own = (g_rec == self);
        uint64_t st = own ? g_state : HEX_REC_IDLE;
        BOOL markFail = own && ((error && (st != HEX_REC_STOPPING || !stopInit)) || (!error && !stopInit));
        if (markFail) _failed = YES;
        pthread_mutex_unlock(&g_rec_mu);
        if (!own) return;
        if (error && (st != HEX_REC_STOPPING || !stopInit)) {
            hex_rec_fmt_error("Screen capture stopped unexpectedly", error, NO);
            [self notifyFailure];
        } else if (!error && !stopInit) {
            hex_rec_set_error("Screen capture stopped unexpectedly", NO);
            [self notifyFailure];
        }
    }
}
@end
