//! Core Audio process-tap handle (`CATapDescription` + private aggregate
//! device + real-time IOProc block writing into a lock-free SPSC ring).

use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use block2::RcBlock;
use color_eyre::eyre::{Result, eyre};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_core_audio::{
    AudioDeviceCreateIOProcIDWithBlock, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID,
    AudioDeviceStart, AudioDeviceStop, AudioHardwareCreateProcessTap,
    AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap,
    AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress, CATapDescription,
    CATapMuteBehavior, kAudioHardwarePropertyTranslatePIDToProcessObject,
    kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    kAudioTapPropertyFormat,
};
use objc2_core_audio_types::{
    AudioBufferList, AudioStreamBasicDescription, AudioTimeStamp, kAudioFormatFlagIsFloat,
    kAudioFormatFlagIsNonInterleaved,
};
use objc2_foundation::{NSArray, NSNumber, NSString};

use super::check;
use super::ring::{SampleConsumer, sample_ring};

/// What an open tap records, so a re-listing can tell when it changed.
#[derive(Clone, Debug)]
pub(super) enum Recorded {
    /// Every output.
    Everything,
    /// One app's process objects, whether they play now or not.
    Processes(Vec<u32>),
    /// One output device, by Core Audio UID.
    Device(String),
}

impl Recorded {
    /// Whether `other` records the same source: an app's processes compare as
    /// a set, so the order Core Audio listed them in is not a change.
    pub(super) fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Everything, Self::Everything) => true,
            (Self::Device(left), Self::Device(right)) => left == right,
            (Self::Processes(left), Self::Processes(right)) => {
                let objects = |objects: &Vec<u32>| {
                    let mut objects = objects.clone();
                    objects.sort_unstable();
                    objects.dedup();
                    objects
                };
                objects(left) == objects(right)
            }
            _ => false,
        }
    }
}

/// One live tap on a private aggregate device, torn down with it.
pub(super) struct Tap {
    tap: AudioObjectID,
    aggregate: AudioObjectID,
    io_proc: AudioDeviceIOProcID,
}

impl Tap {
    pub(super) fn aggregate_id(&self) -> AudioObjectID {
        self.aggregate
    }

    /// Starts a tap that records `recorded` and writes each IO cycle's mono
    /// samples into a pre-allocated SPSC ring buffer with zero allocations
    /// or locks on the real-time Core Audio thread.
    pub(super) fn start(
        recorded: &Recorded,
        muted: bool,
        callbacks: Arc<AtomicU64>,
        format_error: Arc<AtomicBool>,
    ) -> Result<(Self, u32, SampleConsumer)> {
        let description = tap_description(recorded, muted);
        let mut tap = Self {
            tap: 0,
            aggregate: 0,
            io_proc: None,
        };
        // SAFETY: `description` is a valid tap description; `tap.tap` is
        // writable.
        check(
            unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut tap.tap) },
            "could not create the system audio tap",
        )?;
        let format = tap_format(tap.tap)?;
        if format.mFormatFlags & kAudioFormatFlagIsFloat == 0 || format.mBitsPerChannel != 32 {
            return Err(eyre!(
                "unsupported system audio tap format (flags {:#x}, {} bits)",
                format.mFormatFlags,
                format.mBitsPerChannel
            ));
        }
        let rate = format.mSampleRate.round() as u32;
        // SAFETY: Reading the UUID of a live description.
        let tap_uid = unsafe { description.UUID() }.UUIDString();
        tap.aggregate = create_aggregate(&tap_uid, recorded)?;

        let (producer, consumer) = sample_ring(rate);
        let channels = format.mChannelsPerFrame.max(1) as usize;
        let non_interleaved = format.mFormatFlags & kAudioFormatFlagIsNonInterleaved != 0;
        let block = RcBlock::new(
            move |_now: NonNull<AudioTimeStamp>,
                  input: NonNull<AudioBufferList>,
                  _input_time: NonNull<AudioTimeStamp>,
                  _output: NonNull<AudioBufferList>,
                  _output_time: NonNull<AudioTimeStamp>| {
                callbacks.fetch_add(1, Ordering::Relaxed);
                // SAFETY: Core Audio passes a valid buffer list for this cycle.
                if !unsafe { producer.push_audio_buffer_list(input, channels, non_interleaved) } {
                    format_error.store(true, Ordering::Relaxed);
                }
            },
        );
        let mut io_proc: AudioDeviceIOProcID = None;
        // SAFETY: The aggregate exists; Core Audio copies the block.
        check(
            unsafe {
                AudioDeviceCreateIOProcIDWithBlock(
                    NonNull::from(&mut io_proc),
                    tap.aggregate,
                    None,
                    RcBlock::as_ptr(&block),
                )
            },
            "could not attach to the system audio tap",
        )?;
        tap.io_proc = io_proc;
        // SAFETY: Starting the IOProc created above.
        check(
            unsafe { AudioDeviceStart(tap.aggregate, tap.io_proc) },
            "could not start the system audio tap",
        )?;
        Ok((tap, rate, consumer))
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        // SAFETY: Each identifier was created by this tap and is torn down
        // once, in reverse order of creation.
        unsafe {
            if self.aggregate != 0 {
                if self.io_proc.is_some() {
                    AudioDeviceStop(self.aggregate, self.io_proc);
                    AudioDeviceDestroyIOProcID(self.aggregate, self.io_proc);
                }
                AudioHardwareDestroyAggregateDevice(self.aggregate);
            }
            if self.tap != 0 {
                AudioHardwareDestroyProcessTap(self.tap);
            }
        }
    }
}

