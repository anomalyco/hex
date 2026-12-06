//! Meeting events: tells one local API subscriber (`GET /meetings/events`)
//! a meeting's id once its final transcript and Markdown are written, and,
//! when it asked for them under Labs › Meeting events for other apps, as the
//! recorder starts, stops, transcribes, discards, or fails it. Only the id
//! leaves this module: no title, path, error text, transcript text, or
//! audio. With nobody subscribed, nothing is queued or kept.

use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::time::Duration;

use crate::meeting::watcher::{ControllerEvent, MeetingMenuState};

/// Events waiting for a slow subscriber; more are dropped and logged.
const BACKLOG: usize = 16;

/// One event a subscriber receives. Every one but `Finished` is a lifecycle
/// event, sent only to a subscriber that asked for them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum MeetingEvent {
    /// The recorder is opening its sources; no id is assigned yet.
    Starting,
    Started(String),
    /// A stop was asked; `None` while the recorder was still starting.
    Stopping(Option<String>),
    Transcribing(Option<String>),
    Finished(String),
    /// The meeting had no speech and went to the Trash.
    Discarded(String),
    /// `None` when it failed before an id was assigned.
    Failed(Option<String>),
}

impl MeetingEvent {
    /// The SSE `type`.
    pub(crate) const fn kind(&self) -> &'static str {
        match self {
            Self::Starting => "meeting.starting",
            Self::Started(_) => "meeting.started",
            Self::Stopping(_) => "meeting.stopping",
            Self::Transcribing(_) => "meeting.transcribing",
            Self::Finished(_) => "meeting.finished",
            Self::Discarded(_) => "meeting.discarded",
            Self::Failed(_) => "meeting.failed",
        }
    }

    pub(crate) fn id(&self) -> Option<&str> {
        match self {
            Self::Starting => None,
            Self::Started(id) | Self::Finished(id) | Self::Discarded(id) => Some(id),
            Self::Stopping(id) | Self::Transcribing(id) | Self::Failed(id) => id.as_deref(),
        }
    }

    /// The event's JSON: its type and, when known, its id; nothing else.
    pub(crate) fn json(&self) -> serde_json::Value {
        let mut json = serde_json::json!({ "type": self.kind() });
        if let Some(id) = self.id() {
            json["id"] = id.into();
        }
        json
    }

    const fn lifecycle(&self) -> bool {
        !matches!(self, Self::Finished(_))
    }
}

/// The lifecycle event a recorder event makes, read against the mirrored
/// state from before it. `Finished` is left to the finishing paths, which
/// publish once the transcript is written; a failure with nothing recording
/// (meeting detection stopping) is not a meeting's.
pub(crate) fn lifecycle(
    before: &MeetingMenuState,
    event: &ControllerEvent,
) -> Option<MeetingEvent> {
    let id = || before.meeting_id().map(str::to_owned);
    Some(match event {
        ControllerEvent::Starting(_) => MeetingEvent::Starting,
        ControllerEvent::RecordingStarted { id, .. } => MeetingEvent::Started(id.clone()),
        ControllerEvent::Stopping => match before {
            MeetingMenuState::Starting { stopping: false }
            | MeetingMenuState::Recording {
                stopping: false, ..
            } => MeetingEvent::Stopping(id()),
            _ => return None,
        },
        ControllerEvent::Transcribing => MeetingEvent::Transcribing(id()),
        ControllerEvent::Discarded(id) => MeetingEvent::Discarded(id.clone()),
        ControllerEvent::Failed { .. } if *before != MeetingMenuState::Idle => {
            MeetingEvent::Failed(id())
        }
        _ => return None,
    })
}

/// Publishes the lifecycle event `event` makes, while Labs › Meeting events
/// for other apps is on. Call before the mirror moves past `before`.
pub(crate) fn follow(before: &MeetingMenuState, event: &ControllerEvent) {
    if !crate::labs::meeting_lifecycle_events() {
        return;
    }
    if let Some(event) = lifecycle(before, event) {
        HUB.send(event);
    }
}

/// The one subscriber slot, and whether it asked for lifecycle events.
pub(crate) struct Hub {
    subscriber: Mutex<Option<(SyncSender<MeetingEvent>, bool)>>,
}

static HUB: Hub = Hub::new();

/// The process's hub, which the meeting recorder publishes to.
pub(crate) fn global() -> &'static Hub {
    &HUB
}

/// Publishes a finished meeting.
pub(crate) fn publish(id: &str) {
    HUB.publish(id);
}

impl Hub {
    pub(crate) const fn new() -> Self {
        Self {
            subscriber: Mutex::new(None),
        }
    }

    /// Takes the one subscriber slot; `None` while another subscriber holds
    /// it. Without `lifecycle`, only finished meetings arrive.
    pub(crate) fn subscribe(&'static self, lifecycle: bool) -> Option<Subscription> {
        let mut slot = self
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if slot.is_some() {
            return None;
        }
        let (sender, receiver) = mpsc::sync_channel(BACKLOG);
        *slot = Some((sender, lifecycle));
        Some(Subscription {
            hub: self,
            receiver,
        })
    }

    /// Hands a finished meeting's `id` to the subscriber, if someone listens.
    pub(crate) fn publish(&self, id: &str) {
        self.send(MeetingEvent::Finished(id.to_owned()));
    }

