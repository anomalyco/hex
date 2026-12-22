//! macOS's [`BluetoothHal`]: raw CoreAudio and CoreFoundation calls in the
//! same style as Hex's other audio bindings, with every CF object owned by an
//! RAII guard and every warm IOProc stopped and destroyed by its own guard.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use objc2_core_foundation::{CFDictionary, CFNumber, CFRetained, CFString};

use super::traits::{AudioProfile, BluetoothHal, HeadsetTarget};

type AudioObjectID = u32;
type AudioObjectPropertySelector = u32;
type AudioObjectPropertyScope = u32;
type AudioObjectPropertyElement = u32;
type OSStatus = i32;
type AudioDeviceIOProcID = *mut c_void;

const SYSTEM_OBJECT: AudioObjectID = 1;
const ELEMENT_MAIN: AudioObjectPropertyElement = 0;

const SCOPE_GLOBAL: AudioObjectPropertyScope = u32::from_be_bytes(*b"glob");
const SCOPE_INPUT: AudioObjectPropertyScope = u32::from_be_bytes(*b"inpt");
const SCOPE_OUTPUT: AudioObjectPropertyScope = u32::from_be_bytes(*b"outp");

const PROPERTY_DEVICES: AudioObjectPropertySelector = u32::from_be_bytes(*b"dev#");
const PROPERTY_TRANSLATE_UID: AudioObjectPropertySelector = u32::from_be_bytes(*b"uidd");
/// `kAudioDevicePropertyDeviceUID`, whose four-character code has a trailing
/// space; `'uidd'` is `kAudioHardwarePropertyTranslateUIDToDevice`.
const PROPERTY_DEVICE_UID: AudioObjectPropertySelector = u32::from_be_bytes(*b"uid ");
const PROPERTY_NAME: AudioObjectPropertySelector = u32::from_be_bytes(*b"lnam");
const PROPERTY_TRANSPORT: AudioObjectPropertySelector = u32::from_be_bytes(*b"tran");
const PROPERTY_IS_ALIVE: AudioObjectPropertySelector = u32::from_be_bytes(*b"livn");
const PROPERTY_IS_RUNNING_SOMEWHERE: AudioObjectPropertySelector = u32::from_be_bytes(*b"gone");
const PROPERTY_NOMINAL_SAMPLE_RATE: AudioObjectPropertySelector = u32::from_be_bytes(*b"nsrt");
const PROPERTY_MUTE: AudioObjectPropertySelector = u32::from_be_bytes(*b"mute");
const PROPERTY_STREAMS: AudioObjectPropertySelector = u32::from_be_bytes(*b"stm#");
const PROPERTY_RELATED_DEVICES: AudioObjectPropertySelector = u32::from_be_bytes(*b"akin");
const PROPERTY_VIRTUAL_MAIN_VOLUME: AudioObjectPropertySelector = u32::from_be_bytes(*b"vmvc");
const PROPERTY_VOLUME_SCALAR: AudioObjectPropertySelector = u32::from_be_bytes(*b"volm");
const PROPERTY_IO_PROC_STREAM_USAGE: AudioObjectPropertySelector = u32::from_be_bytes(*b"suse");

/// Bluetooth audio's private format switch and profile properties.
const STEREO_HFP_SUPPORTED: AudioObjectPropertySelector = u32::from_be_bytes(*b"shsp");
const STEREO_HFP_ENABLED: AudioObjectPropertySelector = u32::from_be_bytes(*b"shen");
const BLUETOOTH_FORMAT: AudioObjectPropertySelector = u32::from_be_bytes(*b"btfo");
const CURRENT_AUDIO_PROFILE: AudioObjectPropertySelector = u32::from_be_bytes(*b"avcp");

/// Transport types: classic Bluetooth and Bluetooth LE.
const TRANSPORT_BLUETOOTH: u32 = u32::from_be_bytes(*b"blue");
const TRANSPORT_BLUETOOTH_LE: u32 = u32::from_be_bytes(*b"blea");

