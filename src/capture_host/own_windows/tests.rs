//! Regression tests for private HUD window exclusion.

use super::private_window_ids;

#[test]
fn private_window_ids_keep_pins_history_and_hud_without_duplicates() {
    assert_eq!(
        private_window_ids(vec![7, 8], Some(42), vec![9, 0, 8]),
        vec![7, 8, 42, 9]
    );
    assert_eq!(private_window_ids(vec![42], Some(42), vec![42]), vec![42]);
    assert_eq!(
        private_window_ids(Vec::new(), None, Vec::new()),
        Vec::<u32>::new()
    );
}

#[cfg(all(target_os = "macos", hex_capture))]
mod macos {
    use std::sync::atomic::Ordering;

    use super::super::{
        ALWAYS_EXCLUDED, OWN_WINDOWS, allow_own_window_in_capture, history_window, hud_window_ids,
        is_hud_window, own_windows_of, own_windows_recorded, record_own_windows,
        register_hud_window, set_history_window, sync_screenshot_pin_windows,
    };

    #[test]
    fn hud_registration_tracks_lifecycle_and_replaces_only_its_own_id() {
        let first = register_hud_window(Some(7001));
        let second = register_hud_window(None);

        assert_eq!(first.window(), Some(7001));
        assert_eq!(second.window(), None);
        assert!(is_hud_window(7001));
        assert!(hud_window_ids().contains(&7001));
        assert!(!hud_window_ids().contains(&0));

        second.set_window(Some(0));
        second.set_window(Some(7002));
        assert_eq!(second.window(), Some(7002));
        assert_eq!(hud_window_ids(), vec![7001, 7002]);

        let duplicate = register_hud_window(Some(7001));
        assert_eq!(
            hud_window_ids(),
            vec![7001, 7002],
            "a duplicate ID is listed once"
        );
        first.set_window(Some(7003));
        assert!(is_hud_window(7001), "the duplicate still holds 7001");
        assert!(is_hud_window(7003));
        assert_eq!(hud_window_ids(), vec![7003, 7002, 7001]);

        duplicate.unregister();
        assert!(!is_hud_window(7001));
        assert!(is_hud_window(7003));
        assert_eq!(hud_window_ids(), vec![7003, 7002]);

        first.set_window(None);
        assert_eq!(first.window(), None);
        assert!(!is_hud_window(7003));
        first.unregister();
        drop(second);
        assert!(!is_hud_window(7001));
        assert!(!is_hud_window(7002));
        assert!(!is_hud_window(7003));
    }

    #[test]
    fn hud_window_id_reuse_is_safe_and_clears_only_its_own_registration() {
        let stale = register_hud_window(Some(7010));
        let fresh = register_hud_window(Some(7010));

        stale.unregister();
        assert!(
            is_hud_window(7010),
            "unregistering one registration keeps the other"
        );
        drop(fresh);
        assert!(!is_hud_window(7010));

        let first = register_hud_window(Some(7011));
        let second = register_hud_window(Some(7011));
        first.set_window(Some(7012));
        assert!(is_hud_window(7011));
        assert!(is_hud_window(7012));
        assert_eq!(hud_window_ids(), vec![7012, 7011]);
        first.set_window(None);
        assert!(is_hud_window(7011));
        assert!(!is_hud_window(7012));
        drop(second);
        assert!(!is_hud_window(7011));
    }

    #[test]
    fn hud_windows_stay_excluded_with_settings_on_allowed_override_and_history() {
        let previous_recorded = own_windows_recorded();
        let previous_allowed = scrawl_capture::ALLOWED_OWN_WINDOW.load(Ordering::Acquire);

        record_own_windows(true);
        allow_own_window_in_capture(Some(7201));
        let hud = register_hud_window(Some(7201));
        set_history_window(Some(7202));
        let snapshot = *OWN_WINDOWS.lock().unwrap();
        let active = own_windows_of(&snapshot);

        assert!(active.recorded.load(Ordering::Acquire));
        assert!(
            active.excluded.contains(&7201),
            "the replay/input snapshot includes the HUD window"
        );
        {
            let excluded = active.always_excluded.lock().unwrap();
            assert!(
                excluded.contains(&7201),
                "HUD excluded even with overlays recorded"
            );
            assert!(excluded.contains(&7202), "History stays excluded");
        }
        assert!(
            scrawl_capture::capture::private_excluded_windows().contains(&7201),
            "capture rules keep the HUD window over allowed_own_window"
        );
        assert!(scrawl_capture::capture::is_private_excluded(7201));

        sync_screenshot_pin_windows();
        {
            let excluded = ALWAYS_EXCLUDED.lock().unwrap();
            assert!(excluded.contains(&7201), "pin refresh keeps HUD");
            assert!(excluded.contains(&7202), "pin refresh keeps History");
        }

        hud.set_window(Some(7203));
        {
            let excluded = ALWAYS_EXCLUDED.lock().unwrap();
            assert!(!excluded.contains(&7201));
            assert!(excluded.contains(&7202));
            assert!(excluded.contains(&7203));
        }
        assert_eq!(history_window(), Some(7202));

        set_history_window(None);
        assert_eq!(history_window(), None);
        {
            let excluded = ALWAYS_EXCLUDED.lock().unwrap();
            assert!(!excluded.contains(&7202), "cleared History unregisters");
            assert!(excluded.contains(&7203), "HUD stays registered");
        }

        set_history_window(Some(7204));
        drop(hud);
        assert!(!scrawl_capture::capture::is_private_excluded(7203));
        {
            let excluded = ALWAYS_EXCLUDED.lock().unwrap();
            assert!(!excluded.contains(&7203));
            assert!(excluded.contains(&7204), "unregistering HUD keeps History");
        }
        set_history_window(None);
        assert!(!ALWAYS_EXCLUDED.lock().unwrap().contains(&7204));

        allow_own_window_in_capture((previous_allowed != 0).then_some(previous_allowed));
        record_own_windows(previous_recorded);
    }
}
