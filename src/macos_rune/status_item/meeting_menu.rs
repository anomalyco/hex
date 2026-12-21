//! Meeting recording rows and Labs › Upcoming meetings in the macOS status
//! menu.

use objc2_foundation::NSString;

use super::{STATUS_ITEM, StatusItemController};
use crate::desktop::i18n::{menu_label as label, tr};

#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct MeetingMenu {
    pub(super) status: Option<String>,
    pub(super) button_title: String,
    pub(super) recording: bool,
    pub(super) can_start: bool,
    pub(super) can_stop: bool,
    /// Labs › Mute the microphone while recording: the row's title while it
    /// shows, which is only while a recording runs with the lab on.
    pub(super) mute: Option<String>,
    /// One Copy Section item per live chapter.
    pub(super) sections: Vec<String>,
}

pub(super) fn meeting_menu(
    state: &crate::meeting::watcher::MeetingMenuState,
    enabled: bool,
) -> MeetingMenu {
    use crate::meeting::watcher::MeetingMenuState;
    match state {
        MeetingMenuState::Idle => MeetingMenu {
            can_start: enabled,
            ..Default::default()
        },
        // A stop asked while the recorder starts keeps Record disabled and
        // says so, exactly as the tray's Stopping item does.
        MeetingMenuState::Starting { stopping } => MeetingMenu {
            status: Some(if *stopping {
                tr("Stopping…").into()
            } else {
                tr("Starting meeting recording…").into()
            }),
            button_title: String::new(),
            recording: true,
            can_start: false,
            can_stop: false,
            mute: None,
            sections: Vec::new(),
        },
        // A stop already went to the recorder: Stop hides, Record stays
        // disabled, and the elapsed time holds until the transcription row
        // takes over (as the tray's Stopping item does).
        MeetingMenuState::Recording {
            started,
            stopping: true,
            ..
        } => MeetingMenu {
            status: Some(tr("Stopping…").into()),
            button_title: button_timer(
                &crate::meeting::format_duration(started.elapsed().as_millis() as u64),
                crate::labs::hide_meeting_menu_bar_timer(),
            ),
            recording: true,
            can_start: false,
            can_stop: false,
            mute: None,
            sections: Vec::new(),
        },
        MeetingMenuState::Recording {
            started,
            title,
            chapters,
            warning,
            ..
        } => {
            let elapsed = crate::meeting::format_duration(started.elapsed().as_millis() as u64);
            let mut status = format!("{} · {} · {elapsed}", tr("Recording"), menu_title(title));
            // Labs › Mute the microphone while recording says so in place of
            // the silence warning, which the microphone's own track no longer
            // shows while Hex leaves it out.
            let muted = crate::meeting::microphone_muted();
            if muted {
                status.push_str(" · ");
                status.push_str(tr("Microphone muted"));
            } else if warning.is_some() {
                status.push_str(" · ");
                status.push_str(tr("Microphone is silent"));
            }
            let mute = crate::labs::meeting_microphone_mute().then(mute_title);
            MeetingMenu {
                status: Some(status),
                button_title: button_timer(&elapsed, crate::labs::hide_meeting_menu_bar_timer()),
                recording: true,
                can_start: false,
                can_stop: true,
                mute,
                sections: chapters
                    .iter()
                    .map(|chapter| {
                        format!(
                            "{} · {}",
                            crate::meeting::format_duration(chapter.start_ms),
                            menu_title(&chapter.title)
                        )
                    })
                    .collect(),
            }
        }
        MeetingMenuState::Transcribing { .. } => MeetingMenu {
            status: Some(tr("Transcribing meeting…").into()),
            ..Default::default()
        },
    }
}

pub(super) fn button_timer(elapsed: &str, hide: bool) -> String {
    if hide {
        String::new()
    } else {
        format!(" {elapsed}")
    }
}

/// Labs › Mute the microphone while recording's row: choosing it does what
/// the title says. Its title follows the switch itself, so a lab turned off
/// under a muted recording reads Mute Microphone again as the row goes.
pub(super) fn mute_title() -> String {
    if crate::meeting::microphone_muted() {
        label("Unmute Microphone", tr("Unmute microphone"))
    } else {
        label("Mute Microphone", tr("Mute microphone"))
    }
}

/// A meeting title short enough for one menu line.
pub(super) fn menu_title(title: &str) -> String {
    const MAX_CHARS: usize = 48;
    let title = title.trim();
    if title.chars().count() <= MAX_CHARS {
        return title.into();
    }
    let cut = title.chars().take(MAX_CHARS - 1).collect::<String>();
    format!("{}…", cut.trim_end())
}

/// Labs › Upcoming meetings in menu bar's section, refreshed on the meeting
/// tick and as the menu opens. It only formats the meeting controller's last
/// calendar read: EventKit is never touched here.
pub fn update_calendar_menu() {
    refresh_upcoming();
}

pub(super) fn refresh_upcoming() {
    let section = crate::calendar_menu::section(crate::calendar::wall_clock_ms());
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        let Some(rows) = section else {
            hide_upcoming(controller);
            return;
        };
        let labels = rows.iter().map(|row| row.label.clone()).collect::<Vec<_>>();
        let meetings = rows.into_iter().map(|row| row.meeting).collect::<Vec<_>>();
        let was_hidden = controller.upcoming_hidden.replace(false);
        let unchanged = !was_hidden && {
            let current_labels = controller.upcoming_labels.borrow();
            let current_meetings = controller.upcoming_meetings.borrow();
            *current_labels == labels && *current_meetings == meetings
        };
        if unchanged {
            return;
        }
        controller.upcoming_header.setHidden(false);
        controller.upcoming_separator.setHidden(false);
        controller.upcoming_empty.setHidden(!labels.is_empty());
        for (index, item) in controller.upcoming_slots.iter().enumerate() {
            item.setHidden(index >= labels.len());
            if let Some(label) = labels.get(index) {
                item.setTitle(&NSString::from_str(label));
            }
        }
        // Assign after every AppKit call: no `RefCell` borrow is held across
        // one, so a menu callback can read the shown rows meanwhile.
        *controller.upcoming_labels.borrow_mut() = labels;
        *controller.upcoming_meetings.borrow_mut() = meetings;
    });
}

/// Hides the section and forgets what it showed, so showing it again writes
/// every row anew.
fn hide_upcoming(controller: &StatusItemController) {
    if controller.upcoming_hidden.replace(true) {
        return;
    }
    controller.upcoming_header.setHidden(true);
    controller.upcoming_empty.setHidden(true);
    controller.upcoming_separator.setHidden(true);
    for item in &controller.upcoming_slots {
        item.setHidden(true);
    }
    controller.upcoming_labels.borrow_mut().clear();
    controller.upcoming_meetings.borrow_mut().clear();
}
