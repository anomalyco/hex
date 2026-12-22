//! Gated macOS Screenshots recording HUD (v15).
//!
//! The HUD is one product: a setup/selection panel, a live recording bar,
//! and the engine workers behind them. Everything here is pure model and
//! gate code: macOS capture builds ship it, and Linux/Windows tests keep the
//! golden UI fixtures; only macOS + Labs › Screenshots + Labs › Screen
//! recording may route to it at runtime. Screenshots recording entries route
//! through [`enabled`].

#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod contract;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod icons;

#[cfg(test)]
mod golden_tests;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod host;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod live;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod live_view;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod menus;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod options;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
mod placement;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod selection;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod setup;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod setup_view;
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) mod tooltip;

/// Whether this executable can run the v15 HUD at all: macOS capture builds
/// only, stable and dev alike.
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) const PLATFORM_ELIGIBLE: bool = cfg!(all(target_os = "macos", hex_capture));

/// The single product gate as a pure truth table: macOS capture build, Labs ›
/// Screenshots on, and Labs › Screen recording on.
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) const fn gate(platform_eligible: bool, screenshots: bool, recording_on: bool) -> bool {
    platform_eligible && screenshots && recording_on
}

/// Whether Screenshots recording entries and HUD paths use v15 right now.
/// Off leaves every existing Screenshots/Annotate path untouched; an
/// in-flight clip is never stopped by this becoming false.
#[cfg(any(test, all(target_os = "macos", hex_capture)))]
pub(crate) fn enabled() -> bool {
    if !PLATFORM_ELIGIBLE {
        return false;
    }
    gate(
        true,
        crate::labs::screenshots(),
        crate::app_settings::screen_recording_on(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gate_requires_macos_capture_screenshots_and_recording() {
        for platform in [false, true] {
            for screenshots in [false, true] {
                for recording in [false, true] {
                    let expected = platform && screenshots && recording;
                    assert_eq!(
                        gate(platform, screenshots, recording),
                        expected,
                        "platform={platform} screenshots={screenshots} recording={recording}"
                    );
                }
            }
        }
        assert!(!gate(true, false, true));
        assert!(!gate(true, true, false));
        assert!(!gate(false, true, true));
        assert!(gate(true, true, true));
    }

    #[test]
    fn hud_is_never_enabled_off_a_macos_capture_build() {
        if !cfg!(all(target_os = "macos", hex_capture)) {
            assert!(!PLATFORM_ELIGIBLE);
            assert!(!enabled());
        }
    }

    #[test]
    fn only_macos_capture_builds_are_platform_eligible() {
        assert_eq!(
            PLATFORM_ELIGIBLE,
            cfg!(all(target_os = "macos", hex_capture))
        );
    }
}