/// `kAudioHardwareIllegalOperationError` (`'nope'`), what CoreAudio returns
/// when it cannot create an IOProc. (`kAudioHardwareUnknownPropertyError` is
/// `'who?'`, `0x7768_6f3f`.)
const ILLEGAL_OPERATION_ERROR: OSStatus = 0x6e6f_7065;

/// `AudioHardwareIOProcStreamUsage`'s pointer and count, in front of the
/// `mStreamIsOn` array. The allocation is 8-byte aligned; the flags start at
/// byte 12, where C's flexible array begins.
const STREAM_USAGE_HEADER: usize = 12;

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioObjectPropertyAddress {
    m_selector: AudioObjectPropertySelector,
    m_scope: AudioObjectPropertyScope,
    m_element: AudioObjectPropertyElement,
}

use crate::audio::hex_microphone::macos_hal::AudioBufferList;

type AudioDeviceIOProc = unsafe extern "C" fn(
    in_device: AudioObjectID,
    in_now: *const c_void,
    in_input_data: *const AudioBufferList,
    in_input_time: *const c_void,
    out_output_data: *mut AudioBufferList,
    in_output_time: *const c_void,
    in_client_data: *mut c_void,
) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        io_data_size: *mut u32,
        out_data: *mut c_void,
    ) -> OSStatus;

    fn AudioObjectGetPropertyDataSize(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        out_data_size: *mut u32,
    ) -> OSStatus;

    fn AudioObjectSetPropertyData(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        in_qualifier_data_size: u32,
        in_qualifier_data: *const c_void,
        in_data_size: u32,
        in_data: *const c_void,
    ) -> OSStatus;

    fn AudioObjectHasProperty(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
    ) -> u8;

    fn AudioObjectIsPropertySettable(
        in_object_id: AudioObjectID,
        in_address: *const AudioObjectPropertyAddress,
        out_is_settable: *mut u8,
    ) -> OSStatus;

    fn AudioDeviceCreateIOProcID(
        in_device: AudioObjectID,
        in_proc: AudioDeviceIOProc,
        in_client_data: *mut c_void,
        out_io_proc_id: *mut AudioDeviceIOProcID,
    ) -> OSStatus;

    fn AudioDeviceDestroyIOProcID(
        in_device: AudioObjectID,
        in_io_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;

    fn AudioDeviceStart(in_device: AudioObjectID, in_proc_id: AudioDeviceIOProcID) -> OSStatus;

    fn AudioDeviceStop(in_device: AudioObjectID, in_proc_id: AudioDeviceIOProcID) -> OSStatus;
}

fn address(
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        m_selector: selector,
        m_scope: scope,
        m_element: ELEMENT_MAIN,
    }
}

fn channel_address(
    selector: AudioObjectPropertySelector,
    channel: u8,
) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        m_selector: selector,
        m_scope: SCOPE_OUTPUT,
        m_element: u32::from(channel),
    }
}

fn read<T: Copy + Default>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<T> {
    read_with_status(object, selector, scope).value
}

/// One property read's value, and the status and byte count it reported, kept
/// for matching rules that need to log why a property did not read.
struct PropertyRead<T> {
    value: Option<T>,
    status: OSStatus,
    size: u32,
}

fn read_with_status<T: Copy + Default>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> PropertyRead<T> {
    let property = address(selector, scope);
    let mut value = T::default();
    let mut size = size_of::<T>() as u32;
    // SAFETY: Every pointer references an initialized stack value of the size
    // CoreAudio is told about, and the property only writes that many bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &property,
            0,
            ptr::null(),
            &mut size,
            (&raw mut value).cast::<c_void>(),
        )
    };
    PropertyRead {
        value: (status == 0 && size as usize == size_of::<T>()).then_some(value),
        status,
        size,
    }
}

