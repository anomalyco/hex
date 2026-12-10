//! Labs › Backup microphone (macOS): a saved microphone that is listed and
//! opens but delivers only digital silence, such as a wireless receiver whose
//! transmitter is off, hands the dictation to a backup. Every fresh open of
//! the saved microphone opens the backup beside it and listens to both for a
//! moment. The saved microphone wins as soon as it carries any sound; when it
//! stays silent the backup records the dictation from its own first chunk, so
//! nothing is lost. The next open checks the saved microphone again. A
//! Bluetooth backup opens only once the saved microphone proved silent, so a
//! headset never drops into call audio for a check it doesn't win.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use super::CaptureInstant;
use super::instant::duration_for_frames;
use super::open::{OpenRequest, SelectedFallback};
use super::stream::{AudioInput, AudioInputEvent, Opened, Selection};
use super::transport::Transport;

/// Audio the saved microphone must deliver as exact zeros to count as
/// silent. A real microphone carries room noise within milliseconds, but
/// some open on a short run of zeros, so one chunk proves nothing.
const SILENCE_PROOF: Duration = Duration::from_millis(300);
/// The longest the check waits for that audio. A saved microphone that
/// delivers less in this time is no more usable than a silent one.
const CHECK_LIMIT: Duration = Duration::from_millis(1_500);
/// How long each look at the saved microphone waits for a chunk.
const POLL: Duration = Duration::from_millis(10);

type Chunks = Vec<(Vec<f32>, CaptureInstant)>;

/// The saved microphone and the backup that stood in for it at the last
/// open, until the dictation that open was for reads them for its notice.
static STOOD_IN: Mutex<Option<(String, String)>> = Mutex::new(None);

/// The backup Labs › Backup microphone names while it's on; `Some(None)` is
/// System default.
pub(super) fn configured() -> Option<Option<String>> {
    crate::labs::backup_microphone().then(crate::labs::backup_microphone_device)
}

/// Whether `backup` resolves to a Bluetooth input, read without opening it.
pub(super) fn resolves_to_bluetooth(backup: Option<&str>) -> bool {
    #[cfg(target_os = "macos")]
    return super::open::bluetooth_idle_device(None, backup).is_some();
    #[cfg(not(target_os = "macos"))]
    {
        let _ = backup;
        false
    }
}

/// The saved microphone and the backup that stood in for it at the last
/// open, read once: the dictation that open was for names them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn take_stand_in() -> Option<(String, String)> {
    stood_in().take()
}

fn stood_in() -> std::sync::MutexGuard<'static, Option<(String, String)>> {
    STOOD_IN.lock().unwrap_or_else(|error| error.into_inner())
}

/// What listening to the saved microphone found.
enum Verdict {
    Sound,
    Silent,
    Failed(String),
}

/// The audio both inputs delivered while the check listened.
#[derive(Default)]
struct Heard {
    saved: Chunks,
    backup: Chunks,
    backup_failed: bool,
}

/// Opens what `request` asks for through `open`. While Labs › Backup
/// microphone names a `backup`, a fresh open of the saved microphone is
/// checked: it is kept once it carries sound, and replaced by the backup,
/// with the audio the backup already delivered, when it stays silent.
/// `bluetooth` says whether the backup resolves to a Bluetooth input.
pub(super) fn open_checked(
    request: &OpenRequest,
    backup: Option<Option<String>>,
    open: &dyn Fn(&OpenRequest) -> Result<Opened>,
    bluetooth: &dyn Fn(Option<&str>) -> bool,
) -> Result<Opened> {
    let opened = open(request)?;
    let Some(backup) = backup else {
        return Ok(opened);
    };
    *stood_in() = None;
    let Opened::Input(saved) = opened else {
        return Ok(opened);
    };
    if !checks(request, &saved) {
        return Ok(Opened::Input(saved));
    }
    let deferred = bluetooth(backup.as_deref());
    let mut beside = (!deferred)
        .then(|| open_backup(request, backup.clone(), open, &saved.device_name))
        .flatten();
    let started = Instant::now();
    let (verdict, mut heard) = listen(&saved, beside_input(&beside), started + CHECK_LIMIT);
    if let Verdict::Sound = verdict {
        tracing::debug!(
            device = %saved.device_name,
            check_ms = started.elapsed().as_millis() as u64,
            "the saved microphone carries sound; closing the backup"
        );
        saved.replay(heard.saved);
        return Ok(Opened::Input(saved));
    }
    if heard.backup_failed {
        beside = None;
        heard.backup.clear();
    }
    if deferred {
        beside = open_backup(request, backup, open, &saved.device_name);
    }
    let backup_name = match &beside {
        Some(Opened::Input(input)) => input.device_name.clone(),
        Some(Opened::Unchanged { .. }) => request.keep.clone().unwrap_or_default(),
        None => {
            return match verdict {
                Verdict::Failed(error) => Err(eyre!(error)),
                _ => {
                    saved.replay(heard.saved);
                    Ok(Opened::Input(saved))
                }
            };
        }
    };
    tracing::warn!(
        saved = %saved.device_name,
        backup = %backup_name,
        failed = matches!(verdict, Verdict::Failed(_)),
        "the saved microphone delivered only silence; the backup microphone records this dictation"
    );
    *stood_in() = Some((saved.device_name.clone(), backup_name));
    Ok(match beside {
        Some(Opened::Input(mut input)) => {
            input.selection = Selection::Silent;
            input.replay(heard.backup);
            Opened::Input(input)
        }
        _ => Opened::Unchanged {
            selection: Selection::Silent,
        },
    })
}

