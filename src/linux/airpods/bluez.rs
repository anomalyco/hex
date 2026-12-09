//! BlueZ (`org.bluez`) and `login1` (`PrepareForSleep`) system-bus watcher via
//! `zbus 6.1`: pure `BluezTracker` (AAP UUID `74ec2172-…` + Beats modalias
//! exclusion + `ServicesResolved` gating, multi-adapter tracking) and an
//! event-driven `new_current_thread()` signal pump with zero idle wakeups.
//! Never calls `Device1.Connect`.

#![deny(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::num::NonZeroUsize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use tokio::sync::Notify;
use zbus::{
    Array, Connection, MatchRule, MessageStream, ObjectPath, OwnedObjectPath, OwnedVariant, message,
};

use super::{BdAddr, TargetDevice};

pub(super) const AAP_UUID: &str = "74ec2172-0bad-4d01-8f77-997b2be0722a";

const BEATS_PRODUCTS: &[u16] = &[
    0x2003, 0x2005, 0x2006, 0x2009, 0x200B, 0x200C, 0x200D, 0x2010, 0x2011, 0x2012, 0x2016, 0x2017,
    0x201D, 0x2025, 0x2026, 0x202F, 0x2038,
];

pub(super) type PropMap = HashMap<String, OwnedVariant>;
pub(super) type IfaceMap = HashMap<String, PropMap>;
pub(super) type ManagedObjects = HashMap<OwnedObjectPath, IfaceMap>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum BluezEvent {
    TargetChanged(Option<TargetDevice>),
    Sleep(bool),
}

#[derive(Default)]
pub(super) struct WatcherStop {
    stopped: AtomicBool,
    notify: Notify,
}

impl WatcherStop {
    pub fn signal(&self) {
        self.stopped.store(true, Ordering::Release);
        self.notify.notify_waiters();
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    async fn wait(&self) {
        loop {
            let notified = self.notify.notified();
            if self.is_stopped() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Clone, Debug, Default)]
struct DeviceEntry {
    address: Option<BdAddr>,
    alias: Option<String>,
    name: Option<String>,
    adapter: Option<String>,
    uuids: Vec<String>,
    modalias: Option<String>,
    connected: bool,
    services_resolved: Option<bool>,
}

impl DeviceEntry {
    fn apply(&mut self, props: &PropMap) {
        if let Some(addr) = prop_str(props, "Address").and_then(BdAddr::parse) {
            self.address = Some(addr);
        }
        if let Some(alias) = prop_str(props, "Alias") {
            self.alias = Some(alias.to_owned());
        }
        if let Some(name) = prop_str(props, "Name") {
            self.name = Some(name.to_owned());
        }
        if let Some(adapter) = prop_object_path(props, "Adapter") {
            self.adapter = Some(adapter);
        }
        if let Some(uuids) = prop_string_array(props, "UUIDs") {
            self.uuids = uuids;
        }
        if let Some(modalias) = prop_str(props, "Modalias") {
            self.modalias = Some(modalias.to_owned());
        }
        if let Some(conn) = prop_bool(props, "Connected") {
            self.connected = conn;
            if !conn && self.services_resolved.is_some() {
                self.services_resolved = Some(false);
            }
        }
        if let Some(resolved) = prop_bool(props, "ServicesResolved") {
            self.services_resolved = Some(resolved);
        }
    }

    fn is_airpods(&self) -> bool {
        if !self.uuids.iter().any(|u| u.eq_ignore_ascii_case(AAP_UUID)) {
            return false;
        }
        !self
            .modalias
            .as_deref()
            .and_then(parse_apple_product)
            .is_some_and(|p| BEATS_PRODUCTS.contains(&p))
    }

    fn is_ready(&self) -> bool {
        self.connected && self.services_resolved.unwrap_or(true) && self.is_airpods()
    }
}

#[derive(Default)]
pub(super) struct BluezTracker {
    adapters: BTreeMap<String, bool>,
    devices: BTreeMap<String, DeviceEntry>,
}

impl BluezTracker {
    pub fn reset_from_managed(&mut self, objects: &ManagedObjects) -> Option<TargetDevice> {
        self.clear();
        for (path, ifaces) in objects {
            self.apply_ifaces(path.as_str(), ifaces);
        }
        self.active_airpods()
    }

    pub fn apply_ifaces(&mut self, path: &str, ifaces: &IfaceMap) -> Option<TargetDevice> {
        if let Some(powered) = ifaces
            .get("org.bluez.Adapter1")
            .and_then(|p| prop_bool(p, "Powered"))
        {
            self.adapters.insert(path.to_owned(), powered);
        }
        if let Some(props) = ifaces.get("org.bluez.Device1") {
            self.devices
                .entry(path.to_owned())
                .or_default()
                .apply(props);
        }
        self.active_airpods()
    }

    pub fn remove_ifaces(&mut self, path: &str, removed: &[String]) -> Option<TargetDevice> {
        for iface in removed {
            if iface == "org.bluez.Device1" {
                self.devices.remove(path);
            } else if iface == "org.bluez.Adapter1" {
                self.adapters.remove(path);
            }
        }
        self.active_airpods()
    }

    pub fn apply_props_changed(
        &mut self,
        path: &str,
        iface: &str,
        changed: &PropMap,
    ) -> Option<TargetDevice> {
        if iface == "org.bluez.Adapter1" {
            if let Some(powered) = prop_bool(changed, "Powered") {
                self.adapters.insert(path.to_owned(), powered);
            }
        } else if iface == "org.bluez.Device1" {
            self.devices
                .entry(path.to_owned())
                .or_default()
                .apply(changed);
        }
        self.active_airpods()
    }

    pub fn clear(&mut self) {
        self.adapters.clear();
        self.devices.clear();
    }

    pub fn active_airpods(&self) -> Option<TargetDevice> {
        for dev in self.devices.values() {
            let Some(addr) = dev.address.filter(|_| dev.is_ready()) else {
                continue;
            };
            if !dev
                .adapter
                .as_deref()
                .and_then(|a| self.adapters.get(a).copied())
                .unwrap_or(true)
            {
                continue;
            }
            let alias = dev
                .alias
                .as_deref()
                .or(dev.name.as_deref())
                .unwrap_or("AirPods");
            return Some(TargetDevice::new(addr, alias));
        }
        None
    }
}

pub(super) fn parse_apple_product(modalias: &str) -> Option<u16> {
    let rest = modalias.trim().strip_prefix("bluetooth:v")?;
    let vendor = u16::from_str_radix(rest.get(0..4)?, 16).ok()?;
    (vendor == 0x004C && rest.get(4..5) == Some("p"))
        .then(|| rest.get(5..9))
        .flatten()
        .and_then(|hex| u16::from_str_radix(hex, 16).ok())
}

fn prop_str<'a>(props: &'a PropMap, key: &str) -> Option<&'a str> {
    props.get(key).and_then(|v| <&str>::try_from(v).ok())
}

