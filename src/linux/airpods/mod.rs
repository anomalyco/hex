//! First-party zero-PipeWire native Linux AirPods DoAP microphone capture
//! (`Labs › AirPods direct microphone`, `labs.airpods_direct_capture`).

#![deny(unsafe_code)]

mod aap;
mod att;
mod bluez;
mod decode;
mod doap;
mod l2cap;
mod service;
mod session;
mod worker;

use std::fmt;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use color_eyre::eyre::{Result, eyre};

use crate::app_settings::AppSettings;
use crate::audio::{AudioInput, InputDevices, Opened, Selection};

pub(crate) use decode::SAMPLE_RATE;
pub(crate) use service::AirPodsDoapStream;

const ROUTE_CACHE_TTL: Duration = Duration::from_secs(5);

/// Bluetooth MAC address stored in canonical display order (`AA:BB:CC:DD:EE:FF`).
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub(crate) struct BdAddr(pub [u8; 6]);

impl BdAddr {
    pub fn parse(text: &str) -> Option<Self> {
        let mut out = [0_u8; 6];
        let mut parts = text.trim().split([':', '_']);
        for slot in &mut out {
            let part = parts.next().filter(|p| p.len() == 2)?;
            *slot = u8::from_str_radix(part, 16).ok()?;
        }
        parts.next().is_none().then_some(Self(out))
    }

    /// Kernel `sockaddr_l2.l2_bdaddr` uses reversed little-endian HCI byte order.
    pub fn to_hci_le(self) -> [u8; 6] {
        let [a, b, c, d, e, f] = self.0;
        [f, e, d, c, b, a]
    }

    pub fn underscore_id(self) -> String {
        let [a, b, c, d, e, f] = self.0;
        format!("{a:02X}_{b:02X}_{c:02X}_{d:02X}_{e:02X}_{f:02X}")
    }
}

impl fmt::Display for BdAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [a, b, c, d, e, d5] = self.0;
        write!(f, "{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{d5:02X}")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TargetDevice {
    pub address: BdAddr,
    pub alias: String,
    pub label: String,
}

impl TargetDevice {
    pub fn new(address: BdAddr, raw_alias: &str) -> Self {
        let trimmed = raw_alias.trim();
        let alias = if trimmed.is_empty() {
            "AirPods".to_owned()
        } else {
            trimmed.to_owned()
        };
        let label = if alias.contains("(AirPods Direct)") {
            alias.clone()
        } else {
            format!("{alias} (AirPods Direct)")
        };
        Self {
            address,
            alias,
            label,
        }
    }

    pub fn matches_query(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return false;
        }
        let q_low = q.to_ascii_lowercase();
        let mac_colon = self.address.to_string().to_ascii_lowercase();
        let mac_under = self.address.underscore_id().to_ascii_lowercase();
        q.eq_ignore_ascii_case(&self.label)
            || q.eq_ignore_ascii_case(&self.alias)
            || q_low.contains(&self.label.to_ascii_lowercase())
            || (q_low.starts_with("bluez_input.")
                && (q_low.contains(&mac_under) || q_low.contains(&mac_colon)))
    }
}

static SERVICE: OnceLock<Mutex<Option<service::AirPodsService>>> = OnceLock::new();
static LIVE_SNAPSHOT: OnceLock<Arc<RwLock<service::ServiceSnapshot>>> = OnceLock::new();

#[derive(Default)]
struct RouteHintCache {
    default_source: Option<(u64, Instant, Option<String>)>,
    listed_names: Option<(u64, Instant, Vec<String>)>,
}

static ROUTE_HINTS: OnceLock<Mutex<RouteHintCache>> = OnceLock::new();

fn service_slot() -> &'static Mutex<Option<service::AirPodsService>> {
    SERVICE.get_or_init(|| Mutex::new(None))
}

fn snapshot_slot() -> &'static Arc<RwLock<service::ServiceSnapshot>> {
    LIVE_SNAPSHOT.get_or_init(|| Arc::new(RwLock::new(service::ServiceSnapshot::EMPTY)))
}

fn route_hints_slot() -> &'static Mutex<RouteHintCache> {
    ROUTE_HINTS.get_or_init(|| Mutex::new(RouteHintCache::default()))
}

fn clear_live_snapshot() {
    *snapshot_slot().write().unwrap_or_else(|e| e.into_inner()) = service::ServiceSnapshot::EMPTY;
}

