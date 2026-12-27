//! System default on Linux passes over a Bluetooth headset. Hex records
//! through ALSA's default device, which PipeWire (or PulseAudio) routes to
//! its default source and cannot name another one, so when that source is
//! Bluetooth Hex moves its own capture streams to the built-in microphone,
//! else the first other hardware input, passing over any whose active port
//! the sound server reports unplugged (an empty headset jack records only
//! silence). A microphone picked in Settings is one of the sound server's
//! sources, and Hex moves its streams to it the same way. The streams are
//! marked so WirePlumber never remembers the move for the next launch.
//!
//! Without an ALSA plugin for the sound server (`pipewire-alsa`), ALSA's
//! default device is a sound card instead (the first one, unless ALSA's own
//! configuration names another), so Hex's stream never reaches the sound
//! server and none of this can move it (#3970). Hex notices when the sound
//! server lists microphones but never its stream, and Settings says so.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde::Deserialize;

/// Properties every PipeWire ALSA stream Hex opens carries: no remembered
/// target, so a move lasts only for that stream, and Hex's PID to find it.
const STREAM_PROPERTIES: &str = "PIPEWIRE_ALSA";
const PID_PROPERTY: &str = "hex.process.id";
/// The PID every sound server stream carries, which streams through
/// PulseAudio's ALSA plugin have without [`STREAM_PROPERTIES`].
const APPLICATION_PID_PROPERTY: &str = "application.process.id";
/// How long a new stream has to appear in the sound server.
const STREAM_DEADLINE: Duration = Duration::from_secs(2);
const STREAM_POLL: Duration = Duration::from_millis(50);

/// Marks the PipeWire ALSA streams this process opens. Called on the main
/// thread before Hex starts any other thread.
pub(crate) fn mark_streams() {
    if std::env::var_os(STREAM_PROPERTIES).is_some() {
        return;
    }
    let properties = stream_properties(std::process::id());
    // SAFETY: No other thread exists yet to read the environment.
    unsafe { std::env::set_var(STREAM_PROPERTIES, properties) };
}

/// The stream properties: a stable `hex` application and node name (the
/// ALSA plugin otherwise names it after the binary with spaces, which
/// varies by packaging), so tools such as audio idle inhibitors can tell
/// Hex's microphone stream apart and ignore it. `media.role` is deliberately
/// left unset so WirePlumber's communication policy never forces an A2DP
/// headset into hands-free mode on its own.
fn stream_properties(pid: u32) -> String {
    format!(
        "{{ state.restore-target = false, application.name = \"{STREAM_NAME}\", \
         node.name = \"{STREAM_NAME}\", {PID_PROPERTY} = {pid} }}"
    )
}

const STREAM_NAME: &str = "hex";

#[derive(Deserialize)]
struct Source {
    index: u32,
    name: String,
    description: String,
    #[serde(default)]
    properties: std::collections::HashMap<String, String>,
    #[serde(default)]
    ports: Vec<Port>,
    #[serde(default)]
    active_port: Option<String>,
}

#[derive(Deserialize)]
struct Port {
    name: String,
    #[serde(default)]
    availability: String,
}

impl Source {
    fn property(&self, key: &str) -> Option<&str> {
        self.properties.get(key).map(String::as_str)
    }

    fn is_bluetooth(&self) -> bool {
        self.property("device.api") == Some("bluez5") || self.name.starts_with("bluez_")
    }

    /// A hardware microphone: not a monitor, loopback, filter or virtual
    /// device, which may record silence or Hex itself.
    fn is_hardware_input(&self) -> bool {
        self.property("device.api") == Some("alsa")
            && self.property("device.class") != Some("monitor")
            && !self.name.ends_with(".monitor")
    }

    /// The sound server reports the active port unplugged, such as an empty
    /// headset jack, which records only silence.
    fn is_unplugged(&self) -> bool {
        let Some(active) = self.active_port.as_deref() else {
            return false;
        };
        self.ports
            .iter()
            .any(|port| port.name == active && port.availability == "not available")
    }
}

#[derive(Deserialize)]
struct SourceOutput {
    index: u32,
    source: u32,
    #[serde(default)]
    properties: std::collections::HashMap<String, String>,
}

/// The Bluetooth default source and the input standing in for it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct StandIn {
    pub(crate) bluetooth: String,
    pub(crate) input: String,
    input_name: String,
    bluetooth_index: u32,
}

/// Whether the last capture stream Hex opened through ALSA's default device
/// never reached the sound server that lists the microphones.
static DEFAULT_BYPASSES_SOUND_SERVER: AtomicBool = AtomicBool::new(false);

