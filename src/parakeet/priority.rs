use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(target_os = "macos")]
pub(crate) fn prioritize_inference_thread() {
    // ggml worker pthreads start at default QoS instead of inheriting this
    // class; GGUF sessions use one decoder thread so decoding stays here.
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: This configures only the calling worker thread using the public
    // macOS pthread QoS API. Relative priority zero is valid for this class.
    let status = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
    if status == 0 {
        tracing::info!("dictation inference worker uses user-interactive QoS");
    } else {
        tracing::warn!(status, "could not raise dictation inference worker QoS");
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn prioritize_inference_thread() {}

static DICTATION_INFERENCE: AtomicUsize = AtomicUsize::new(0);

pub(super) struct DictationInference;

impl DictationInference {
    pub(super) fn begin() -> Self {
        DICTATION_INFERENCE.fetch_add(1, Ordering::AcqRel);
        Self
    }
}

impl Drop for DictationInference {
    fn drop(&mut self) {
        DICTATION_INFERENCE.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Whether dictation is capturing or running inference. Meeting
/// transcription starts no chunk while this holds. A capture counts from its
/// press: a chunk already running then finishes during the hold threshold
/// and release tail, before the clip needs the model.
pub(crate) fn dictation_busy() -> bool {
    DICTATION_INFERENCE.load(Ordering::Acquire) > 0
        || crate::audio::recording_environment::capture_active()
        || crate::audio::recording_environment::intentional_recording_active()
}

/// Runs `work` at utility QoS on the dictation inference thread, then
/// restores its user-interactive class.
pub(crate) fn at_background_priority<R>(work: impl FnOnce() -> R) -> R {
    const QOS_CLASS_USER_INTERACTIVE: u32 = 0x21;
    const QOS_CLASS_UTILITY: u32 = 0x11;
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: These configure only the calling thread using the public macOS
    // pthread QoS API. Relative priority zero is valid for both classes.
    unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0) };
    let result = work();
    unsafe { pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0) };
    result
}

/// Runs the calling thread at utility QoS for background transcription.
pub(crate) fn deprioritize_background_thread() {
    const QOS_CLASS_UTILITY: u32 = 0x11;
    unsafe extern "C" {
        fn pthread_set_qos_class_self_np(qos_class: u32, relative_priority: i32) -> i32;
    }
    // SAFETY: This configures only the calling thread using the public macOS
    // pthread QoS API. Relative priority zero is valid for this class.
    let status = unsafe { pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0) };
    if status != 0 {
        tracing::warn!(status, "could not lower background transcription QoS");
    }
}