fn read_array<T: Copy + Default>(
    object: AudioObjectID,
    selector: AudioObjectPropertySelector,
    scope: AudioObjectPropertyScope,
) -> Option<Vec<T>> {
    let property = address(selector, scope);
    let element = size_of::<T>();
    if element == 0 {
        return None;
    }
    let mut size: u32 = 0;
    // `AudioObjectGetPropertyData` with a null buffer is not a size query:
    // newer macOS rejects it with `'nope'`, which left every device list
    // empty. The size has its own call.
    // SAFETY: The address and size outlive the call; no qualifier is read.
    let status =
        unsafe { AudioObjectGetPropertyDataSize(object, &property, 0, ptr::null(), &mut size) };
    // A size that is not a whole number of elements would leave `values`
    // shorter than the byte count CoreAudio is told it may write.
    if status != 0 || size == 0 || !(size as usize).is_multiple_of(element) {
        return None;
    }
    let mut values = vec![T::default(); size as usize / element];
    // SAFETY: `values` holds exactly the byte count the query reported (a
    // nonzero whole number of elements), and CoreAudio writes no more than
    // that.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &property,
            0,
            ptr::null(),
            &mut size,
            values.as_mut_ptr().cast::<c_void>(),
        )
    };
    if status != 0 || !(size as usize).is_multiple_of(element) {
        return None;
    }
    // The property may report a smaller count than the size query did; keep
    // only the values it actually wrote.
    values.truncate((size as usize / element).min(values.len()));
    Some(values)
}

/// Reads a CFString property. CoreAudio hands back a +1 reference, which the
/// retained guard releases.
fn read_cf_string(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<String> {
    let property = address(selector, SCOPE_GLOBAL);
    let mut value: *const c_void = ptr::null();
    let mut size = size_of::<*const c_void>() as u32;
    // SAFETY: CoreAudio writes one CFString reference into `value`, which a
    // `CFRetained` then owns.
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            &property,
            0,
            ptr::null(),
            &mut size,
            (&raw mut value).cast::<c_void>(),
        )
    };
    if status != 0 || size as usize != size_of::<*const c_void>() {
        return None;
    }
    let pointer = std::ptr::NonNull::new(value as *mut CFString)?;
    // SAFETY: The status is success and `pointer` is the +1 reference
    // CoreAudio returned; the guard releases it exactly once.
    let text = unsafe { CFRetained::<CFString>::from_raw(pointer) };
    Some(text.to_string())
}

fn translate_uid(uid: &str) -> Option<AudioObjectID> {
    let string = CFString::from_str(uid);
    let reference = CFRetained::as_ptr(&string).as_ptr().cast::<c_void>();
    let property = address(PROPERTY_TRANSLATE_UID, SCOPE_GLOBAL);
    let mut device_id: AudioObjectID = 0;
    let mut size = size_of::<AudioObjectID>() as u32;
    // SAFETY: The qualifier is the CFString reference itself, whose address is
    // passed for the documented `sizeof(CFStringRef)` bytes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            SYSTEM_OBJECT,
            &property,
            size_of::<*const c_void>() as u32,
            (&raw const reference).cast::<c_void>(),
            &mut size,
            (&raw mut device_id).cast::<c_void>(),
        )
    };
    (status == 0 && device_id != 0).then_some(device_id)
}

fn property_settable(object: AudioObjectID, selector: AudioObjectPropertySelector) -> bool {
    let property = address(selector, SCOPE_GLOBAL);
    // SAFETY: A plain property query; CoreAudio writes one Boolean.
    if unsafe { AudioObjectHasProperty(object, &property) } == 0 {
        return false;
    }
    let mut settable: u8 = 0;
    // SAFETY: `settable` is a valid Boolean out-pointer.
    let status = unsafe { AudioObjectIsPropertySettable(object, &property, &mut settable) };
    status == 0 && settable != 0
}

fn write_f32(object: AudioObjectID, property: &AudioObjectPropertyAddress, level: f32) -> bool {
    let level = level.clamp(0.0, 1.0);
    // SAFETY: The address and the one `f32` that follows outlive the call.
    let status = unsafe {
        AudioObjectSetPropertyData(
            object,
            property,
            0,
            ptr::null(),
            size_of::<f32>() as u32,
            (&raw const level).cast::<c_void>(),
        )
    };
    status == 0
}