/// Whether this open is the saved microphone itself, fresh, and worth
/// checking. A Bluetooth microphone is passed: it disappears when it
/// disconnects, and opens on a stretch of near silence while it switches
/// profiles. `--device` and a pinned capture record what they name.
fn checks(request: &OpenRequest, saved: &AudioInput) -> bool {
    request.device_override.is_none()
        && request.selected_device.as_deref() == Some(saved.device_name.as_str())
        && saved.selection == Selection::InUse
        && saved.transport != Transport::Bluetooth
}

/// Opens the backup as System default or by name, which falls back to System
/// default while it isn't connected. A backup that would not open, or that
/// resolves to the saved microphone itself, is none.
fn open_backup(
    request: &OpenRequest,
    backup: Option<String>,
    open: &dyn Fn(&OpenRequest) -> Result<Opened>,
    saved: &str,
) -> Option<Opened> {
    let backup_request = OpenRequest {
        stereo_hfp: request.stereo_hfp,
        device_override: None,
        selected_device: backup,
        fallback: SelectedFallback::Immediate,
        keep: request.keep.clone(),
        avoids_bluetooth: request.avoids_bluetooth,
        call_input: None,
        renegotiate_rate: false,
        voice_processing: request.voice_processing,
        voice_processing_fallback: request.voice_processing_fallback,
        allow_direct_airpods: false,
    };
    match open(&backup_request) {
        Ok(Opened::Input(input)) if input.device_name == saved => {
            tracing::debug!(device = %saved, "the backup microphone resolves to the saved one");
            None
        }
        Ok(opened) => Some(opened),
        Err(error) => {
            tracing::warn!(
                error = format!("{error:#}"),
                "the backup microphone would not open"
            );
            None
        }
    }
}

fn beside_input(beside: &Option<Opened>) -> Option<&AudioInput> {
    match beside {
        Some(Opened::Input(input)) => Some(input),
        _ => None,
    }
}

/// Listens to the saved microphone until it carries sound, proves silent, or
/// `deadline` passes, keeping what both inputs deliver meanwhile.
fn listen(saved: &AudioInput, backup: Option<&AudioInput>, deadline: Instant) -> (Verdict, Heard) {
    let mut heard = Heard::default();
    let mut zeros = 0;
    let verdict = loop {
        if let Some(backup) = backup {
            drain(backup, &mut heard);
        }
        if Instant::now() >= deadline {
            break Verdict::Silent;
        }
        match saved.recv_timeout(POLL) {
            AudioInputEvent::Chunk {
                samples,
                captured_through,
            } => {
                let sound = samples.iter().any(|sample| *sample != 0.0);
                zeros += samples.len();
                heard.saved.push((samples, captured_through));
                if sound {
                    break Verdict::Sound;
                }
                if duration_for_frames(zeros, saved.sample_rate) >= SILENCE_PROOF {
                    break Verdict::Silent;
                }
            }
            AudioInputEvent::Timeout => {}
            AudioInputEvent::StreamFailed(error) => break Verdict::Failed(error),
            // Voice processing restarted its engine: the microphone itself
            // isn't the problem, so the check leaves it be.
            AudioInputEvent::StreamReconfigured => break Verdict::Sound,
        }
    };
    if let Some(backup) = backup {
        drain(backup, &mut heard);
    }
    (verdict, heard)
}

