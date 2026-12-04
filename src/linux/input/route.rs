//! System default on Linux passes over a Bluetooth headset. Hex records
//! through ALSA's default device, which PipeWire (or PulseAudio) routes to
//! its default source and cannot name another one, so when that source is
//! Bluetooth Hex moves its own capture streams to a live `superultrainc/pods`
//! AirPods DoAP source if present, else the built-in microphone, else the
//! first other hardware input, passing over any whose active port the sound
//! server reports unplugged (an empty headset jack records only silence).
//! The streams are marked so WirePlumber never remembers the move for the
//! next launch.

use std::process::Command;
use std::time::{Duration, Instant};

use serde::Deserialize;

/// Properties every PipeWire ALSA stream Hex opens carries: no remembered
/// target, so a move lasts only for that stream, and Hex's PID to find it.
const STREAM_PROPERTIES: &str = "PIPEWIRE_ALSA";
const PID_PROPERTY: &str = "hex.process.id";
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
pub(crate) struct Source {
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

    fn label(&self) -> &str {
        let trimmed = self.description.trim();
        if trimmed.is_empty() {
            &self.name
        } else {
            trimmed
        }
    }

    /// A `superultrainc/pods` PipeWire source over AirPods' L2CAP DoAP/AAP
    /// channel, which captures at 64 kHz without switching stereo A2DP
    /// playback into hands-free call audio.
    pub(crate) fn is_pods(&self) -> bool {
        !self.name.ends_with(".monitor")
            && self.property("device.class") != Some("monitor")
            && (self.name.starts_with("pods_input.") || self.property("pods.device.id").is_some())
    }

    fn is_bluetooth(&self) -> bool {
        !self.is_pods()
            && (self.property("device.api") == Some("bluez5") || self.name.starts_with("bluez_"))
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

/// Sound-server source details Settings needs alongside ALSA's input list.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct LinuxSoundSources {
    /// Live `pods` (`pods_input.*`) inputs Settings can offer by name.
    pub(crate) pods_names: Vec<String>,
    /// What System default resolves to when the sound server names a `pods`
    /// default or stands in for a Bluetooth default.
    pub(crate) system_default: Option<String>,
    /// The Bluetooth default passed over when `avoid_bluetooth` is true.
    pub(crate) bluetooth_default_passed_over: Option<String>,
}

/// A live `pods` PipeWire source selected explicitly by name or node id.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct PodsTarget {
    pub(crate) index: u32,
    pub(crate) name: String,
    pub(crate) label: String,
}

fn query_sources() -> Option<(String, Vec<Source>)> {
    let default = pactl(&["get-default-source"])?;
    let sources: Vec<Source> = serde_json::from_str(&pactl(&["-f", "json", "list", "sources"])?)
        .inspect_err(|error| tracing::debug!(%error, "could not read the sound server's sources"))
        .ok()?;
    Some((default.trim().to_owned(), sources))
}

/// The stand-in when the default source is Bluetooth and another usable input
/// exists; `None` otherwise, or without a sound server to ask.
pub(crate) fn bluetooth_stand_in() -> Option<StandIn> {
    let (default, sources) = query_sources()?;
    stand_in_for(&default, &sources)
}

/// Lists live `pods` sources and resolves what System default shows in
/// Settings on Linux.
pub(crate) fn sound_sources(avoid_bluetooth: bool) -> LinuxSoundSources {
    let Some((default, sources)) = query_sources() else {
        return LinuxSoundSources::default();
    };
    sound_sources_for(&default, &sources, avoid_bluetooth)
}

fn sound_sources_for(
    default: &str,
    sources: &[Source],
    avoid_bluetooth: bool,
) -> LinuxSoundSources {
    let pods_names = sources
        .iter()
        .filter(|source| source.is_pods() && !source.is_unplugged())
        .map(|source| source.label().to_owned())
        .collect();
    if avoid_bluetooth && let Some(stand_in) = stand_in_for(default, sources) {
        let bluetooth_default_passed_over =
            (stand_in.bluetooth != stand_in.input).then_some(stand_in.bluetooth);
        return LinuxSoundSources {
            pods_names,
            system_default: Some(stand_in.input),
            bluetooth_default_passed_over,
        };
    }
    let system_default = sources
        .iter()
        .find(|source| source.name == default && source.is_pods() && !source.is_unplugged())
        .map(|source| source.label().to_owned());
    LinuxSoundSources {
        pods_names,
        system_default,
        bluetooth_default_passed_over: None,
    }
}

/// Finds a live `pods` source matching `query` by its label or PipeWire node
/// name, so picking it in Settings or `--device` routes ALSA's stream there.
pub(crate) fn pods_source_named(query: &str) -> Option<PodsTarget> {
    let (_, sources) = query_sources()?;
    pods_source_in(query, &sources)
}

fn pods_source_in(query: &str, sources: &[Source]) -> Option<PodsTarget> {
    sources
        .iter()
        .find(|source| {
            source.is_pods()
                && !source.is_unplugged()
                && (source.label() == query || source.name == query)
        })
        .map(|source| PodsTarget {
            index: source.index,
            name: source.name.clone(),
            label: source.label().to_owned(),
        })
}