/// Whether ALSA's default device records from a sound card directly rather
/// than through the sound server, as found by the last open.
pub(crate) fn default_bypasses_sound_server() -> bool {
    DEFAULT_BYPASSES_SOUND_SERVER.load(Ordering::Acquire)
}

/// Records whether ALSA's default device skips the sound server. A change
/// lists the inputs again, so Settings shows or clears its note without
/// reopening the microphone.
fn set_default_bypasses_sound_server(bypasses: bool) {
    if DEFAULT_BYPASSES_SOUND_SERVER.swap(bypasses, Ordering::AcqRel) == bypasses {
        return;
    }
    crate::audio::notify_input_listing_changed();
    if bypasses {
        tracing::warn!(
            "ALSA's default device skips the sound server (is pipewire-alsa installed?), \
             so Hex records from another sound card"
        );
    }
}

/// Where this process's capture streams record after [`route_streams_to`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Routed {
    /// Every stream records from the saved microphone.
    Pinned,
    /// A stream records from another source and would not move yet.
    Elsewhere,
    /// The sound server lists none of this process's streams: ALSA's
    /// default device bypasses it.
    Bypassed,
}

/// The stand-in when the default source is Bluetooth and another hardware
/// input exists; `None` otherwise, or without a sound server to ask.
pub(crate) fn bluetooth_stand_in() -> Option<StandIn> {
    let default = pactl(&["get-default-source"])?;
    stand_in_for(default.trim(), &sources()?)
}

/// The sound server's sources, or `None` without a sound server to ask.
fn sources() -> Option<Vec<Source>> {
    serde_json::from_str(&pactl(&["-f", "json", "list", "sources"])?)
        .inspect_err(|error| tracing::debug!(%error, "could not read the sound server's sources"))
        .ok()
}

/// A microphone the sound server offers, which Settings can pin.
fn is_pinnable(source: &Source) -> bool {
    source.is_hardware_input() || source.is_bluetooth()
}

/// The microphones Settings offers on a sound server, by the names it shows
/// for them, or `None` without one. ALSA's own devices for the same cards
/// are left out: the sound server holds them, so they would not open (#3559).
pub(crate) fn pinnable_inputs() -> Option<Vec<String>> {
    Some(pinnable_names(&sources()?))
}

fn pinnable_names(sources: &[Source]) -> Vec<String> {
    let mut names = Vec::new();
    for source in sources.iter().filter(|source| is_pinnable(source)) {
        if !names.contains(&source.description) {
            names.push(source.description.clone());
        }
    }
    names
}

/// The sound server's microphone a saved microphone names.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PinnedSource {
    pub(crate) description: String,
    name: String,
    index: u32,
}

/// The sound server's microphone named `selected`, or `None` when it names
/// none (an ALSA device, or no sound server to ask).
pub(crate) fn pinned_source(selected: &str) -> Option<PinnedSource> {
    pinned_in(selected, &sources()?)
}

fn pinned_in(selected: &str, sources: &[Source]) -> Option<PinnedSource> {
    sources
        .iter()
        .filter(|source| is_pinnable(source))
        .find(|source| source.description == selected)
        .map(|source| PinnedSource {
            description: source.description.clone(),
            name: source.name.clone(),
            index: source.index,
        })
}

/// Moves this process's capture streams to `pinned` from whichever source
/// they are on, waiting up to two seconds for a just-opened stream to appear
/// when `wait_for_stream`, else looking once. Reports whether every one of
/// them records from `pinned`: ALSA's default device is the only one that
/// records through the sound server, so until then Hex records from another
/// source. Called from the open, which never runs on the capture callback.
pub(crate) fn route_streams_to(pinned: &PinnedSource, wait_for_stream: bool) -> Routed {
    let pid = std::process::id();
    let deadline = if wait_for_stream {
        STREAM_DEADLINE
    } else {
        Duration::ZERO
    };
    let started = Instant::now();
    let on_pinned_now = || {
        own_streams(pid).is_some_and(|own| {
            let (to_move, on_pinned) = streams_to_move(&own, pinned.index);
            to_move.is_empty() && on_pinned
        })
    };
    loop {
        let own = own_streams(pid);
        if own.as_ref().is_some_and(|own| !own.is_empty()) {
            set_default_bypasses_sound_server(false);
        }
        let (to_move, on_pinned) =
            streams_to_move(own.as_deref().unwrap_or_default(), pinned.index);
        if to_move.is_empty() && on_pinned {
            return Routed::Pinned;
        }
        for index in &to_move {
            pactl(&["move-source-output", &index.to_string(), &pinned.name]);
        }
        if started.elapsed() >= deadline {
            if !to_move.is_empty() {
                return if on_pinned_now() {
                    Routed::Pinned
                } else {
                    Routed::Elsewhere
                };
            }
            // Only a sound server that answered, and listed no stream of
            // Hex's even after the wait for a new one, shows the bypass.
            return match own {
                Some(own) if own.is_empty() && wait_for_stream => {
                    set_default_bypasses_sound_server(true);
                    Routed::Bypassed
                }
                Some(own) if own.is_empty() && default_bypasses_sound_server() => Routed::Bypassed,
                _ => Routed::Elsewhere,
            };
        }
        std::thread::sleep(STREAM_POLL);
    }
}