fn devices() -> Vec<AudioObjectID> {
    read_array::<AudioObjectID>(SYSTEM_OBJECT, PROPERTY_DEVICES, SCOPE_GLOBAL).unwrap_or_default()
}

fn transport(device_id: AudioObjectID) -> Option<u32> {
    read::<u32>(device_id, PROPERTY_TRANSPORT, SCOPE_GLOBAL)
}

fn is_bluetooth_transport(kind: u32) -> bool {
    kind == TRANSPORT_BLUETOOTH || kind == TRANSPORT_BLUETOOTH_LE
}

fn stream_count(device_id: AudioObjectID, scope: AudioObjectPropertyScope) -> Option<usize> {
    read_array::<AudioObjectID>(device_id, PROPERTY_STREAMS, scope).map(|streams| streams.len())
}

fn has_streams(device_id: AudioObjectID, scope: AudioObjectPropertyScope) -> bool {
    stream_count(device_id, scope).is_some_and(|count| count > 0)
}

fn device_uid(device_id: AudioObjectID) -> Option<String> {
    read_cf_string(device_id, PROPERTY_DEVICE_UID)
}

fn device_name(device_id: AudioObjectID) -> Option<String> {
    read_cf_string(device_id, PROPERTY_NAME)
}

fn related_audio_output(input_id: AudioObjectID) -> Option<AudioObjectID> {
    read_array::<AudioObjectID>(input_id, PROPERTY_RELATED_DEVICES, SCOPE_GLOBAL)?
        .into_iter()
        .find(|device| *device != input_id && has_streams(*device, SCOPE_OUTPUT))
}

fn swapped_output_uid(input_uid: &str) -> Option<AudioObjectID> {
    let stem = input_uid.strip_suffix(":input")?;
    translate_uid(&format!("{stem}:output"))
}

fn stereo_hfp_capable(output_id: AudioObjectID) -> bool {
    let supported = read_with_status::<u32>(output_id, STEREO_HFP_SUPPORTED, SCOPE_GLOBAL);
    let enabled = read_with_status::<u32>(output_id, STEREO_HFP_ENABLED, SCOPE_GLOBAL);
    if supported.value != Some(1) || enabled.value != Some(1) {
        tracing::debug!(
            output_id,
            shsp_status = supported.status,
            shsp_size = supported.size,
            shen_status = enabled.status,
            shen_size = enabled.size,
            "Stereo HFP capability properties are not both enabled"
        );
        return false;
    }
    property_settable(output_id, BLUETOOTH_FORMAT)
}

/// CoreAudio's view of the paired headset.
#[derive(Default)]
pub struct CoreAudioHal {
    warm: Option<(AudioObjectID, WarmInputHold)>,
}

impl CoreAudioHal {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every audio device CoreAudio currently enumerates, for the read-only
    /// UID round-trip test.
    #[cfg(test)]
    pub fn all_devices(&self) -> Vec<AudioObjectID> {
        devices()
    }

    /// The UID of the Bluetooth input called `name`, such as Hex's saved
    /// microphone, never opening it.
    pub fn bluetooth_input_uid_named(&self, name: &str) -> Option<String> {
        devices().into_iter().find_map(|device| {
            let is_bluetooth = transport(device).is_some_and(is_bluetooth_transport);
            (is_bluetooth
                && has_streams(device, SCOPE_INPUT)
                && device_name(device).as_deref() == Some(name))
            .then(|| device_uid(device))
            .flatten()
        })
    }
}