fn prop_bool(props: &PropMap, key: &str) -> Option<bool> {
    props.get(key).and_then(|v| bool::try_from(v).ok())
}

fn prop_object_path(props: &PropMap, key: &str) -> Option<String> {
    props.get(key).and_then(|v| {
        <&ObjectPath<'_>>::try_from(v)
            .ok()
            .map(|p| p.to_string())
            .or_else(|| <&str>::try_from(v).ok().map(str::to_owned))
    })
}

fn prop_string_array(props: &PropMap, key: &str) -> Option<Vec<String>> {
    let arr = <&Array<'_>>::try_from(props.get(key)?).ok()?;
    Some(
        arr.inner()
            .iter()
            .filter_map(|i| <&str>::try_from(i).ok().map(str::to_owned))
            .collect(),
    )
}

pub(super) fn spawn_watcher(
    stop: Arc<WatcherStop>,
    address: Option<String>,
    mut emit: impl FnMut(BluezEvent) + Send + 'static,
) -> std::io::Result<std::thread::JoinHandle<()>> {
    std::thread::Builder::new()
        .name("airpods-bluez".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                let mut backoff_idx = 0_usize;
                let backoffs = [1_u64, 2, 5];
                while !stop.is_stopped() {
                    if let Ok(conn) = connect_bus(address.as_deref()).await {
                        let _ = run_bus_session(&conn, &stop, &mut backoff_idx, &mut emit).await;
                        if !stop.is_stopped() {
                            emit(BluezEvent::TargetChanged(None));
                        }
                    }
                    if stop.is_stopped() || address.is_some() {
                        break;
                    }
                    let secs = backoffs[backoff_idx.min(backoffs.len() - 1)];
                    backoff_idx = (backoff_idx + 1).min(backoffs.len() - 1);
                    tokio::select! {
                        biased;
                        () = stop.wait() => return,
                        () = tokio::time::sleep(Duration::from_secs(secs)) => {}
                    }
                }
            });
        })
}

async fn connect_bus(custom_addr: Option<&str>) -> zbus::Result<Connection> {
    match custom_addr {
        Some(addr) => zbus::connection::Builder::address(addr).build().await,
        None => Connection::system().await,
    }
}

