// Pointer monitoring, hover/expand, drag/throw, and action dispatch for HexMeetingCapsule.

#import "meeting_capsule_internal.h"
#import "hex_glass_kit.h"

@implementation HexMeetingCapsule (Interaction)

- (void)installPointerMonitors {
    if (self.mouseLocal || self.mouseGlobal) return;
    __weak HexMeetingCapsule *ws = self;
    NSEventMask m = NSEventMaskMouseMoved | NSEventMaskLeftMouseDragged | NSEventMaskLeftMouseUp;
    self.mouseLocal = [NSEvent addLocalMonitorForEventsMatchingMask:m handler:^NSEvent *(NSEvent *e) { [ws syncPointer]; return e; }];
    self.mouseGlobal = [NSEvent addGlobalMonitorForEventsMatchingMask:m handler:^(NSEvent *e) { (void)e; [ws syncPointer]; }];
}

- (void)removePointerMonitors {
    if (self.mouseLocal) { [NSEvent removeMonitor:self.mouseLocal]; self.mouseLocal = nil; }
    if (self.mouseGlobal) { [NSEvent removeMonitor:self.mouseGlobal]; self.mouseGlobal = nil; }
}

- (void)syncPointer {
    HexCapsulePanel *panel = self.panel;
    HexCapsuleSurfaceView *surface = self.surface;
    if (!panel.isVisible || self.exiting || self.kind == MC_KIND_HIDDEN || surface.dragging) return;
    NSPoint screenPt = NSEvent.mouseLocation;
    if (!NSPointInRect(screenPt, panel.frame)) {
        if (surface.pointerInside || surface.pointerInTarget || surface.hoveredTag != 0) {
            [surface handlePointerOutside];
        }
        return;
    }
    NSPoint winPt = [panel convertPointFromScreen:screenPt];
    [surface handlePointerAt:[surface convertPoint:winPt fromView:nil]];
}

- (void)setRecordingExpanded:(BOOL)exp {
    if (self.kind != MC_KIND_RECORDING || self.exiting || self.expanded == exp) return;
    self.expanded = exp;
    self.hoverExitDeadline = 0.0;
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    HexCapsuleSurfaceView *surface = self.surface;
    NSSize contentSize = self.contentSize;
    mb_stage_retarget(&surface->stage, contentSize.width, contentSize.height);
    [surface aimControls];
    self.stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    [surface markInkDirty];
    [self syncDisplayLink];
}

- (void)capsuleSurfaceControlTouched {
    if (self.exiting || self.kind == MC_KIND_HIDDEN) return;
    self.stageMoving = YES;
    [self syncDisplayLink];
}

- (void)capsuleSurfaceHoverChanged:(BOOL)inside {
    if (self.exiting) return;
    if (!inside) self.suppressHoverUntilExit = NO;
    HexCapsuleSurfaceView *surface = self.surface;
    if (self.kind == MC_KIND_RECORDING && !surface.dragging) {
        if (inside) {
            self.hoverExitDeadline = 0.0;
            if (!self.suppressHoverUntilExit) [self setRecordingExpanded:YES];
        } else if (!self.pinnedExpanded && self.expanded) {
            if (surface.pointerInTarget && fabs(surface->stage.h.x - self.contentSize.height) > 2.0) {
                self.hoverExitDeadline = CACurrentMediaTime() + 0.08;
                [self syncDisplayLink];
            } else {
                [self setRecordingExpanded:NO];
            }
        }
    } else if (self.kind == MC_KIND_SAVED) {
        CFTimeInterval now = CACurrentMediaTime();
        if (inside && self.stayRunning) {
            self.stayLeft = [self currentStayLeftAt:now];
            self.stayRunning = NO;
        } else if (!inside && !self.stayRunning) {
            self.stayResumeTime = now;
            self.stayRunning = YES;
        }
        surface.stayLeft = [self currentStayLeftAt:now];
        [surface markInkDirty];
        [self syncDisplayLink];
    }
}

- (void)capsuleSurfaceClickedBackground {
    if (self.exiting) return;
    if (self.kind != MC_KIND_RECORDING) {
        [self syncPanelFrameAllowShrink:!self.stageMoving forceScreen:nil];
        return;
    }
    self.suppressHoverUntilExit = NO;
    self.pinnedExpanded = !self.expanded;
    [self setRecordingExpanded:self.pinnedExpanded];
}

