//! Fixture modes and installed applications for scenes and tests.

use std::path::PathBuf;

use super::{Applications, Selection, StatusTransformation};
use crate::application_catalog::InstalledApplication;
use crate::dictation::text_replacements::TextReplacement;
use crate::rune_ui::Ui;

/// Representative modes: a configured chat mode and an empty one.
pub(in crate::rune_ui) fn fixture(ui: &mut Ui) {
    let mut chat = ui.settings.dictation_processing.default_mode.clone();
    chat.name = "Chat".into();
    chat.applications = vec!["Firefox".into(), "Slack".into()];
    chat.replacements = vec![
        TextReplacement {
            matched_phrase: "open code".into(),
            output: "OpenCode".into(),
        },
        TextReplacement {
            matched_phrase: "hex app".into(),
            output: "Hex".into(),
        },
    ];
    chat.transformations = vec!["smart-punctuation".into()];
    chat.post_processing.enabled = true;
    chat.post_processing.model = Some("anthropic/claude-sonnet-4-5".into());
    chat.post_processing.variant = Some("high".into());
    let mut code = ui.settings.dictation_processing.default_mode.clone();
    code.name = "Terminal".into();
    code.applications = vec!["WezTerm".into()];
    ui.settings.dictation_processing.modes = vec![chat, code];
    ui.modes.status.transformations = vec![
        StatusTransformation {
            id: "smart-punctuation".into(),
            name: "Smart punctuation".into(),
            description: Some("Curly quotes, dashes, and ellipses".into()),
        },
        StatusTransformation {
            id: "normalize-links".into(),
            name: "Normalize links".into(),
            description: None,
        },
    ];
    fixture_catalog(ui);
    ui.modes.select_in(&ui.settings, Selection::Custom(0));
}

/// The fixture's installed applications and their stand-in icons.
pub(in crate::rune_ui) fn fixture_catalog(ui: &mut Ui) {
    let app = |name: &str, path: &str| InstalledApplication {
        name: name.into(),
        bundle_id: None,
        path: PathBuf::from(path),
    };
    ui.modes.applications = Applications::Loaded(vec![
        app("Firefox", "/usr/share/applications/firefox.desktop"),
        app("Slack", "/usr/share/applications/slack.desktop"),
        app("Visual Studio Code", "/usr/share/applications/code.desktop"),
        app(
            "WezTerm",
            "/usr/share/applications/org.wezfurlong.wezterm.desktop",
        ),
        app("Zed", "/usr/share/applications/dev.zed.Zed.desktop"),
    ]);
    // Stand-in icons avoid host dependencies; Zed keeps its monogram.
    let cache = ui
        .modes
        .icon_cache
        .get_or_insert_with(|| rune::ImageCache::new(std::sync::Arc::new(|| {})));
    let icons = [
        ("firefox", [255, 113, 57]),
        ("slack", [74, 21, 75]),
        ("code", [0, 122, 204]),
        ("org.wezfurlong.wezterm", [52, 58, 64]),
    ]
    .map(|(id, rgb)| {
        let icon = cache.rgba(FIXTURE_ICON, FIXTURE_ICON, fixture_icon(rgb));
        let _ = icon.wait();
        (
            PathBuf::from(format!("/usr/share/applications/{id}.desktop")),
            icon,
        )
    });
    ui.modes.icons.get_mut().extend(icons);
}

/// The catalog with the call apps the Calls fixtures name by bundle ID,
/// each with a stand-in icon.
pub(in crate::rune_ui) fn fixture_call_catalog(ui: &mut Ui) {
    fixture_catalog(ui);
    let calls = [
        ("Slack", "com.tinyspeck.slackmacgap", [74, 21, 75]),
        ("zoom.us", "us.zoom.xos", [11, 92, 255]),
    ];
    let cache = ui
        .modes
        .icon_cache
        .get_or_insert_with(|| rune::ImageCache::new(std::sync::Arc::new(|| {})));
    let icons = calls.map(|(name, _, rgb)| {
        let icon = cache.rgba(FIXTURE_ICON, FIXTURE_ICON, fixture_icon(rgb));
        let _ = icon.wait();
        (PathBuf::from(format!("/Applications/{name}.app")), icon)
    });
    if let Applications::Loaded(applications) = &mut ui.modes.applications {
        applications.extend(calls.map(|(name, id, _)| InstalledApplication {
            name: name.into(),
            bundle_id: Some(id.into()),
            path: PathBuf::from(format!("/Applications/{name}.app")),
        }));
    }
    ui.modes.icons.get_mut().extend(icons);
}

const FIXTURE_ICON: u32 = 48;

/// A rounded square in `rgb` with a lighter disc, as straight-alpha RGBA.
fn fixture_icon(rgb: [u8; 3]) -> Vec<u8> {
    let centre = FIXTURE_ICON as f32 / 2.0;
    let (half, corner) = (centre - 2.0, 10.0);
    let mut pixels = Vec::with_capacity((FIXTURE_ICON * FIXTURE_ICON * 4) as usize);
    for y in 0..FIXTURE_ICON {
        for x in 0..FIXTURE_ICON {
            let (dx, dy) = (x as f32 + 0.5 - centre, y as f32 + 0.5 - centre);
            let (qx, qy) = (dx.abs() - half + corner, dy.abs() - half + corner);
            let outside = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - corner;
            let alpha = (0.5 - outside).clamp(0.0, 1.0);
            let disc = (0.5 - (dx.hypot(dy) - 9.0)).clamp(0.0, 1.0) * 0.55;
            let [r, g, b] =
                rgb.map(|v| (f32::from(v) + (255.0 - f32::from(v)) * disc).round() as u8);
            pixels.extend_from_slice(&[r, g, b, (alpha * 255.0).round() as u8]);
        }
    }
    pixels
}