fn sig_rule<'a>(iface: &'a str, member: &'a str) -> zbus::match_rule::Builder<'a> {
    MatchRule::builder()
        .msg_type(message::Type::Signal)
        .interface(iface)
        .member(member)
}

enum InitialFetch {
    Objects(ManagedObjects),
    ServiceAbsent,
}

async fn fetch_managed_initial(conn: &Connection) -> zbus::Result<InitialFetch> {
    match conn
        .call_method(
            Some("org.bluez"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await
    {
        Ok(reply) => reply
            .body()
            .deserialize::<ManagedObjects>()
            .map(InitialFetch::Objects),
        Err(zbus::Error::MethodError(name, _, _))
            if matches!(
                name.as_str(),
                "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
            ) =>
        {
            Ok(InitialFetch::ServiceAbsent)
        }
        Err(err) => Err(err),
    }
}

async fn fetch_managed_strict(conn: &Connection) -> zbus::Result<ManagedObjects> {
    let reply = conn
        .call_method(
            Some("org.bluez"),
            "/",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )
        .await?;
    reply.body().deserialize::<ManagedObjects>()
}

async fn run_bus_session(
    conn: &Connection,
    stop: &WatcherStop,
    backoff_idx: &mut usize,
    emit: &mut (impl FnMut(BluezEvent) + Send),
) -> zbus::Result<()> {
    let rules = [
        sig_rule("org.freedesktop.DBus.Properties", "PropertiesChanged")
            .sender("org.bluez")
            .path_namespace("/org/bluez")
            .build()?,
        sig_rule("org.freedesktop.DBus.ObjectManager", "InterfacesAdded")
            .sender("org.bluez")
            .path("/")
            .build()?,
        sig_rule("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved")
            .sender("org.bluez")
            .path("/")
            .build()?,
        sig_rule("org.freedesktop.DBus", "NameOwnerChanged")
            .sender("org.freedesktop.DBus")
            .path("/org/freedesktop/DBus")
            .arg(0, "org.bluez")
            .build()?,
        sig_rule("org.freedesktop.login1.Manager", "PrepareForSleep")
            .sender("org.freedesktop.login1")
            .path("/org/freedesktop/login1")
            .build()?,
    ];
    let cap = NonZeroUsize::new(256);
    let mut streams = Vec::with_capacity(rules.len());
    for rule in rules {
        streams.push(MessageStream::for_match_rule(rule, conn, cap).await?);
    }
    let mut merged = futures_util::stream::select_all(streams);

    let mut tracker = BluezTracker::default();
    let mut current: Option<TargetDevice> = None;
    let initial = fetch_managed_initial(conn).await?;
    // Discard any signals emitted before `GetManagedObjects` serialized its snapshot.
    while let Some(Some(Ok(_))) = merged.next().now_or_never() {}
    if let InitialFetch::Objects(objects) = initial {
        let next = tracker.reset_from_managed(&objects);
        if next != current {
            current.clone_from(&next);
            emit(BluezEvent::TargetChanged(next));
        }
    }
    *backoff_idx = 0;

    loop {
        let item = tokio::select! {
            biased;
            () = stop.wait() => break,
            item = merged.next() => item,
        };
        let Some(Ok(msg)) = item else {
            return Err(zbus::Error::InputOutput(Arc::new(std::io::Error::from(
                std::io::ErrorKind::UnexpectedEof,
            ))));
        };
        handle_signal(&msg, conn, &mut tracker, &mut current, emit).await?;
    }
    Ok(())
}

async fn handle_signal(
    msg: &zbus::Message,
    conn: &Connection,
    tracker: &mut BluezTracker,
    current: &mut Option<TargetDevice>,
    emit: &mut (impl FnMut(BluezEvent) + Send),
) -> zbus::Result<()> {
    let hdr = msg.header();
    let (Some(iface), Some(member)) = (
        hdr.interface().map(|i| i.as_str()),
        hdr.member().map(|m| m.as_str()),
    ) else {
        return Ok(());
    };
    let path = hdr.path().map_or("", |p| p.as_str());
    let body = msg.body();

    let next = match (iface, member) {
        ("org.freedesktop.login1.Manager", "PrepareForSleep") => {
            if let Ok(sleeping) = body.deserialize::<bool>() {
                emit(BluezEvent::Sleep(sleeping));
            }
            return Ok(());
        }
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => body
            .deserialize::<(String, PropMap, Vec<String>)>()
            .ok()
            .map(|(ci, ch, _)| tracker.apply_props_changed(path, &ci, &ch)),
        ("org.freedesktop.DBus.ObjectManager", "InterfacesAdded") => body
            .deserialize::<(OwnedObjectPath, IfaceMap)>()
            .ok()
            .map(|(o, ifaces)| tracker.apply_ifaces(o.as_str(), &ifaces)),
        ("org.freedesktop.DBus.ObjectManager", "InterfacesRemoved") => body
            .deserialize::<(OwnedObjectPath, Vec<String>)>()
            .ok()
            .map(|(o, rem)| tracker.remove_ifaces(o.as_str(), &rem)),
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let Ok((name, _, new_owner)) = body.deserialize::<(String, String, String)>() else {
                return Ok(());
            };
            if name != "org.bluez" {
                return Ok(());
            }
            if new_owner.is_empty() {
                tracker.clear();
                Some(None)
            } else {
                let objects = fetch_managed_strict(conn).await?;
                Some(tracker.reset_from_managed(&objects))
            }
        }
        _ => None,
    };

    if let Some(next) = next
        && &next != current
    {
        *current = next.clone();
        emit(BluezEvent::TargetChanged(next));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::Variant;

    fn variant_str(s: &str) -> OwnedVariant {
        Variant::from(s).try_into().unwrap()
    }

    fn variant_bool(b: bool) -> OwnedVariant {
        Variant::from(b).try_into().unwrap()
    }

    fn variant_uuids(uuids: &[&str]) -> OwnedVariant {
        Variant::from(uuids.to_vec()).try_into().unwrap()
    }

    #[test]
    fn tracker_gates_on_services_resolved_excludes_beats_and_checks_adapter_power() {
        let mut tracker = BluezTracker::default();
        let mut hci0 = PropMap::new();
        hci0.insert("Powered".into(), variant_bool(true));
        tracker.apply_ifaces(
            "/org/bluez/hci0",
            &HashMap::from([("org.bluez.Adapter1".into(), hci0)]),
        );

        let mut beats = PropMap::new();
        beats.insert("Address".into(), variant_str("11:22:33:44:55:01"));
        beats.insert("Alias".into(), variant_str("Beats Studio Pro"));
        beats.insert("Adapter".into(), variant_str("/org/bluez/hci0"));
        beats.insert("UUIDs".into(), variant_uuids(&[AAP_UUID]));
        beats.insert("Modalias".into(), variant_str("bluetooth:v004Cp2017d0100"));
        beats.insert("Connected".into(), variant_bool(true));
        beats.insert("ServicesResolved".into(), variant_bool(true));
        assert_eq!(
            tracker.apply_ifaces(
                "/org/bluez/hci0/dev_11_22_33_44_55_01",
                &HashMap::from([("org.bluez.Device1".into(), beats)])
            ),
            None
        );

        // Connected=true while ServicesResolved=false stays hidden until ServicesResolved=true.
        let mut pods = PropMap::new();
        pods.insert("Address".into(), variant_str("AA:BB:CC:DD:EE:FF"));
        pods.insert("Alias".into(), variant_str("Alex AirPods"));
        pods.insert("Adapter".into(), variant_str("/org/bluez/hci0"));
        pods.insert("UUIDs".into(), variant_uuids(&[AAP_UUID]));
        pods.insert("Modalias".into(), variant_str("bluetooth:v004Cp2027d0429"));
        pods.insert("Connected".into(), variant_bool(true));
        pods.insert("ServicesResolved".into(), variant_bool(false));
        assert_eq!(
            tracker.apply_ifaces(
                "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                &HashMap::from([("org.bluez.Device1".into(), pods)]),
            ),
            None
        );

        let mut resolved = PropMap::new();
        resolved.insert("ServicesResolved".into(), variant_bool(true));
        let found = tracker
            .apply_props_changed(
                "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                "org.bluez.Device1",
                &resolved,
            )
            .unwrap();
        assert_eq!(found.label, "Alex AirPods (AirPods Direct)");

        // Disconnecting resets `ServicesResolved` to false so the next connect waits again.
        let mut disc = PropMap::new();
        disc.insert("Connected".into(), variant_bool(false));
        assert_eq!(
            tracker.apply_props_changed(
                "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                "org.bluez.Device1",
                &disc
            ),
            None
        );
        let mut reconn = PropMap::new();
        reconn.insert("Connected".into(), variant_bool(true));
        assert_eq!(
            tracker.apply_props_changed(
                "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                "org.bluez.Device1",
                &reconn
            ),
            None
        );
        let found = tracker
            .apply_props_changed(
                "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                "org.bluez.Device1",
                &resolved,
            )
            .unwrap();
        assert_eq!(found.label, "Alex AirPods (AirPods Direct)");

        let mut off = PropMap::new();
        off.insert("Powered".into(), variant_bool(false));
        assert_eq!(
            tracker.apply_props_changed("/org/bluez/hci0", "org.bluez.Adapter1", &off),
            None
        );
    }

    #[test]
    fn watcher_tracks_get_managed_objects_properties_sleep_and_disconnect_over_private_dbus() {
        let daemon_bin = ["/bin/dbus-daemon", "/usr/bin/dbus-daemon"]
            .into_iter()
            .find(|p| std::path::Path::new(p).exists());
        let Some(bin) = daemon_bin else { return };

        let output = crate::desktop::background_process::command(bin)
            .args(["--session", "--fork", "--print-address", "--print-pid"])
            .output()
            .unwrap();
        if !output.status.success() {
            return;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
        let Some(addr) = lines.next().map(str::to_owned) else {
            return;
        };
        let Some(pid): Option<i32> = lines.next().and_then(|s| s.parse().ok()) else {
            return;
        };

        struct KillGuard(i32);
        impl Drop for KillGuard {
            fn drop(&mut self) {
                let _ = crate::desktop::background_process::command("kill")
                    .args(["-TERM", &self.0.to_string()])
                    .status();
            }
        }
        let _guard = KillGuard(pid);

        let server_addr = addr.clone();
        let (server_ready_tx, server_ready_rx) = std::sync::mpsc::channel();
        let (step_tx, step_rx) = std::sync::mpsc::channel::<()>();
        let server = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            rt.block_on(async move {
                let conn = zbus::connection::Builder::address(server_addr.as_str())
                    .name("org.bluez")
                    .name("org.freedesktop.login1")
                    .build()
                    .await
                    .unwrap();
                let mut stream = MessageStream::from(&conn);
                server_ready_tx.send(()).unwrap();

                while let Some(Ok(msg)) = stream.next().await {
                    let hdr = msg.header();
                    if hdr.message_type() == message::Type::MethodCall
                        && hdr.member().map(|m| m.as_str()) == Some("GetManagedObjects")
                    {
                        let mut dev = PropMap::new();
                        dev.insert("Address".into(), variant_str("AA:BB:CC:DD:EE:FF"));
                        dev.insert("Alias".into(), variant_str("Bus AirPods"));
                        dev.insert("UUIDs".into(), variant_uuids(&[AAP_UUID]));
                        dev.insert("Modalias".into(), variant_str("bluetooth:v004Cp2027d0429"));
                        dev.insert("Connected".into(), variant_bool(false));
                        dev.insert("ServicesResolved".into(), variant_bool(false));
                        let mut managed = ManagedObjects::new();
                        managed.insert(
                            OwnedObjectPath::try_from("/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF")
                                .unwrap(),
                            HashMap::from([("org.bluez.Device1".into(), dev)]),
                        );
                        conn.reply(&hdr, &(managed,)).await.unwrap();
                        break;
                    }
                }

                let _ = step_rx.recv();
                let mut on = PropMap::new();
                on.insert("Connected".into(), variant_bool(true));
                on.insert("ServicesResolved".into(), variant_bool(true));
                conn.emit_signal(
                    Option::<&str>::None,
                    "/org/bluez/hci0/dev_AA_BB_CC_DD_EE_FF",
                    "org.freedesktop.DBus.Properties",
                    "PropertiesChanged",
                    &("org.bluez.Device1", on, Vec::<String>::new()),
                )
                .await
                .unwrap();
                conn.emit_signal(
                    Option::<&str>::None,
                    "/org/freedesktop/login1",
                    "org.freedesktop.login1.Manager",
                    "PrepareForSleep",
                    &(true,),
                )
                .await
                .unwrap();
                let _ = step_rx.recv();
            });
        });

        server_ready_rx
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        let stop = Arc::new(WatcherStop::default());
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        let handle = spawn_watcher(stop.clone(), Some(addr), move |ev| {
            let _ = ev_tx.send(ev);
        })
        .unwrap();

        std::thread::sleep(Duration::from_millis(60));
        step_tx.send(()).unwrap();

        let ev1 = ev_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            matches!(ev1, BluezEvent::TargetChanged(Some(ref d)) if d.label == "Bus AirPods (AirPods Direct)")
        );
        let ev2 = ev_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(ev2, BluezEvent::Sleep(true));

        stop.signal();
        let _ = step_tx.send(());
        handle.join().unwrap();
        server.join().unwrap();
    }
}