fn stand_in_for(default: &str, sources: &[Source]) -> Option<StandIn> {
    let bluetooth = sources
        .iter()
        .find(|source| source.name == default)
        .filter(|source| source.is_bluetooth())?;
    let usable = || {
        sources.iter().filter(|source| {
            (source.is_pods() || source.is_hardware_input())
                && !source.is_bluetooth()
                && !source.is_unplugged()
        })
    };
    let input = usable()
        .find(|source| source.is_pods())
        .or_else(|| usable().find(|source| source.property("device.bus") == Some("pci")))
        .or_else(|| usable().next())?;
    Some(StandIn {
        bluetooth: bluetooth.label().to_owned(),
        input: input.label().to_owned(),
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
                let moved = own_streams_matching(|source| source == stand_in.bluetooth_index)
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

/// Moves this process's capture stream onto an explicitly selected `pods`
/// source in the background.
pub(crate) fn move_streams_to_pods(target: PodsTarget) {
    let spawned = std::thread::Builder::new()
        .name("input-route".into())
        .spawn(move || {
            let started = Instant::now();
            while started.elapsed() < STREAM_DEADLINE {
                let moved = own_streams_matching(|source| source != target.index)
                    .into_iter()
                    .filter(|index| {
                        pactl(&["move-source-output", &index.to_string(), &target.name]).is_some()
                    })
                    .count();
                if moved > 0 || !own_streams_matching(|source| source == target.index).is_empty() {
                    tracing::info!(
                        using = %target.label,
                        node = %target.name,
                        "routed capture stream to selected pods microphone"
                    );
                    return;
                }
                std::thread::sleep(STREAM_POLL);
            }
            tracing::debug!(node = %target.name, "no capture stream appeared to move to pods");
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not start moving the microphone to pods");
    }
}

fn own_streams_matching(predicate: impl Fn(u32) -> bool) -> Vec<u32> {
    let pid = std::process::id().to_string();
    pactl(&["-f", "json", "list", "source-outputs"])
        .and_then(|json| serde_json::from_str::<Vec<SourceOutput>>(&json).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|output| {
            predicate(output.source)
                && output.properties.get(PID_PROPERTY).map(String::as_str) == Some(pid.as_str())
        })
        .map(|output| output.index)
        .collect()
}

/// Runs `pactl` with `args`, returning its stdout, or `None` when it is
/// missing or fails. Shared with the output route, which names and lists
/// the default sink the same way.
pub(crate) fn pactl(args: &[&str]) -> Option<String> {
    let output = Command::new("pactl").args(args).output().ok()?;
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

    fn sources_with_pods() -> Vec<Source> {
        let mut all = sources();
        let pods: Source = serde_json::from_str(
            r#"{"index": 5, "name": "pods_input.AA_BB_CC_DD_EE_FF",
                "description": "AirPods Pro",
                "properties": {"pods.device.id": "AA:BB:CC:DD:EE:FF", "media.class": "Audio/Source"}}"#,
        )
        .unwrap();
        all.push(pods);
        all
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
    fn a_pods_source_is_not_bluetooth_and_wins_ahead_of_built_in_and_usb() {
        let all = sources_with_pods();
        let pods = all.last().unwrap();
        assert!(pods.is_pods());
        assert!(!pods.is_bluetooth());

        // Also recognized by `pods.device.id` alone, even under a custom node name,
        // and never confused with a monitor source.
        let by_property: Source = serde_json::from_str(
            r#"{"index": 6, "name": "custom_doap_source",
                "description": "AirPods Max",
                "properties": {"pods.device.id": "11:22:33:44:55:66", "device.api": "bluez5"}}"#,
        )
        .unwrap();
        assert!(by_property.is_pods());
        assert!(!by_property.is_bluetooth());

        let monitor: Source = serde_json::from_str(
            r#"{"index": 7, "name": "pods_input.AA_BB_CC_DD_EE_FF.monitor",
                "description": "Monitor of AirPods Pro",
                "properties": {"pods.device.id": "AA:BB:CC:DD:EE:FF", "device.class": "monitor"}}"#,
        )
        .unwrap();
        assert!(!monitor.is_pods());

        // Escaping a `bluez_input.*` HFP default prefers `pods_input.*` ahead of
        // both the PCI built-in mic and USB microphones.
        let stand_in = stand_in_for("bluez_input.AA_BB_CC_DD_EE_FF.0", &all).unwrap();
        assert_eq!(stand_in.bluetooth, "Alex Pods");
        assert_eq!(stand_in.input, "AirPods Pro");
        assert_eq!(stand_in.input_name, "pods_input.AA_BB_CC_DD_EE_FF");
        assert_eq!(stand_in.bluetooth_index, 4);

        // When `pods_input.*` IS the default PipeWire source, Hex keeps it directly
        // without moving off it, and Settings surfaces its label for System default
        // and in the Microphone picker.
        assert_eq!(stand_in_for("pods_input.AA_BB_CC_DD_EE_FF", &all), None);
        let resolved = sound_sources_for("pods_input.AA_BB_CC_DD_EE_FF", &all, true);
        assert_eq!(resolved.pods_names, vec!["AirPods Pro"]);
        assert_eq!(resolved.system_default.as_deref(), Some("AirPods Pro"));
        assert_eq!(resolved.bluetooth_default_passed_over, None);

        // Direct selection matches either the human label or the PipeWire node name.
        assert_eq!(
            pods_source_in("AirPods Pro", &all),
            Some(PodsTarget {
                index: 5,
                name: "pods_input.AA_BB_CC_DD_EE_FF".into(),
                label: "AirPods Pro".into(),
            })
        );
        assert!(pods_source_in("pods_input.AA_BB_CC_DD_EE_FF", &all).is_some());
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