fn tap_description(recorded: &Recorded, muted: bool) -> Retained<CATapDescription> {
    let excluded = || {
        let excluded = own_process_object()
            .map(|object| vec![NSNumber::new_u32(object)])
            .unwrap_or_default();
        NSArray::from_retained_slice(&excluded)
    };
    // SAFETY: Standard CATapDescription initialization and setters.
    unsafe {
        let description = match recorded {
            Recorded::Everything => CATapDescription::initMonoGlobalTapButExcludeProcesses(
                CATapDescription::alloc(),
                &excluded(),
            ),
            Recorded::Processes(objects) => {
                let objects = objects
                    .iter()
                    .map(|object| NSNumber::new_u32(*object))
                    .collect::<Vec<_>>();
                let objects = NSArray::from_retained_slice(&objects);
                CATapDescription::initMonoMixdownOfProcesses(CATapDescription::alloc(), &objects)
            }
            Recorded::Device(uid) => {
                CATapDescription::initExcludingProcesses_andDeviceUID_withStream(
                    CATapDescription::alloc(),
                    &excluded(),
                    &NSString::from_str(uid),
                    0,
                )
            }
        };
        description.setName(&NSString::from_str("Hex meeting system audio"));
        description.setPrivate(true);
        description.setMuteBehavior(if muted {
            CATapMuteBehavior::MutedWhenTapped
        } else {
            CATapMuteBehavior::Unmuted
        });
        description
    }
}

fn create_aggregate(tap_uid: &NSString, recorded: &Recorded) -> Result<AudioObjectID> {
    let name = "Hex Meeting System Audio";
    match recorded {
        Recorded::Device(device_uid) => {
            let device_uid = NSString::from_str(device_uid);
            let at_device = super::create_tap_aggregate_at(
                tap_uid,
                Some(&*device_uid),
                name,
                &next_aggregate_uid(),
            );
            match at_device {
                Ok(aggregate) => Ok(aggregate),
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "could not clock the system audio tap by its chosen output; using the tap alone"
                    );
                    super::create_tap_aggregate(tap_uid, name, &next_aggregate_uid())
                }
            }
        }
        Recorded::Everything | Recorded::Processes(_) => {
            super::create_tap_aggregate(tap_uid, name, &next_aggregate_uid())
        }
    }
}

/// A fresh aggregate UID: a rebuilt tap must not reuse the one it replaced.
fn next_aggregate_uid() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    format!(
        "anomaly.hex.meeting-tap.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// Hex's own Core Audio process object, so a tap never records Hex's sounds.
fn own_process_object() -> Option<AudioObjectID> {
    let pid = std::process::id() as i32;
    let mut object: AudioObjectID = 0;
    let mut size = size_of::<AudioObjectID>() as u32;
    let address = AudioObjectPropertyAddress {
        mSelector: kAudioHardwarePropertyTranslatePIDToProcessObject,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    // SAFETY: The qualifier is a pid and the output is one AudioObjectID.
    let status = unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&address),
            size_of::<i32>() as u32,
            (&pid as *const i32).cast(),
            NonNull::from(&mut size),
            NonNull::from(&mut object).cast(),
        )
    };
    (status == 0 && object != 0).then_some(object)
}

fn tap_format(tap: AudioObjectID) -> Result<AudioStreamBasicDescription> {
    let mut format = AudioStreamBasicDescription {
        mSampleRate: 0.0,
        mFormatID: 0,
        mFormatFlags: 0,
        mBytesPerPacket: 0,
        mFramesPerPacket: 0,
        mBytesPerFrame: 0,
        mChannelsPerFrame: 0,
        mBitsPerChannel: 0,
        mReserved: 0,
    };
    let mut size = size_of::<AudioStreamBasicDescription>() as u32;
    let address = AudioObjectPropertyAddress {
        mSelector: kAudioTapPropertyFormat,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    // SAFETY: The output buffer is one AudioStreamBasicDescription.
    check(
        unsafe {
            AudioObjectGetPropertyData(
                tap,
                NonNull::from(&address),
                0,
                std::ptr::null(),
                NonNull::from(&mut size),
                NonNull::from(&mut format).cast(),
            )
        },
        "could not read the system audio tap format",
    )?;
    if format.mSampleRate <= 0.0 {
        return Err(eyre!("system audio tap reported no sample rate"));
    }
    Ok(format)
}