/// Keeps every chunk the backup has delivered so far.
fn drain(backup: &AudioInput, heard: &mut Heard) {
    while !heard.backup_failed {
        match backup.recv_timeout(Duration::ZERO) {
            AudioInputEvent::Chunk {
                samples,
                captured_through,
            } => heard.backup.push((samples, captured_through)),
            AudioInputEvent::Timeout => return,
            AudioInputEvent::StreamFailed(_) | AudioInputEvent::StreamReconfigured => {
                heard.backup_failed = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc::Sender;

    use super::*;

    type Feed = Sender<(Vec<f32>, CaptureInstant)>;

    const CHUNK: usize = 480;

    fn request(selected: Option<&str>) -> OpenRequest {
        OpenRequest {
            stereo_hfp: true,
            device_override: None,
            selected_device: selected.map(str::to_owned),
            fallback: SelectedFallback::AfterRetries,
            keep: None,
            avoids_bluetooth: true,
            call_input: None,
            renegotiate_rate: false,
            voice_processing: false,
            voice_processing_fallback: false,
            allow_direct_airpods: true,
        }
    }

    /// A microphone named `name` that has already delivered `chunks` of
    /// `level`, and the feed that keeps it running.
    fn microphone(name: &str, level: f32, chunks: usize) -> (AudioInput, Feed) {
        let (mut input, feed) = AudioInput::channel_for_test();
        input.device_name = name.into();
        for index in 0..chunks {
            let through = CaptureInstant::from_nanos(1_000_000_000 + index as u64 * 10_000_000);
            feed.send((vec![level; CHUNK], through)).unwrap();
        }
        (input, feed)
    }

    /// An opener that hands each request its microphone by saved name
    /// (`None` is System default), recording every name it's asked for.
    struct Opener {
        microphones: Mutex<Vec<(Option<String>, AudioInput)>>,
        _feeds: Mutex<Vec<Feed>>,
        asked: Mutex<Vec<Option<String>>>,
    }

    impl Opener {
        fn new(microphones: Vec<(Option<&str>, AudioInput, Feed)>) -> Arc<Self> {
            let (inputs, feeds) = microphones
                .into_iter()
                .map(|(name, input, feed)| ((name.map(str::to_owned), input), feed))
                .unzip();
            Arc::new(Self {
                microphones: Mutex::new(inputs),
                _feeds: Mutex::new(feeds),
                asked: Mutex::new(Vec::new()),
            })
        }

        fn open(&self, request: &OpenRequest) -> Result<Opened> {
            self.asked
                .lock()
                .unwrap()
                .push(request.selected_device.clone());
            let mut microphones = self.microphones.lock().unwrap();
            let index = microphones
                .iter()
                .position(|(name, _)| *name == request.selected_device)
                .ok_or_else(|| eyre!("not connected"))?;
            Ok(Opened::Input(Box::new(microphones.remove(index).1)))
        }

        fn asked(&self) -> Vec<Option<String>> {
            self.asked.lock().unwrap().clone()
        }
    }

    fn opened(result: Result<Opened>) -> AudioInput {
        match result.expect("an input opens") {
            Opened::Input(input) => *input,
            Opened::Unchanged { .. } => panic!("expected a fresh input"),
        }
    }

    fn levels(input: &AudioInput) -> Vec<f32> {
        let mut levels = Vec::new();
        while let AudioInputEvent::Chunk { samples, .. } = input.recv_timeout(Duration::ZERO) {
            levels.push(samples[0]);
        }
        levels
    }

    fn check(
        opener: &Arc<Opener>,
        selected: Option<&str>,
        backup: Option<Option<String>>,
        bluetooth: bool,
    ) -> Result<Opened> {
        let open = |request: &OpenRequest| opener.open(request);
        open_checked(&request(selected), backup, &open, &|_| bluetooth)
    }

    #[test]
    fn a_silent_saved_microphone_hands_the_dictation_to_the_backup_with_its_audio() {
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 40);
        let (rode, rode_feed) = microphone("RODE NT-USB", 0.02, 3);
        let opener = Opener::new(vec![
            (Some("Wireless Mic Rx"), receiver, receiver_feed),
            (Some("RODE NT-USB"), rode, rode_feed),
        ]);

        let input = opened(check(
            &opener,
            Some("Wireless Mic Rx"),
            Some(Some("RODE NT-USB".into())),
            false,
        ));

        assert_eq!(input.device_name, "RODE NT-USB");
        assert_eq!(input.selection, Selection::Silent);
        assert_eq!(levels(&input), vec![0.02; 3]);
        assert_eq!(
            take_stand_in(),
            Some(("Wireless Mic Rx".into(), "RODE NT-USB".into()))
        );
    }

    #[test]
    fn a_saved_microphone_with_sound_keeps_the_dictation_and_its_first_audio() {
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 2);
        receiver_feed
            .send((vec![0.01; CHUNK], CaptureInstant::from_nanos(1_020_000_000)))
            .unwrap();
        let (rode, rode_feed) = microphone("RODE NT-USB", 0.02, 3);
        let opener = Opener::new(vec![
            (Some("Wireless Mic Rx"), receiver, receiver_feed),
            (None, rode, rode_feed),
        ]);

        let input = opened(check(&opener, Some("Wireless Mic Rx"), Some(None), false));

        assert_eq!(input.device_name, "Wireless Mic Rx");
        assert_eq!(input.selection, Selection::InUse);
        assert_eq!(levels(&input), vec![0.0, 0.0, 0.01]);
        assert_eq!(take_stand_in(), None);
        // The backup opened beside it for the check.
        assert_eq!(opener.asked(), vec![Some("Wireless Mic Rx".into()), None]);
    }

    #[test]
    fn a_bluetooth_backup_opens_only_once_the_saved_microphone_proved_silent() {
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.01, 1);
        let (pods, pods_feed) = microphone("AirPods", 0.02, 1);
        let opener = Opener::new(vec![
            (Some("Wireless Mic Rx"), receiver, receiver_feed),
            (Some("AirPods"), pods, pods_feed),
        ]);
        let input = opened(check(
            &opener,
            Some("Wireless Mic Rx"),
            Some(Some("AirPods".into())),
            true,
        ));
        assert_eq!(input.device_name, "Wireless Mic Rx");
        assert_eq!(opener.asked(), vec![Some("Wireless Mic Rx".into())]);

        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 40);
        let (pods, pods_feed) = microphone("AirPods", 0.02, 1);
        let opener = Opener::new(vec![
            (Some("Wireless Mic Rx"), receiver, receiver_feed),
            (Some("AirPods"), pods, pods_feed),
        ]);
        let input = opened(check(
            &opener,
            Some("Wireless Mic Rx"),
            Some(Some("AirPods".into())),
            true,
        ));
        assert_eq!(input.device_name, "AirPods");
        assert_eq!(input.selection, Selection::Silent);
        assert_eq!(
            opener.asked(),
            vec![Some("Wireless Mic Rx".into()), Some("AirPods".into())]
        );
        take_stand_in();
    }

    #[test]
    fn a_silent_saved_microphone_stays_when_no_backup_opens() {
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 40);
        let opener = Opener::new(vec![(Some("Wireless Mic Rx"), receiver, receiver_feed)]);

        let input = opened(check(
            &opener,
            Some("Wireless Mic Rx"),
            Some(Some("RODE NT-USB".into())),
            false,
        ));

        assert_eq!(input.device_name, "Wireless Mic Rx");
        assert_eq!(input.selection, Selection::InUse);
        assert_eq!(levels(&input).len(), 40);
        assert_eq!(take_stand_in(), None);
    }

    #[test]
    fn a_backup_that_resolves_to_the_saved_microphone_is_no_backup() {
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 40);
        let (again, again_feed) = microphone("Wireless Mic Rx", 0.0, 40);
        let opener = Opener::new(vec![
            (Some("Wireless Mic Rx"), receiver, receiver_feed),
            (None, again, again_feed),
        ]);

        let input = opened(check(&opener, Some("Wireless Mic Rx"), Some(None), false));

        assert_eq!(input.selection, Selection::InUse);
        assert_eq!(take_stand_in(), None);
    }

    #[test]
    fn only_the_saved_microphone_itself_is_checked() {
        // The lab is off.
        let (receiver, receiver_feed) = microphone("Wireless Mic Rx", 0.0, 1);
        let opener = Opener::new(vec![(Some("Wireless Mic Rx"), receiver, receiver_feed)]);
        let input = opened(check(&opener, Some("Wireless Mic Rx"), None, false));
        assert_eq!(input.device_name, "Wireless Mic Rx");
        assert_eq!(opener.asked().len(), 1);

        // System default is saved: there is no saved microphone to check.
        let (default, default_feed) = microphone("MacBook Pro Microphone", 0.0, 1);
        let opener = Opener::new(vec![(None, default, default_feed)]);
        let input = opened(check(&opener, None, Some(None), false));
        assert_eq!(input.device_name, "MacBook Pro Microphone");
        assert_eq!(opener.asked().len(), 1);

        // A Bluetooth saved microphone opens on near silence while it
        // switches profiles.
        let (mut pods, pods_feed) = microphone("AirPods", 0.0, 1);
        pods.transport = Transport::Bluetooth;
        let opener = Opener::new(vec![(Some("AirPods"), pods, pods_feed)]);
        let input = opened(check(&opener, Some("AirPods"), Some(None), false));
        assert_eq!(input.device_name, "AirPods");
        assert_eq!(opener.asked().len(), 1);
    }
}