- (void)capsuleSurfaceDragBeganAt:(CFTimeInterval)now {
    self.hoverExitDeadline = 0.0;
    NSPoint po = [self currentPillScreenOrigin];
    cap_throw_press(&_throw, now, (float)po.x, (float)po.y);
}

- (void)capsuleSurfaceDraggedTo:(NSPoint)winOrigin at:(CFTimeInterval)now {
    [self.panel setFrameOrigin:winOrigin];
    NSPoint po = [self currentPillScreenOrigin];
    cap_throw_sample(&_throw, now, (float)po.x, (float)po.y);
}

- (void)capsuleSurfaceDragEndedAt:(CFTimeInterval)now {
    (void)now;
    float vx = 0.0f, vy = 0.0f, cdx = 0.0f, cdy = 0.0f;
    cap_throw_velocity(&_throw, &vx, &vy);
    cap_throw_coast(vx, vy, &cdx, &cdy);
    HexCapsuleSurfaceView *surface = self.surface;
    NSPoint po = [self currentPillScreenOrigin];
    NSSize ps = NSMakeSize(surface->stage.w.x, surface->stage.h.x);
    NSPoint curMid = NSMakePoint(po.x + ps.width * 0.5, po.y + ps.height * 0.5);
    NSPoint predMid = NSMakePoint(curMid.x + cdx, curMid.y + cdy);
    NSScreen *curScreen = cap_screen_at(curMid);
    NSScreen *dstScreen = cap_screen_at(predMid);
    if (!dstScreen) return;
    uint64_t bestCorner = 0;
    CGFloat bestD = CGFLOAT_MAX;
    NSPoint bestOrigin = NSZeroPoint;
    for (uint64_t i = 0; i < 4; i++) {
        NSPoint o = cap_corner_origin(i, ps, dstScreen.visibleFrame);
        CGFloat dx = (o.x + ps.width * 0.5) - predMid.x;
        CGFloat dy = (o.y + ps.height * 0.5) - predMid.y;
        CGFloat d = dx * dx + dy * dy;
        if (d < bestD) {
            bestD = d;
            bestCorner = i;
            bestOrigin = o;
        }
    }
    if (hg_reduce_motion() || dstScreen != curScreen) {
        BOOL changed = (bestCorner != self.corner);
        self.corner = bestCorner;
        surface.corner = bestCorner;
        [self syncPanelFrameAllowShrink:!self.stageMoving forceScreen:dstScreen];
        if (changed) {
            [surface markInkDirty];
            hex_mc_push_action((uint32_t)(100u + bestCorner));
        }
    } else {
        self.glideScreen = dstScreen;
        cap_throw_start_glide(&_throw, (float)po.x, (float)po.y, vx, vy,
                              (float)bestOrigin.x, (float)bestOrigin.y, bestCorner);
        [self syncDisplayLink];
    }
}

- (void)setOfferMoreOpen:(BOOL)open {
    if (self.kind != MC_KIND_OFFER || self.exiting || self.expanded == open) return;
    self.expanded = open;
    HexCapsuleSurfaceView *surface = self.surface;
    [surface cancelDrag];
    [self pushSurfaceStateAt:CACurrentMediaTime()];
    NSSize contentSize = self.contentSize;
    mb_stage_retarget(&surface->stage, contentSize.width, contentSize.height);
    [surface aimControls];
    self.stageMoving = YES;
    [self syncPanelFrameAllowShrink:NO forceScreen:nil];
    [surface markInkDirty];
    [self syncDisplayLink];
}

- (void)capsuleSurfaceAction:(uint32_t)tag {
    if (self.exiting) return;
    if (tag == kCapTagRecord) self.recordClicked = YES;
    if (self.kind == MC_KIND_OFFER && tag == kCapTagOfferMore) {
        [self setOfferMoreOpen:YES];
        hex_mc_push_action(tag);
        return;
    }
    if (self.kind == MC_KIND_OFFER && tag == kCapTagOfferCancel) {
        [self setOfferMoreOpen:NO];
        hex_mc_push_action(tag);
        return;
    }
    if (tag > 0) hex_mc_push_action(tag);
}

@end