/// After a stream opens on ALSA's default device, notes in the background
/// whether it reached the sound server, when one lists microphones, so
/// Settings can say System default records from another card.
pub(crate) fn check_default_reaches_sound_server() {
    let spawned = std::thread::Builder::new()
        .name("input-route-check".into())
        .spawn(|| {
            if !sources().is_some_and(|sources| sources.iter().any(is_pinnable)) {
                return;
            }
            let pid = std::process::id();
            let started = Instant::now();
            loop {
                match own_streams(pid) {
                    None => return,
                    Some(own) if !own.is_empty() => {
                        set_default_bypasses_sound_server(false);
                        return;
                    }
                    Some(_) if started.elapsed() >= STREAM_DEADLINE => {
                        set_default_bypasses_sound_server(true);
                        return;
                    }
                    Some(_) => std::thread::sleep(STREAM_POLL),
                }
            }
        });
    if let Err(error) = spawned {
        tracing::debug!(%error, "could not start checking the microphone's route");
    }
}

/// What to add to the error when ALSA's default device would not open.
const DEFAULT_OPEN_FAILED_HINT: &str = "ALSA's default device does not reach the sound server; \
     install pipewire-alsa, then restart Hex";

/// After ALSA's default device would not open, returns the error with a
/// `pipewire-alsa` hint when the sound server lists microphones. Without
/// the ALSA plugin, ALSA's default is a sound card that may have no capture
/// device at all (an HDMI-only first card), so the open fails before any
/// stream could be looked for in the sound server (#4599). Settings shows
/// the same note as when the stream opens on the wrong card.
pub(crate) fn explain_default_open_failure(
    error: color_eyre::eyre::Report,
) -> color_eyre::eyre::Report {
    let lists_microphones = sources().is_some_and(|sources| sources.iter().any(is_pinnable));
    with_default_open_hint(error, lists_microphones)
}

fn with_default_open_hint(
    error: color_eyre::eyre::Report,
    lists_microphones: bool,
) -> color_eyre::eyre::Report {
    if !lists_microphones {
        return error;
    }
    set_default_bypasses_sound_server(true);
    color_eyre::eyre::eyre!("{error:#} ({DEFAULT_OPEN_FAILED_HINT})")
}

/// This process's capture streams, or `None` without a sound server to ask.
fn own_streams(pid: u32) -> Option<Vec<SourceOutput>> {
    let json = pactl(&["-f", "json", "list", "source-outputs"])?;
    let outputs = serde_json::from_str::<Vec<SourceOutput>>(&json).ok()?;
    Some(own_in(outputs, pid))
}

fn own_in(outputs: Vec<SourceOutput>, pid: u32) -> Vec<SourceOutput> {
    let pid = pid.to_string();
    outputs
        .into_iter()
        .filter(|output| {
            [PID_PROPERTY, APPLICATION_PID_PROPERTY]
                .iter()
                .any(|key| output.properties.get(*key) == Some(&pid))
        })
        .collect()
}

/// The streams to move to `pinned`, and whether any already records there.
fn streams_to_move(own: &[SourceOutput], pinned: u32) -> (Vec<u32>, bool) {
    let to_move = own
        .iter()
        .filter(|output| output.source != pinned)
        .map(|output| output.index)
        .collect();
    (to_move, own.iter().any(|output| output.source == pinned))
}

fn stand_in_for(default: &str, sources: &[Source]) -> Option<StandIn> {
    let bluetooth = sources
        .iter()
        .find(|source| source.name == default)
        .filter(|source| source.is_bluetooth())?;
    let usable = || {
        sources.iter().filter(|source| {
            source.is_hardware_input() && !source.is_bluetooth() && !source.is_unplugged()
        })
    };
    let input = usable()
        .find(|source| source.property("device.bus") == Some("pci"))
        .or_else(|| usable().next())?;
    Some(StandIn {
        bluetooth: bluetooth.description.clone(),
        input: input.description.clone(),
        input_name: input.name.clone(),
        bluetooth_index: bluetooth.index,
    })
}