/// Starts or tears down `AirPodsService` according to `enabled`. While `false`,
/// zero threads, zero D-Bus connections, and zero L2CAP sockets exist.
pub(crate) fn reconcile_lab(enabled: bool) {
    if cfg!(test) || crate::audio::uses_fixture() {
        return;
    }
    let mut guard = service_slot().lock().unwrap_or_else(|err| err.into_inner());
    if enabled {
        if guard.is_none() {
            let snap = snapshot_slot().clone();
            match service::AirPodsService::start_live(snap) {
                Ok(svc) => {
                    *guard = Some(svc);
                }
                Err(error) => {
                    tracing::warn!(%error, "could not start AirPods direct capture service");
                }
            }
        }
    } else if let Some(svc) = guard.take() {
        drop(guard);
        svc.shutdown();
        clear_live_snapshot();
        crate::audio::notify_input_route_changed();
    }
}

pub(crate) fn shutdown() {
    let svc = service_slot()
        .lock()
        .unwrap_or_else(|err| err.into_inner())
        .take();
    if let Some(svc) = svc {
        svc.shutdown();
    }
    clear_live_snapshot();
}

/// Reads the live service snapshot without touching the `SERVICE` lifecycle mutex.
fn current_snapshot() -> service::ServiceSnapshot {
    LIVE_SNAPSHOT
        .get()
        .map(|slot| slot.read().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or(service::ServiceSnapshot::EMPTY)
}

/// Pure routing decision for whether dictation should capture via AirPods DoAP.
/// Automatic hijack is strictly gated on `armed` so `Parked`, `Unsupported`,
/// `Dialing`, and `Arming` never stall or hijack cpal/ALSA dictation.
#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_airpods_choice(
    lab_on: bool,
    allow_direct: bool,
    armed: bool,
    target: Option<&TargetDevice>,
    device_override: Option<&str>,
    selected_device: Option<&str>,
    listed_names: &[String],
    default_source_hint: impl FnOnce() -> Option<String>,
) -> Option<Selection> {
    if !lab_on || !allow_direct || !armed {
        return None;
    }
    let airpods = target?;
    if let Some(ov) = device_override {
        if crate::audio::hex_microphone::is_hex_virtual_device_name(ov) {
            return None;
        }
        return airpods.matches_query(ov).then_some(Selection::InUse);
    }
    let selection = match selected_device
        .filter(|s| !crate::audio::hex_microphone::is_hex_virtual_device_name(s))
    {
        Some(sel) if airpods.matches_query(sel) => return Some(Selection::InUse),
        Some(sel) if listed_names.iter().any(|n| n == sel) => return None,
        Some(_) => Selection::Unlisted,
        None => Selection::InUse,
    };
    let hint = default_source_hint();
    (!is_external_wired_default(hint.as_deref())).then_some(selection)
}

fn is_external_wired_default(default_hint: Option<&str>) -> bool {
    let Some(name) = default_hint else {
        return false;
    };
    let lower = name.trim().to_ascii_lowercase();
    if lower.starts_with("bluez_") {
        return false;
    }
    lower.contains("usb-") || lower.contains("firewire-")
}

fn cached_default_source_hint(cpal_default: Option<&str>) -> Option<String> {
    if let Some(name) = cpal_default
        && !matches!(name, "default" | "sysdefault" | "pipewire" | "pulse")
    {
        return Some(name.to_owned());
    }
    let now = Instant::now();
    let route_gen = crate::audio::input_route_generation();
    {
        let cache = route_hints_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_gen, at, ref val)) = cache.default_source
            && cached_gen == route_gen
            && now.saturating_duration_since(at) < ROUTE_CACHE_TTL
        {
            return val.clone();
        }
    }
    let fetched =
        crate::linux::input::route::pactl(&["get-default-source"]).map(|s| s.trim().to_owned());
    let mut cache = route_hints_slot().lock().unwrap_or_else(|e| e.into_inner());
    cache.default_source = Some((route_gen, Instant::now(), fetched.clone()));
    fetched
}

fn cached_listed_input_names() -> Vec<String> {
    let now = Instant::now();
    let route_gen = crate::audio::input_route_generation();
    {
        let cache = route_hints_slot().lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cached_gen, at, ref names)) = cache.listed_names
            && cached_gen == route_gen
            && now.saturating_duration_since(at) < ROUTE_CACHE_TTL
        {
            return names.clone();
        }
    }
    use cpal::traits::{DeviceTrait, HostTrait};
    let host = cpal::default_host();
    let names: Vec<String> = host
        .input_devices()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|d| d.description().ok().map(|desc| desc.name().to_owned()))
        .collect();
    let mut cache = route_hints_slot().lock().unwrap_or_else(|e| e.into_inner());
    cache.listed_names = Some((route_gen, Instant::now(), names.clone()));
    names
}

