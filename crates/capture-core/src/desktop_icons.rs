//! Leaving Finder's desktop icon windows out of a display still, without hiding the
//! wallpaper, Dock, ordinary Finder windows or Finder panels.

use std::collections::{BTreeMap, BTreeSet};

use objc2_core_graphics::kCGDesktopIconWindowLevel;
use screencapturekit::shareable_content::{SCDisplay, SCShareableContent, SCWindow};
use screencapturekit::stream::content_filter::SCContentFilter;

use crate::error::Error;
use crate::plan::Exclusions;

/// Finder's bundle identifier.
pub(crate) const FINDER_BUNDLE_ID: &str = "com.apple.finder";

/// The process and bundle of an application in a shareable-content snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AppFact {
    pub pid: i32,
    pub bundle: String,
}

impl AppFact {
    fn is_finder(&self) -> bool {
        self.bundle == FINDER_BUNDLE_ID
    }
}

/// The parts of a window in a shareable-content snapshot that decide whether a still
/// leaves it out. Finder's desktop icons are the negative desktop icon window level
/// documented by CoreGraphics; ordinary Finder windows, panels and menus sit on other
/// layers and stay in the still. The wallpaper belongs to Dock/WindowServer, not Finder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WindowFact {
    pub id: u32,
    pub owner: Option<AppFact>,
    pub layer: i32,
}

/// Whether `window` is Finder's desktop icon layer, but not a Finder window or panel.
pub(crate) fn is_finder_desktop_icon_window(window: &WindowFact) -> bool {
    window.owner.as_ref().is_some_and(AppFact::is_finder)
        && window.layer == kCGDesktopIconWindowLevel
}

/// The windows a display still leaves out when hiding desktop icons: the host's
/// existing window/app exclusions plus Finder's desktop icon windows. Using only
/// window exclusions keeps ordinary Finder windows, panels, menus, the Dock and the
/// wallpaper in the still, and avoids whole-app filtering.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DesktopIconPlan {
    pub windows: Vec<u32>,
}

/// Plans the window-excluding display filter for `hide_desktop_icons` from one
/// shareable-content snapshot.
pub(crate) fn plan_desktop_icon_filter(
    apps: &[AppFact],
    windows: &[WindowFact],
    exclude: &Exclusions,
) -> Result<DesktopIconPlan, Error> {
    if !exclude.apps.is_empty()
        && let Some(window) = windows.iter().find(|window| {
            exclude.windows.contains(&window.id)
                && !window
                    .owner
                    .as_ref()
                    .is_some_and(|owner| exclude.apps.contains(&owner.pid))
        })
    {
        return Err(Error::Exclusion(format!(
            "window {} does not belong to an excluded app",
            window.id
        )));
    }

    let has_finder = apps
        .iter()
        .chain(windows.iter().filter_map(|window| window.owner.as_ref()))
        .any(AppFact::is_finder);
    if !has_finder {
        return Err(Error::Exclusion(
            "Finder is not available to hide desktop icons".into(),
        ));
    }

    let mut excluded = BTreeSet::new();
    let mut found_desktop_icons = false;
    for window in windows {
        let excluded_by_host = exclude.windows.contains(&window.id)
            || window
                .owner
                .as_ref()
                .is_some_and(|owner| exclude.apps.contains(&owner.pid));
        let desktop_icon = is_finder_desktop_icon_window(window);
        found_desktop_icons |= desktop_icon;
        if excluded_by_host || desktop_icon {
            excluded.insert(window.id);
        }
    }
    if !found_desktop_icons {
        return Err(Error::Exclusion(
            "no Finder desktop icon windows were found to hide".into(),
        ));
    }
    Ok(DesktopIconPlan {
        windows: excluded.into_iter().collect(),
    })
}