impl BluetoothHal for CoreAudioHal {
    fn find_headset_for_input_uid(&self, input_uid: &str) -> Option<HeadsetTarget> {
        let input_id = translate_uid(input_uid)?;
        if !transport(input_id).is_some_and(is_bluetooth_transport)
            || !has_streams(input_id, SCOPE_INPUT)
        {
            return None;
        }
        let output_id = related_audio_output(input_id)
            .or_else(|| swapped_output_uid(input_uid).filter(|id| has_streams(*id, SCOPE_OUTPUT)))
            .or_else(|| has_streams(input_id, SCOPE_OUTPUT).then_some(input_id))?;
        Some(HeadsetTarget {
            output_id,
            input_id,
            input_uid: input_uid.to_owned(),
            output_uid: device_uid(output_id)?,
            stereo_hfp_capable: stereo_hfp_capable(output_id),
        })
    }

    fn current_profile(&self, output_id: AudioObjectID) -> Option<AudioProfile> {
        read::<u32>(output_id, CURRENT_AUDIO_PROFILE, SCOPE_GLOBAL).map(AudioProfile::from_fourcc)
    }

    fn set_stereo_hfp(&self, output_id: AudioObjectID, enable: bool) -> Result<(), OSStatus> {
        let key = CFString::from_static_str("kBluetoothAudioDevicePropertyFormat");
        let value = CFNumber::new_i32(i32::from(enable));
        let dictionary = CFDictionary::from_slices(&[&*key], &[&*value]);
        let dictionary_ref = CFRetained::as_ptr(&dictionary).as_ptr().cast::<c_void>();
        let property = address(BLUETOOTH_FORMAT, SCOPE_GLOBAL);
        // SAFETY: The dictionary outlives the call, and its reference is the
        // property value CoreAudio expects, sized as one CFTypeRef.
        let status = unsafe {
            AudioObjectSetPropertyData(
                output_id,
                &property,
                0,
                ptr::null(),
                size_of::<*const c_void>() as u32,
                (&raw const dictionary_ref).cast::<c_void>(),
            )
        };
        (status == 0).then_some(()).ok_or(status)
    }

    fn is_alive(&self, output_id: AudioObjectID) -> bool {
        read::<u32>(output_id, PROPERTY_IS_ALIVE, SCOPE_GLOBAL).is_some_and(|alive| alive != 0)
    }

    fn is_running_somewhere(&self, output_id: AudioObjectID) -> bool {
        read::<u32>(output_id, PROPERTY_IS_RUNNING_SOMEWHERE, SCOPE_GLOBAL)
            .is_some_and(|running| running != 0)
    }

    fn input_running(&self, target: &HeadsetTarget) -> bool {
        if target.input_id == target.output_id {
            return crate::microphone_activity::input_recorders(&target.input_uid)
                .map_or(true, |recorders| !recorders.is_empty());
        }
        self.is_running_somewhere(target.input_id)
    }

    fn virtual_main_volume(&self, output_id: AudioObjectID) -> Option<f32> {
        read::<f32>(output_id, PROPERTY_VIRTUAL_MAIN_VOLUME, SCOPE_OUTPUT)
            .filter(|level| level.is_finite())
    }

    fn channel_volume(&self, output_id: AudioObjectID, channel: u8) -> Option<f32> {
        let property = channel_address(PROPERTY_VOLUME_SCALAR, channel);
        let mut value = 0.0_f32;
        let mut size = size_of::<f32>() as u32;
        // SAFETY: `value` is one `f32`, the property's documented size.
        let status = unsafe {
            AudioObjectGetPropertyData(
                output_id,
                &property,
                0,
                ptr::null(),
                &mut size,
                (&raw mut value).cast::<c_void>(),
            )
        };
        (status == 0 && size as usize == size_of::<f32>() && value.is_finite()).then_some(value)
    }

    fn set_virtual_main_volume(&self, output_id: AudioObjectID, level: f32) -> bool {
        write_f32(
            output_id,
            &address(PROPERTY_VIRTUAL_MAIN_VOLUME, SCOPE_OUTPUT),
            level,
        )
    }

    fn set_channel_volume(&self, output_id: AudioObjectID, channel: u8, level: f32) -> bool {
        write_f32(
            output_id,
            &channel_address(PROPERTY_VOLUME_SCALAR, channel),
            level,
        )
    }