/// When the default source is Bluetooth, moves this process's capture
/// streams on it to the stand-in, in the background: a just-opened stream
/// takes a moment to appear, and capture never waits on the sound server.
pub(crate) fn move_streams_off_bluetooth() {
    let spawned = std::thread::Builder::new()
        .name("input-route".into())
        .spawn(move || {
            let Some(stand_in) = bluetooth_stand_in() else {
                return;
            };
            let started = Instant::now();
            while started.elapsed() < STREAM_DEADLINE {
                let moved = own_streams_on(stand_in.bluetooth_index)
                    .into_iter()
                    .filter(|index| {
                        pactl(&[
                            "move-source-output",
                            &index.to_string(),
                            &stand_in.input_name,
                        ])
                        .is_some()
                    })
                    .count();
                if moved > 0 {
                    tracing::info!(
                        bluetooth = %stand_in.bluetooth,
                        using = %stand_in.input,
                        "the system default input is Bluetooth; using another microphone"
                    );
                    return;
                }
                std::thread::sleep(STREAM_POLL);
            }
            tracing::debug!("no capture stream appeared on the Bluetooth default to move");
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start moving the microphone off Bluetooth");
    }
}

fn own_streams_on(source: u32) -> Vec<u32> {
    own_streams(std::process::id())
        .unwrap_or_default()
        .into_iter()
        .filter(|output| output.source == source)
        .map(|output| output.index)
        .collect()
}

/// Runs `pactl` with `args`, returning its stdout, or `None` when it is
/// missing or fails. Shared with the output route, which names and lists
/// the default sink the same way.
pub(crate) fn pactl(args: &[&str]) -> Option<String> {
    let output = crate::desktop::background_process::command("pactl")
        .args(args)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sources() -> Vec<Source> {
        serde_json::from_str(
            r#"[
              {"index": 1, "name": "alsa_output.pci-0000_00_1f.3.analog-stereo.monitor",
               "description": "Monitor of Built-in Audio",
               "properties": {"device.api": "alsa", "device.class": "monitor", "device.bus": "pci"}},
              {"index": 2, "name": "alsa_input.usb-Blue_Yeti-00.analog-stereo",
               "description": "Yeti Stereo Microphone",
               "properties": {"device.api": "alsa", "device.class": "sound", "device.bus": "usb"}},
              {"index": 3, "name": "alsa_input.pci-0000_00_1f.3.analog-stereo",
               "description": "Built-in Audio Analog Stereo",
               "properties": {"device.api": "alsa", "device.class": "sound", "device.bus": "pci"}},
              {"index": 4, "name": "bluez_input.AA_BB_CC_DD_EE_FF.0",
               "description": "Alex Pods",
               "properties": {"device.api": "bluez5"}}
            ]"#,
        )
        .unwrap()
    }

    #[test]
    fn settings_offers_the_sound_servers_microphones_by_their_names() {
        assert_eq!(
            pinnable_names(&sources()),
            [
                "Yeti Stereo Microphone",
                "Built-in Audio Analog Stereo",
                "Alex Pods"
            ]
        );
        let pinned = pinned_in("Yeti Stereo Microphone", &sources()).unwrap();
        assert_eq!(pinned.name, "alsa_input.usb-Blue_Yeti-00.analog-stereo");
        assert_eq!(pinned.index, 2);
        assert_eq!(pinned_in("Monitor of Built-in Audio", &sources()), None);
        assert_eq!(pinned_in("Blue Microphones, USB Audio", &sources()), None);
    }

    #[test]
    fn every_own_stream_off_the_saved_microphone_moves_to_it() {
        let own: Vec<SourceOutput> = serde_json::from_str(
            r#"[
              {"index": 10, "source": 3},
              {"index": 11, "source": 4},
              {"index": 12, "source": 2}
            ]"#,
        )
        .unwrap();
        assert_eq!(streams_to_move(&own, 2), (vec![10, 11], true));
        assert_eq!(streams_to_move(&own[..2], 2), (vec![10, 11], false));
        assert_eq!(streams_to_move(&own[2..], 2), (vec![], true));
        assert_eq!(streams_to_move(&[], 2), (vec![], false));
    }

    #[test]
    fn a_bypass_change_lists_the_inputs_again_without_reopening() {
        let listing = crate::audio::input_listing_generation;
        let route = crate::audio::input_route_generation();
        let before = listing();
        set_default_bypasses_sound_server(true);
        assert!(default_bypasses_sound_server());
        assert_eq!(listing(), before.wrapping_add(1));
        set_default_bypasses_sound_server(true);
        assert_eq!(
            listing(),
            before.wrapping_add(1),
            "only a change lists again"
        );
        set_default_bypasses_sound_server(false);
        assert_eq!(listing(), before.wrapping_add(2));
        assert_eq!(crate::audio::input_route_generation(), route);
    }

    #[test]
    fn a_default_that_will_not_open_suggests_pipewire_alsa_only_with_listed_microphones() {
        let error = || color_eyre::eyre::eyre!("The requested audio device is not available.");
        let plain = with_default_open_hint(error(), false);
        assert_eq!(
            plain.to_string(),
            "The requested audio device is not available."
        );
        assert!(!default_bypasses_sound_server());
        let hinted = with_default_open_hint(error(), true);
        assert!(hinted.to_string().contains("install pipewire-alsa"));
        assert!(
            hinted
                .to_string()
                .starts_with("The requested audio device is not available.")
        );
        assert!(default_bypasses_sound_server(), "Settings shows the note");
    }

    #[test]
    fn own_streams_are_found_by_either_process_id() {
        let outputs: Vec<SourceOutput> = serde_json::from_str(
            r#"[
              {"index": 10, "source": 3, "properties": {"hex.process.id": "42"}},
              {"index": 11, "source": 3, "properties": {"application.process.id": "42"}},
              {"index": 12, "source": 3, "properties": {"application.process.id": "7"}},
              {"index": 13, "source": 3}
            ]"#,
        )
        .unwrap();
        let own = own_in(outputs, 42);
        assert_eq!(
            own.iter().map(|output| output.index).collect::<Vec<_>>(),
            [10, 11]
        );
    }

    #[test]
    fn streams_carry_a_stable_name_without_spaces() {
        let properties = stream_properties(42);
        assert!(properties.contains("application.name = \"hex\""));
        assert!(properties.contains("node.name = \"hex\""));
        assert!(properties.contains("state.restore-target = false"));
        assert!(properties.contains("hex.process.id = 42"));
        assert!(!properties.contains("media.role"));
    }

    #[test]
    fn a_bluetooth_default_stands_in_with_the_built_in_microphone() {
        let stand_in = stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &sources()).unwrap();
        assert_eq!(stand_in.bluetooth, "Alex Pods");
        assert_eq!(stand_in.input, "Built-in Audio Analog Stereo");
        assert_eq!(stand_in.bluetooth_index, 4);
    }

    #[test]
    fn a_wired_default_or_no_other_input_keeps_the_default() {
        assert_eq!(
            stand_in_for("alsa_input.usb-Blue_Yeti-00.analog-stereo", &sources()),
            None
        );
        let only_bluetooth = sources()
            .into_iter()
            .filter(|source| source.is_bluetooth() || !source.is_hardware_input())
            .collect::<Vec<_>>();
        assert_eq!(
            stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &only_bluetooth),
            None
        );
    }

    #[test]
    fn without_a_built_in_microphone_the_first_wired_input_stands_in() {
        let no_built_in = sources()
            .into_iter()
            .filter(|source| source.index != 3)
            .collect::<Vec<_>>();
        let stand_in = stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &no_built_in).unwrap();
        assert_eq!(stand_in.input, "Yeti Stereo Microphone");
    }

    #[test]
    fn an_empty_headset_jack_never_stands_in() {
        let sources: Vec<Source> = serde_json::from_str(
            r#"[
              {"index": 1, "name": "alsa_input.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Mic1__source",
               "description": "Stereo Microphone",
               "properties": {"device.api": "alsa", "device.class": "sound", "device.bus": "pci"},
               "ports": [{"name": "[In] Mic1", "availability": "not available"}],
               "active_port": "[In] Mic1"},
              {"index": 2, "name": "alsa_input.pci-0000_00_1f.3-platform-skl_hda_dsp_generic.HiFi__Mic2__source",
               "description": "Digital Microphone",
               "properties": {"device.api": "alsa", "device.class": "sound", "device.bus": "pci"},
               "ports": [{"name": "[In] Mic2", "availability": "availability unknown"}],
               "active_port": "[In] Mic2"},
              {"index": 3, "name": "bluez_input.AA_BB_CC_DD_EE_FF.0",
               "description": "Alex Pods",
               "properties": {"device.api": "bluez5"}}
            ]"#,
        )
        .unwrap();
        let stand_in = stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &sources).unwrap();
        assert_eq!(stand_in.input, "Digital Microphone");
        let only_jack = sources
            .into_iter()
            .filter(|source| source.index != 2)
            .collect::<Vec<_>>();
        assert_eq!(
            stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &only_jack),
            None
        );
    }
}
