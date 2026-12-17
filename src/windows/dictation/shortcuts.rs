//! The shortcuts a Windows listener's keyboard hook registers.

use super::*;

/// The next shortcut event or `hex` command, as the action the loop takes,
/// when it occurred, whether it was deliberate (a command records at once,
/// like a toggle press), and the shortcut's flavour. A printing stop leaves
/// its reply in `print`.
#[allow(clippy::too_many_arguments)]
pub(super) fn next_action(
    hotkey: &WindowsHotkeyMonitor,
    held: &mut Option<crate::windows::input::HotkeyEvent>,
    commands: Option<&mpsc::Receiver<ListenerCommand>>,
    deferred: &mut std::collections::VecDeque<ListenerCommand>,
    recording: bool,
    captured_through: CaptureInstant,
    print: &mut Option<PrintReply>,
    latest: &crate::dictation::cancel::LatestJob,
) -> Option<(
    HotkeyAction,
    CaptureInstant,
    bool,
    crate::dictation::DictationFlavour,
)> {
    if let Some(event) = held.take().or_else(|| hotkey.events.try_recv().ok()) {
        return Some((
            event.action,
            event.occurred_at(captured_through),
            false,
            event.flavour,
        ));
    }
    let command = deferred.pop_front().or_else(|| commands?.try_recv().ok())?;
    let (action, flavour) = match command {
        ListenerCommand::Dictation { action, raw } => (
            match action {
                CaptureAction::Start => HotkeyAction::Start,
                CaptureAction::Stop => HotkeyAction::Finish,
                CaptureAction::Cancel => HotkeyAction::Cancel,
                CaptureAction::Toggle if recording => HotkeyAction::Finish,
                CaptureAction::Toggle => HotkeyAction::Start,
            },
            if raw {
                crate::dictation::DictationFlavour::Raw
            } else {
                crate::dictation::DictationFlavour::Normal
            },
        ),
        ListenerCommand::PasteLast => (
            HotkeyAction::PasteLast,
            crate::dictation::DictationFlavour::Normal,
        ),
        ListenerCommand::StopAndPrint(reply) => {
            *print = Some(reply);
            (
                HotkeyAction::Finish,
                crate::dictation::DictationFlavour::Normal,
            )
        }
    };
    if action == HotkeyAction::Finish {
        latest.begin_finish();
    }
    Some((action, captured_through, true, flavour))
}

/// The shortcuts a listener's keyboard hook registers.
#[derive(PartialEq)]
pub(super) struct Shortcuts {
    pub(super) hotkey: WindowsHotkey,
    pub(super) paste_last_hotkey: Option<WindowsHotkey>,
    pub(super) raw_dictation_hotkey: Option<WindowsHotkey>,
    pub(super) terminal_paste_hotkey: Option<WindowsHotkey>,
    pub(super) second_dictation_hotkey: Option<WindowsHotkey>,
    pub(super) model_switch_hotkey: Option<WindowsHotkey>,
    pub(super) meeting_hotkey: Option<WindowsHotkey>,
    pub(super) screen_recording_hotkey: Option<WindowsHotkey>,
    pub(super) annotate_hotkey: Option<WindowsHotkey>,
    pub(super) cancel_hotkey: Option<WindowsHotkey>,
    pub(super) cancel_any_mode: bool,
    pub(super) double_tap_lock: bool,
    pub(super) double_tap_only: bool,
    pub(super) shortcut_mode: crate::dictation::ShortcutMode,
    pub(super) share_dictation_shortcut: bool,
}

impl Shortcuts {
    /// The shortcuts `config` registers, as the listener starts and restarts
    /// them when settings change.
    pub(super) fn from_config(config: &WindowsDictationConfig) -> Self {
        Self {
            hotkey: config.hotkey.clone(),
            paste_last_hotkey: config.paste_last_hotkey.clone(),
            raw_dictation_hotkey: config.raw_dictation_hotkey.clone(),
            terminal_paste_hotkey: config.terminal_paste_hotkey.clone(),
            second_dictation_hotkey: config.second_dictation_hotkey.clone(),
            model_switch_hotkey: config.model_switch_hotkey.clone(),
            meeting_hotkey: config.meeting_hotkey.clone(),
            screen_recording_hotkey: config.screen_recording_hotkey.clone(),
            annotate_hotkey: config.annotate_hotkey.clone(),
            cancel_hotkey: config.cancel_hotkey.clone(),
            cancel_any_mode: config.cancel_any_mode,
            double_tap_lock: config.double_tap_lock,
            double_tap_only: config.double_tap_only,
            shortcut_mode: config.shortcut_mode,
            share_dictation_shortcut: config.share_dictation_shortcut,
        }
    }

    pub(super) fn start(
        &self,
        activity: InputActivity,
        latest: crate::dictation::cancel::LatestJob,
    ) -> Result<WindowsHotkeyMonitor> {
        // Double-tap-only depends on the double-tap window; without the lock
        // there is no second tap to wait for.
        WindowsHotkeyMonitor::start(
            activity,
            self.hotkey.clone(),
            self.paste_last_hotkey.clone(),
            self.raw_dictation_hotkey.clone(),
            self.terminal_paste_hotkey.clone(),
            self.second_dictation_hotkey.clone(),
            self.model_switch_hotkey.clone(),
            self.meeting_hotkey.clone(),
            self.screen_recording_hotkey.clone(),
            self.annotate_hotkey.clone(),
            self.cancel_hotkey.clone(),
            self.cancel_any_mode,
            self.double_tap_lock,
            self.double_tap_lock && self.double_tap_only,
            self.shortcut_mode,
            self.share_dictation_shortcut,
            latest,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::{AppSettings, HotkeyBinding, ScreenshotSettings};
    use crate::windows::dictation::WindowsDictationConfig;
    use crate::windows::input::WindowsHotkey;

    #[test]
    fn screen_recording_registers_only_while_its_lab_is_on() {
        let binding = HotkeyBinding::screenshot_record_default();
        let mut settings = AppSettings {
            screenshots: ScreenshotSettings {
                record_hotkey: Some(binding.clone()),
                ..ScreenshotSettings::default()
            },
            ..AppSettings::default()
        };
        let registered = |settings: &AppSettings| {
            Shortcuts::from_config(&WindowsDictationConfig::from_settings(settings))
                .screen_recording_hotkey
                .clone()
        };

        settings.labs.screen_recording = false;
        settings.labs.screenshots = true;
        settings.capture.enabled = true;
        assert!(
            registered(&settings).is_none(),
            "the lab off registers nothing, even with Annotate and Screenshots on"
        );

        // Independent of Annotate and Labs › Screenshots.
        settings.labs.screen_recording = true;
        settings.labs.screenshots = false;
        settings.capture.enabled = false;
        assert_eq!(registered(&settings), Some(WindowsHotkey::from(&binding)));

        settings.labs.screen_recording = false;
        assert!(registered(&settings).is_none());
    }
}