    fn set_output_volume(
        &self,
        output_id: AudioObjectID,
        left: f32,
        right: f32,
        expected: AudioProfile,
    ) -> bool {
        if self
            .current_profile(output_id)
            .is_some_and(|profile| profile != expected)
        {
            return false;
        }
        let left = left.clamp(0.0, 1.0);
        let right = right.clamp(0.0, 1.0);
        let main = self.set_virtual_main_volume(output_id, (left + right) / 2.0);
        let left = self.set_channel_volume(output_id, 1, left);
        let right = self.set_channel_volume(output_id, 2, right);
        main || (left && right)
    }

    fn output_muted(&self, output_id: AudioObjectID) -> Option<bool> {
        read::<u32>(output_id, PROPERTY_MUTE, SCOPE_OUTPUT).map(|muted| muted != 0)
    }

    fn set_output_muted(&self, output_id: AudioObjectID, muted: bool) -> bool {
        let value = u32::from(muted);
        let property = address(PROPERTY_MUTE, SCOPE_OUTPUT);
        // SAFETY: The address and the one `u32` that follows outlive the call.
        let status = unsafe {
            AudioObjectSetPropertyData(
                output_id,
                &property,
                0,
                ptr::null(),
                size_of::<u32>() as u32,
                (&raw const value).cast::<c_void>(),
            )
        };
        status == 0
    }

    fn nominal_sample_rate(&self, device_id: AudioObjectID) -> Option<u32> {
        read::<f64>(device_id, PROPERTY_NOMINAL_SAMPLE_RATE, SCOPE_GLOBAL)
            .map(|rate| rate.round() as u32)
    }

    fn hold_warm_input(&mut self, input_id: AudioObjectID) -> bool {
        if self
            .warm
            .as_ref()
            .is_some_and(|(held, _)| *held == input_id)
        {
            return true;
        }
        self.warm = None;
        match WarmInputHold::start(input_id) {
            Ok(hold) => {
                self.warm = Some((input_id, hold));
                true
            }
            Err(status) => {
                tracing::warn!(
                    status,
                    input_id,
                    "could not hold the headset's microphone open"
                );
                false
            }
        }
    }

    fn release_warm_input(&mut self, input_id: AudioObjectID) {
        if self
            .warm
            .as_ref()
            .is_some_and(|(held, _)| *held == input_id)
        {
            self.warm = None;
        }
    }
}

/// A no-op IOProc with every stream switched off: the headset's microphone
/// stays open (so the profile does not fall back) while nothing is pulled or
/// stored. Stopping and destroying are idempotent, including from `Drop`.
pub struct WarmInputHold {
    device_id: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    started: bool,
}

impl WarmInputHold {
    fn start(device_id: AudioObjectID) -> Result<Self, OSStatus> {
        let mut proc_id: AudioDeviceIOProcID = ptr::null_mut();
        // SAFETY: A no-op IOProc with no client data; CoreAudio writes the new
        // proc ID into `proc_id`.
        let status = unsafe {
            AudioDeviceCreateIOProcID(device_id, idle_io_proc, ptr::null_mut(), &mut proc_id)
        };
        if status != 0 {
            return Err(status);
        }
        if proc_id.is_null() {
            return Err(ILLEGAL_OPERATION_ERROR);
        }
        let mut hold = Self {
            device_id,
            proc_id,
            started: false,
        };
        for scope in [SCOPE_INPUT, SCOPE_OUTPUT] {
            let Some(streams) = stream_count(device_id, scope) else {
                continue;
            };
            if streams > 0 {
                set_stream_usage(device_id, proc_id, scope, streams)?;
            }
        }
        // SAFETY: The IOProc was created on this device and its stream usage
        // is set; `hold` destroys it if starting fails.
        let status = unsafe { AudioDeviceStart(device_id, proc_id) };
        if status != 0 {
            return Err(status);
        }
        hold.started = true;
        Ok(hold)
    }