/// Builds the display filter for a still that hides Finder's desktop icons. Returns an
/// error if the snapshot cannot identify Finder, so the caller never quietly delivers
/// icons the option promised to hide.
pub(crate) fn display_filter(
    content: &SCShareableContent,
    display: &SCDisplay,
    exclude: &Exclusions,
) -> Result<SCContentFilter, Error> {
    let content_windows = content.windows();
    let app_facts: Vec<AppFact> = content
        .applications()
        .into_iter()
        .map(|app| AppFact {
            pid: app.process_id(),
            bundle: app.bundle_identifier(),
        })
        .collect();
    let window_facts: Vec<WindowFact> = content_windows
        .iter()
        .map(|window| WindowFact {
            id: window.window_id(),
            owner: window.owning_application().map(|app| AppFact {
                pid: app.process_id(),
                bundle: app.bundle_identifier(),
            }),
            layer: window.window_layer(),
        })
        .collect();
    let plan = plan_desktop_icon_filter(&app_facts, &window_facts, exclude)?;
    let windows: BTreeMap<u32, &SCWindow> = content_windows
        .iter()
        .map(|window| (window.window_id(), window))
        .collect();
    let excluded: Vec<&SCWindow> = plan
        .windows
        .iter()
        .map(|id| {
            windows.get(id).copied().ok_or_else(|| {
                Error::Exclusion(format!("window {id} is missing from the shareable content"))
            })
        })
        .collect::<Result<_, _>>()?;
    SCContentFilter::create()
        .with_display(display)
        .with_excluding_windows(&excluded)
        .build()
        .map_err(|error| Error::Exclusion(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_core_graphics::{
        kCGDesktopWindowLevel, kCGDockWindowLevel, kCGFloatingWindowLevel,
        kCGModalPanelWindowLevel, kCGPopUpMenuWindowLevel, kCGStatusWindowLevel,
        kCGUtilityWindowLevel,
    };

    fn app(pid: i32, bundle: &str) -> AppFact {
        AppFact {
            pid,
            bundle: bundle.to_owned(),
        }
    }

    fn owner(pid: i32, bundle: &str) -> Option<AppFact> {
        Some(app(pid, bundle))
    }

    fn window(id: u32, owner: Option<AppFact>, layer: i32) -> WindowFact {
        WindowFact { id, owner, layer }
    }

    fn finder_window(id: u32, layer: i32) -> WindowFact {
        window(id, owner(100, FINDER_BUNDLE_ID), layer)
    }

    fn finder_icon(id: u32) -> WindowFact {
        finder_window(id, kCGDesktopIconWindowLevel)
    }

    fn exclusions(windows: &[u32], apps: &[i32]) -> Exclusions {
        Exclusions {
            windows: windows.to_vec(),
            apps: apps.to_vec(),
        }
    }

    #[test]
    fn finder_desktop_icons_are_excluded_but_wallpaper_ordinary_windows_and_panels_stay() {
        let apps = [app(100, FINDER_BUNDLE_ID), app(200, "com.apple.dock")];
        let windows = [
            finder_icon(1),
            finder_window(2, 0),
            // Finder panels, menus and utility windows keep their own layers.
            finder_window(3, kCGFloatingWindowLevel),
            finder_window(4, kCGModalPanelWindowLevel),
            finder_window(5, kCGUtilityWindowLevel),
            finder_window(6, kCGStatusWindowLevel),
            finder_window(7, kCGPopUpMenuWindowLevel),
            // Dock/wallpaper and Dock's own windows are not Finder's.
            window(8, owner(200, "com.apple.dock"), kCGDesktopWindowLevel),
            window(9, owner(200, "com.apple.dock"), kCGDockWindowLevel),
            window(10, owner(300, "com.example.editor"), 0),
        ];
        let plan = plan_desktop_icon_filter(&apps, &windows, &Exclusions::default()).unwrap();
        assert_eq!(plan.windows, vec![1]);
    }

    #[test]
    fn finder_panels_and_menus_are_kept_when_hiding_desktop_icons() {
        let windows = [
            finder_icon(1),
            finder_window(2, kCGFloatingWindowLevel),
            finder_window(3, kCGModalPanelWindowLevel),
            finder_window(4, kCGPopUpMenuWindowLevel),
            finder_window(5, kCGUtilityWindowLevel),
        ];
        let plan = plan_desktop_icon_filter(&[], &windows, &Exclusions::default()).unwrap();
        assert_eq!(plan.windows, vec![1]);
    }

    #[test]
    fn missing_finder_is_reported_instead_of_silently_showing_icons() {
        let apps = [app(200, "com.apple.dock")];
        let windows = [window(1, owner(300, "com.example.editor"), 0)];
        let error = plan_desktop_icon_filter(&apps, &windows, &Exclusions::default()).unwrap_err();
        assert!(
            matches!(&error, Error::Exclusion(message) if message.contains("Finder")),
            "{error}"
        );
    }

    #[test]
    fn finder_can_be_found_from_window_owners_when_the_app_list_omits_it() {
        let windows = [finder_icon(1), finder_window(2, 0)];
        let plan = plan_desktop_icon_filter(&[], &windows, &Exclusions::default()).unwrap();
        assert_eq!(plan.windows, vec![1]);
    }

    #[test]
    fn existing_window_and_app_exclusions_augment_window_list_without_app_filtering() {
        let apps = [app(100, FINDER_BUNDLE_ID), app(300, "ai.opencode.hex")];
        let windows = [
            finder_icon(1),
            finder_window(2, 0),
            finder_window(3, kCGModalPanelWindowLevel),
            window(4, owner(300, "ai.opencode.hex"), 0),
            window(5, owner(300, "ai.opencode.hex"), 25),
            window(6, owner(400, "com.example.other"), 0),
        ];

        // Window-only exclusions add the desktop icon and keep Hex's settings window.
        let plan = plan_desktop_icon_filter(&apps, &windows, &exclusions(&[5], &[])).unwrap();
        assert_eq!(plan.windows, vec![1, 5]);

        // Whole-app exclusions expand to that app's snapshot windows in the same
        // window-excluding filter.
        let plan = plan_desktop_icon_filter(&apps, &windows, &exclusions(&[5], &[300])).unwrap();
        assert_eq!(plan.windows, vec![1, 4, 5]);
    }

    #[test]
    fn an_excluded_window_without_an_owner_is_still_excluded_by_window_id() {
        let windows = [finder_icon(1), window(9, None, 0)];
        let plan = plan_desktop_icon_filter(&[], &windows, &exclusions(&[9], &[])).unwrap();
        assert_eq!(plan.windows, vec![1, 9]);
    }

    #[test]
    fn whole_app_exclusions_are_still_validated() {
        let apps = [app(100, FINDER_BUNDLE_ID), app(300, "ai.opencode.hex")];
        let windows = [
            finder_icon(1),
            finder_window(2, 0),
            window(3, owner(300, "ai.opencode.hex"), 0),
            window(4, owner(400, "com.example.other"), 0),
        ];
        let error =
            plan_desktop_icon_filter(&apps, &windows, &exclusions(&[3, 4], &[300])).unwrap_err();
        assert!(
            matches!(&error, Error::Exclusion(message) if message.contains("does not belong")),
            "{error}"
        );
        let plan = plan_desktop_icon_filter(&apps, &windows, &exclusions(&[3], &[300])).unwrap();
        assert_eq!(plan.windows, vec![1, 3]);
    }

    #[test]
    fn explicit_window_exclusions_union_with_desktop_icons() {
        let windows = [finder_window(1, 0), finder_window(2, 0), finder_icon(3)];
        let plan = plan_desktop_icon_filter(&[], &windows, &exclusions(&[1], &[])).unwrap();
        assert_eq!(plan.windows, vec![1, 3]);
    }

    #[test]
    fn multiple_displays_spaces_and_stage_manager_keep_every_other_finder_window() {
        let apps = [app(100, FINDER_BUNDLE_ID), app(200, "com.apple.dock")];
        let windows = [
            // Desktop icon windows on two displays.
            finder_icon(1),
            finder_icon(2),
            // Ordinary Finder windows and panels on either display and other Spaces,
            // including windows Stage Manager has moved off-stage.
            finder_window(10, 0),
            finder_window(11, 0),
            finder_window(12, kCGModalPanelWindowLevel),
            window(20, owner(200, "com.apple.dock"), kCGDockWindowLevel),
        ];
        let first = plan_desktop_icon_filter(&apps, &windows, &Exclusions::default()).unwrap();
        let second = plan_desktop_icon_filter(&apps, &windows, &Exclusions::default()).unwrap();
        assert_eq!(first, second);
        assert_eq!(first.windows, vec![1, 2]);
    }

    #[test]
    fn an_unsupported_finder_desktop_layer_is_reported_not_silently_ignored() {
        let apps = [app(100, FINDER_BUNDLE_ID)];
        let windows = [
            finder_window(1, 0),
            finder_window(2, kCGModalPanelWindowLevel),
        ];
        let error = plan_desktop_icon_filter(&apps, &windows, &Exclusions::default()).unwrap_err();
        assert!(
            matches!(&error, Error::Exclusion(message) if message.contains("desktop icon")),
            "{error}"
        );
    }
}
