//! `hex phones`: pair a phone (a QR code and a one-time code), list the
//! paired phones, and remove them. It edits `phones.json` directly, so it
//! works whether or not Hex is running; the running app reads the change
//! on the next phone request.

use clap::Subcommand;
use color_eyre::eyre::{Result, bail};
use serde::Serialize;

use super::registry::{self, Store};
use super::{PhoneNetwork, Settings};
use crate::app_settings::AppSettings;
use crate::labs::Feature;

#[derive(Subcommand, Debug)]
pub enum PhonesCommand {
    /// Show a QR code and a one-time code that pairs a phone with this
    /// computer (expires in five minutes).
    Pair,
    /// List the paired phones.
    List {
        /// Print JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Remove a paired phone; its next request is refused.
    Revoke {
        /// The phone's id from `hex phones list`.
        #[arg(required_unless_present = "all")]
        id: Option<String>,
        /// Remove every paired phone.
        #[arg(long, conflicts_with = "id")]
        all: bool,
    },
}

pub fn run(command: &PhonesCommand) -> Result<()> {
    let store = Store::open()?;
    match command {
        PhonesCommand::Pair => pair(&store),
        PhonesCommand::List { json } => list(&store, *json),
        PhonesCommand::Revoke { id, all } => {
            let removed = store.revoke(if *all { None } else { id.as_deref() })?;
            match (removed, id) {
                (0, Some(id)) => bail!("no paired phone has the id {id}"),
                (1, Some(_)) => println!("Removed the phone."),
                (count, _) => println!("Removed {count} phones."),
            }
            Ok(())
        }
    }
}

fn pair(store: &Store) -> Result<()> {
    let saved = AppSettings::read()?;
    if !Feature::Phones.shipped() || !Feature::Phones.on(&saved) {
        bail!(
            "Labs › {} is off; turn it on first with `hex labs on {}`",
            Feature::Phones.title(),
            Feature::Phones.name()
        );
    }
    let settings = Settings::from_labs(&saved.labs);
    let addresses = super::network::addresses(settings.network);
    let urls = super::phone_urls(&settings, &addresses);
    let Some(url) = urls.first() else {
        bail!(match settings.network {
            PhoneNetwork::Tailnet =>
                "this computer has no tailnet address; is Tailscale running and signed in?",
            PhoneNetwork::LocalNetwork => "this computer has no private local network address",
            PhoneNetwork::ThisComputer =>
                "set labs.phones_url to the address your proxy serves, such as https://mac.your-tailnet.ts.net",
        });
    };
    let code = registry::display_code(&store.begin_pairing(crate::desktop::events::now_ms())?);
    let qr = qrcode::QrCode::new(super::pairing_link(url, &code).as_bytes())?;
    let picture = qr
        .render::<qrcode::render::unicode::Dense1x2>()
        .quiet_zone(true)
        .build();
    println!("Scan this with Hex on your phone, or type the address and code:\n");
    println!("{picture}");
    println!("  Address  {url}");
    for other in &urls[1..] {
        println!("           {other}");
    }
    println!("  Code     {code}  (works once, for 5 minutes)\n");
    if settings.network == PhoneNetwork::LocalNetwork && settings.url.is_none() {
        println!(
            "On a local network, audio and text travel unencrypted; anyone who can see your \
             Wi-Fi traffic can read them. A tailnet encrypts them."
        );
    }
    if crate::local_api::running_pid().is_none() {
        println!("Hex isn't running; start it so the phone can connect.");
    }
    Ok(())
}

#[derive(Serialize)]
struct Listed<'a> {
    id: &'a str,
    name: &'a str,
    paired_ms: u64,
    last_used_ms: Option<u64>,
}

fn list(store: &Store, json: bool) -> Result<()> {
    let registry = store.read()?;
    if json {
        let phones: Vec<Listed> = registry
            .devices
            .iter()
            .map(|device| Listed {
                id: &device.id,
                name: &device.name,
                paired_ms: device.paired_ms,
                last_used_ms: device.last_used_ms,
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "phones": phones }))?
        );
        return Ok(());
    }
    if registry.devices.is_empty() {
        println!("No paired phones. Pair one with `hex phones pair`.");
        return Ok(());
    }
    for device in &registry.devices {
        let used = device.last_used_ms.map_or_else(
            || "never used".to_owned(),
            |ms| format!("last used {}", age(ms)),
        );
        println!("{}  {}  ({used})", device.id, device.name);
    }
    Ok(())
}

fn age(ms: u64) -> String {
    let minutes = crate::desktop::events::now_ms().saturating_sub(ms) / 60_000;
    match minutes {
        0..10 => "in the last 10 minutes".to_owned(),
        10..120 => format!("{minutes} minutes ago"),
        120..2880 => format!("{} hours ago", minutes / 60),
        _ => format!("{} days ago", minutes / 1440),
    }
}