/// Whether the Linux dictation listener should keep `RecoveringAudioInput`
/// closed while idle (while `AirPodsService` keeps L2CAP sockets warm-armed).
/// Unified with `resolve_airpods_choice` so idle parking and `open_if_wanted`
/// never disagree.
pub(crate) fn idle_target(settings: &AppSettings, device_override: Option<&str>) -> Option<String> {
    let lab_on = crate::labs::Feature::AirPodsDirectCapture.on(settings);
    if !lab_on {
        return None;
    }
    let snap = current_snapshot();
    if !snap.armed {
        return None;
    }
    let target = snap.connected.as_ref()?;
    let selected = settings.microphone.as_deref();
    let listed = if device_override.is_none()
        && let Some(sel) = selected
        && !crate::audio::hex_microphone::is_hex_virtual_device_name(sel)
        && !target.matches_query(sel)
    {
        cached_listed_input_names()
    } else {
        Vec::new()
    };
    resolve_airpods_choice(
        lab_on,
        true,
        snap.armed,
        Some(target),
        device_override,
        selected,
        &listed,
        || cached_default_source_hint(None),
    )
    .map(|_| target.label.clone())
}

pub(crate) fn open_if_wanted(
    allow_direct: bool,
    device_override: Option<&str>,
    selected_device: Option<&str>,
    keep: Option<&str>,
    listed_names: &[String],
    cpal_default: Option<&str>,
) -> Option<Result<Opened>> {
    let lab_on = crate::labs::airpods_direct_capture();
    reconcile_lab(lab_on);
    if !lab_on || !allow_direct {
        return None;
    }
    let snap = current_snapshot();
    let target = snap.connected.as_ref()?;
    if !snap.armed {
        if snap.parked {
            let explicit_override = device_override
                .filter(|s| !crate::audio::hex_microphone::is_hex_virtual_device_name(s))
                .is_some_and(|ov| target.matches_query(ov));
            let explicit_selected = selected_device
                .filter(|s| !crate::audio::hex_microphone::is_hex_virtual_device_name(s))
                .is_some_and(|sel| target.matches_query(sel));
            if explicit_override {
                return Some(open_doap_stream(target, Selection::InUse));
            }
            if explicit_selected
                && let Some(svc) = service_slot()
                    .lock()
                    .unwrap_or_else(|err| err.into_inner())
                    .as_ref()
            {
                svc.kick_dial();
            }
        }
        return None;
    }
    let selection = resolve_airpods_choice(
        lab_on,
        allow_direct,
        snap.armed,
        Some(target),
        device_override,
        selected_device,
        listed_names,
        || cached_default_source_hint(cpal_default),
    )?;
    if keep == Some(target.label.as_str()) {
        return Some(Ok(Opened::Unchanged { selection }));
    }
    Some(open_doap_stream(target, selection))
}

fn open_doap_stream(target: &TargetDevice, selection: Selection) -> Result<Opened> {
    let started = {
        let guard = service_slot().lock().unwrap_or_else(|err| err.into_inner());
        let Some(svc) = guard.as_ref() else {
            return Err(eyre!("AirPods direct capture service is unavailable"));
        };
        svc.open_stream()?
    };
    let mut input = AudioInput::open_doap(
        started.stream,
        started.chunks,
        started.stream_errors,
        started.hex_microphone,
        target.label.clone(),
        target.address.to_string(),
    );
    input.selection = selection;
    Ok(Opened::Input(Box::new(input)))
}