    fn release(&mut self) {
        if self.started {
            // SAFETY: The proc was started on this device.
            let _ = unsafe { AudioDeviceStop(self.device_id, self.proc_id) };
            self.started = false;
        }
        if !self.proc_id.is_null() {
            // SAFETY: The proc was created on this device and is stopped.
            let _ = unsafe { AudioDeviceDestroyIOProcID(self.device_id, self.proc_id) };
            self.proc_id = ptr::null_mut();
        }
    }
}

impl Drop for WarmInputHold {
    fn drop(&mut self) {
        self.release();
    }
}

/// Switches every stream in one direction off for `proc_id`.
fn set_stream_usage(
    device_id: AudioObjectID,
    proc_id: AudioDeviceIOProcID,
    scope: AudioObjectPropertyScope,
    streams: usize,
) -> Result<(), OSStatus> {
    let bytes = STREAM_USAGE_HEADER + streams * size_of::<u32>();
    let mut storage = vec![0_u64; bytes.div_ceil(size_of::<u64>())];
    // SAFETY: The allocation is 8-byte aligned and long enough for the
    // pointer, the count and `streams` zeroed flags.
    unsafe {
        let base = storage.as_mut_ptr().cast::<u8>();
        base.cast::<AudioDeviceIOProcID>().write(proc_id);
        base.add(size_of::<AudioDeviceIOProcID>())
            .cast::<u32>()
            .write(u32::try_from(streams).unwrap_or(u32::MAX));
    }
    let property = address(PROPERTY_IO_PROC_STREAM_USAGE, scope);
    // SAFETY: `storage` holds a complete AudioHardwareIOProcStreamUsage that
    // outlives the call.
    let status = unsafe {
        AudioObjectSetPropertyData(
            device_id,
            &property,
            0,
            ptr::null(),
            bytes as u32,
            storage.as_ptr().cast::<c_void>(),
        )
    };
    (status == 0).then_some(()).ok_or(status)
}

unsafe extern "C" fn idle_io_proc(
    _in_device: AudioObjectID,
    _in_now: *const c_void,
    _in_input_data: *const AudioBufferList,
    _in_input_time: *const c_void,
    _out_output_data: *mut AudioBufferList,
    _in_output_time: *const c_void,
    _in_client_data: *mut c_void,
) -> OSStatus {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `kAudioHardwarePropertyDefaultOutputDevice`.
    const DEFAULT_OUTPUT_DEVICE: AudioObjectPropertySelector = u32::from_be_bytes(*b"dOut");

    /// Read-only, and safe with or without AirPods connected: every device
    /// CoreAudio enumerates reports a UID that translates back to it, which
    /// fails if the device UID selector drifts from `'uid '` to `'uidd'`.
    #[test]
    fn device_uids_translate_back_to_their_devices() {
        let hal = CoreAudioHal::new();
        let devices = hal.all_devices();
        // A machine with a default output device has at least one device, so
        // an empty list here means enumeration itself failed.
        let default_output =
            read::<AudioObjectID>(SYSTEM_OBJECT, DEFAULT_OUTPUT_DEVICE, SCOPE_GLOBAL).unwrap_or(0);
        if default_output != 0 {
            assert!(
                devices.contains(&default_output),
                "the default output device {default_output} was not enumerated"
            );
        }
        let mut checked = 0;
        for device in devices {
            let Some(uid) = device_uid(device).filter(|uid| !uid.is_empty()) else {
                continue;
            };
            checked += 1;
            assert_eq!(
                translate_uid(&uid),
                Some(device),
                "device {device} reported a UID that did not translate back"
            );
        }
        if !hal.all_devices().is_empty() {
            assert!(checked > 0, "no enumerated device reported a UID");
        }
    }

    /// `'uid '` with a trailing space, never `'uidd'`, which is
    /// `kAudioHardwarePropertyTranslateUIDToDevice`.
    #[test]
    fn the_device_uid_selector_is_not_the_translate_selector() {
        assert_eq!(PROPERTY_DEVICE_UID, 0x7569_6420);
        assert_ne!(PROPERTY_DEVICE_UID, PROPERTY_TRANSLATE_UID);
    }
}