    /// Hands `event` to the subscriber, if someone listens for its kind.
    pub(crate) fn send(&self, event: MeetingEvent) {
        let mut slot = self
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let Some((sender, lifecycle)) = slot.as_ref() else {
            return;
        };
        if event.lifecycle() && !lifecycle {
            return;
        }
        let kind = event.kind();
        let meeting = event.id().unwrap_or_default().to_owned();
        match sender.try_send(event) {
            Ok(()) => tracing::info!(meeting, kind, "sent meeting event"),
            Err(TrySendError::Full(_)) => {
                tracing::warn!(meeting, kind, "meeting event dropped: subscriber is behind");
            }
            Err(TrySendError::Disconnected(_)) => *slot = None,
        }
    }
}

/// The subscriber's end; dropping it frees the slot.
pub(crate) struct Subscription {
    hub: &'static Hub,
    receiver: Receiver<MeetingEvent>,
}

impl Subscription {
    /// The next event, waiting at most `timeout`.
    pub(crate) fn next(&self, timeout: Duration) -> Result<MeetingEvent, RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        *self
            .hub
            .subscriber
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_meeting_reaches_the_one_subscriber_as_its_id() {
        static TEST_HUB: Hub = Hub::new();
        let subscription = TEST_HUB.subscribe(false).unwrap();
        assert!(
            TEST_HUB.subscribe(true).is_none(),
            "one subscriber at a time"
        );
        TEST_HUB.publish("1700000000000-42");
        assert_eq!(
            subscription.next(Duration::from_secs(1)).unwrap(),
            MeetingEvent::Finished("1700000000000-42".into())
        );
        assert_eq!(
            subscription.next(Duration::from_millis(10)),
            Err(RecvTimeoutError::Timeout),
            "published once"
        );
        drop(subscription);
        assert!(
            TEST_HUB.subscribe(false).is_some(),
            "dropping frees the slot"
        );
    }

    #[test]
    fn nothing_is_kept_before_anyone_subscribes() {
        static TEST_HUB: Hub = Hub::new();
        TEST_HUB.publish("before-anyone-listened");
        let subscription = TEST_HUB.subscribe(true).unwrap();
        assert_eq!(
            subscription.next(Duration::from_millis(10)),
            Err(RecvTimeoutError::Timeout)
        );
    }

    #[test]
    fn lifecycle_events_reach_only_a_subscriber_that_asked_for_them() {
        static TEST_HUB: Hub = Hub::new();
        let finished_only = TEST_HUB.subscribe(false).unwrap();
        TEST_HUB.send(MeetingEvent::Started("1700000000000-42".into()));
        TEST_HUB.publish("1700000000000-42");
        assert_eq!(
            finished_only.next(Duration::from_secs(1)).unwrap(),
            MeetingEvent::Finished("1700000000000-42".into()),
            "the start never reached it"
        );
        drop(finished_only);

        let everything = TEST_HUB.subscribe(true).unwrap();
        TEST_HUB.send(MeetingEvent::Started("1700000000000-42".into()));
        assert_eq!(
            everything.next(Duration::from_secs(1)).unwrap().json(),
            serde_json::json!({ "type": "meeting.started", "id": "1700000000000-42" })
        );
    }

    #[test]
    fn a_recording_walks_through_its_lifecycle_naming_only_its_id() {
        use std::time::Instant;
        let id = "1700000000000-42".to_owned();
        let recording = |stopping| MeetingMenuState::Recording {
            started: Instant::now(),
            started_at_ms: 1_700_000_000_000,
            id: id.clone(),
            title: "Design sync".into(),
            chapters: Vec::new(),
            warning: None,
            stopping,
        };
        let steps = [
            (
                MeetingMenuState::Idle,
                ControllerEvent::Starting(None),
                Some(MeetingEvent::Starting),
            ),
            (
                MeetingMenuState::Starting { stopping: false },
                ControllerEvent::RecordingStarted {
                    id: id.clone(),
                    title: "Design sync".into(),
                    automatic: false,
                    app: "Zoom".into(),
                    application: None,
                },
                Some(MeetingEvent::Started(id.clone())),
            ),
            (
                recording(false),
                ControllerEvent::Stopping,
                Some(MeetingEvent::Stopping(Some(id.clone()))),
            ),
            // A stop asked again while one is under way says nothing new.
            (recording(true), ControllerEvent::Stopping, None),
            (
                recording(true),
                ControllerEvent::Transcribing,
                Some(MeetingEvent::Transcribing(Some(id.clone()))),
            ),
            (
                MeetingMenuState::Transcribing {
                    id: Some(id.clone()),
                },
                ControllerEvent::Discarded(id.clone()),
                Some(MeetingEvent::Discarded(id.clone())),
            ),
            (
                MeetingMenuState::Transcribing {
                    id: Some(id.clone()),
                },
                ControllerEvent::Failed {
                    title: "Design sync".into(),
                    error: "/private/path".into(),
                },
                Some(MeetingEvent::Failed(Some(id.clone()))),
            ),
            (
                MeetingMenuState::Starting { stopping: false },
                ControllerEvent::Failed {
                    title: "Design sync".into(),
                    error: "no microphone".into(),
                },
                Some(MeetingEvent::Failed(None)),
            ),
            // Detection stopping with nothing recording is not a meeting's.
            (
                MeetingMenuState::Idle,
                ControllerEvent::Failed {
                    title: "Meeting detection stopped".into(),
                    error: "boom".into(),
                },
                None,
            ),
        ];
        for (index, (before, event, expected)) in steps.into_iter().enumerate() {
            let made = lifecycle(&before, &event);
            assert_eq!(made, expected, "step {index}");
            if let Some(made) = made {
                let json = made.json();
                let keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
                assert!(
                    keys.iter().all(|key| key == "type" || key == "id"),
                    "step {index}: {json}"
                );
            }
        }
        assert_eq!(
            MeetingEvent::Starting.json(),
            serde_json::json!({ "type": "meeting.starting" })
        );
    }
}