pub(crate) fn augment_devices(devices: &mut InputDevices, cpal_default: Option<&str>) {
    let lab_on = crate::labs::airpods_direct_capture();
    reconcile_lab(lab_on);
    if !lab_on {
        return;
    }
    let snap = current_snapshot();
    let Some(target) = snap.connected.as_ref() else {
        return;
    };
    if !devices.names.iter().any(|n| n == &target.label) {
        devices.names.push(target.label.clone());
        devices.names.sort_by_key(|n| n.to_lowercase());
        devices.names.dedup();
    }
    if snap.armed && !is_external_wired_default(cached_default_source_hint(cpal_default).as_deref())
    {
        devices.system_default = Some(target.label.clone());
        if devices
            .bluetooth_default_passed_over
            .as_deref()
            .is_some_and(|bt| target.matches_query(bt))
        {
            devices.bluetooth_default_passed_over = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn sample_airpods() -> TargetDevice {
        TargetDevice::new(
            BdAddr::parse("AA:BB:CC:DD:EE:FF").unwrap(),
            "Alex AirPods Pro",
        )
    }

    #[test]
    fn routing_matrix_gates_on_armed_respects_usb_defaults_and_skips_hint_when_unneeded() {
        let pods = sample_airpods();
        let listed = vec![
            "Built-in Audio Analog Stereo".to_owned(),
            "Yeti Stereo Microphone".to_owned(),
        ];
        let hint_calls = AtomicUsize::new(0);
        let counted_hint = || {
            hint_calls.fetch_add(1, Ordering::SeqCst);
            None
        };

        // Lab off, meeting (`allow_direct = false`), or unarmed (`Dialing`/`Parked`) never hijacks!
        assert_eq!(
            resolve_airpods_choice(
                false,
                true,
                true,
                Some(&pods),
                None,
                None,
                &listed,
                counted_hint
            ),
            None
        );
        assert_eq!(
            resolve_airpods_choice(
                true,
                false,
                true,
                Some(&pods),
                None,
                None,
                &listed,
                counted_hint
            ),
            None
        );
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                false,
                Some(&pods),
                None,
                None,
                &listed,
                counted_hint
            ),
            None
        );
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                false,
                Some(&pods),
                None,
                Some("Alex AirPods Pro (AirPods Direct)"),
                &listed,
                counted_hint,
            ),
            None
        );
        assert_eq!(
            hint_calls.load(Ordering::SeqCst),
            0,
            "default_source_hint must not be invoked when gated off or explicitly matched"
        );

        // Hex virtual microphone is never hijacked via `device_override`, and skips `selected_device`.
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                true,
                Some(&pods),
                Some("Hex Microphone"),
                None,
                &listed,
                || None,
            ),
            None
        );
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                true,
                Some(&pods),
                None,
                Some("Hex Microphone"),
                &listed,
                || None,
            ),
            Some(Selection::InUse)
        );

        // Unlisted `selected_device` falls back to armed AirPods Direct with `Selection::Unlisted`.
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                true,
                Some(&pods),
                None,
                Some("Disconnected Mic"),
                &listed,
                || None,
            ),
            Some(Selection::Unlisted)
        );

        // System Default with None, `bluez_input.*`, or internal `pci-` picks AirPods Direct!
        for default_hint in [
            None,
            Some("bluez_input.AA_BB_CC_DD_EE_FF.0"),
            Some("alsa_input.pci-0000_00_1f.3.analog-stereo"),
            Some("default"),
        ] {
            assert_eq!(
                resolve_airpods_choice(true, true, true, Some(&pods), None, None, &listed, || {
                    default_hint.map(str::to_owned)
                }),
                Some(Selection::InUse),
                "hint={default_hint:?}"
            );
        }

        // System Default with an external USB studio mic does NOT hijack the USB mic.
        assert_eq!(
            resolve_airpods_choice(true, true, true, Some(&pods), None, None, &listed, || {
                Some("alsa_input.usb-Blue_Yeti-00.analog-stereo".to_owned())
            }),
            None
        );

        // Explicit `selected_device` naming Yeti or Built-in is respected (`None` -> cpal opens it)
        // without even calling `default_source_hint`.
        assert_eq!(
            resolve_airpods_choice(
                true,
                true,
                true,
                Some(&pods),
                None,
                Some("Yeti Stereo Microphone"),
                &listed,
                counted_hint,
            ),
            None
        );
        assert_eq!(hint_calls.load(Ordering::SeqCst), 0);

        // Explicit `selected_device` or `--device` naming AirPods Direct or its `bluez_input.*` twin
        // routes to DoAP even over a USB default without calling `default_source_hint`!
        for explicit in [
            "Alex AirPods Pro (AirPods Direct)",
            "Alex AirPods Pro",
            "bluez_input.AA_BB_CC_DD_EE_FF.0",
        ] {
            assert_eq!(
                resolve_airpods_choice(
                    true,
                    true,
                    true,
                    Some(&pods),
                    None,
                    Some(explicit),
                    &listed,
                    counted_hint,
                ),
                Some(Selection::InUse)
            );
        }
        assert_eq!(hint_calls.load(Ordering::SeqCst), 0);
    }
}
