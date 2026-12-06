//! `GET /meetings/active/levels` (Labs › Meeting status in the API): one
//! snapshot of the recording meeting's microphone and system levels, from the
//! same readings the recording pill draws. Read-only: no audio, no text, and
//! nothing opens a stream. Off, the route doesn't exist (`404 not_found`);
//! with no recording it answers `404 not-recording`.

use serde_json::{Value, json};

use super::{HttpRequest, HttpResponse, RequestAction};
use crate::meeting::watcher::MeetingMenuState;
use crate::meeting::{TrackActivity, TrackWarning};

pub(super) const PATH: &str = "/meetings/active/levels";

/// What the route reports about the recording under way.
#[derive(Clone, Debug)]
pub(super) struct Recording {
    pub(super) id: String,
    pub(super) stopping: bool,
    pub(super) muted: bool,
    pub(super) warning: Option<TrackWarning>,
    /// Microphone, then system.
    pub(super) tracks: [TrackActivity; 2],
}

pub(super) fn action(request: &HttpRequest) -> RequestAction {
    let get = request.method == "GET";
    let enabled = crate::labs::meeting_api_status();
    let recording = (get && enabled)
        .then(|| current(crate::meeting::active::state()))
        .flatten();
    RequestAction::Respond(respond(get, enabled, recording))
}

fn current(state: MeetingMenuState) -> Option<Recording> {
    let MeetingMenuState::Recording {
        id,
        warning,
        stopping,
        ..
    } = state
    else {
        return None;
    };
    Some(Recording {
        id,
        stopping,
        muted: crate::meeting::microphone_muted(),
        warning,
        tracks: crate::meeting::track_activity(),
    })
}

fn respond(get: bool, enabled: bool, recording: Option<Recording>) -> HttpResponse {
    if !get || !enabled {
        return HttpResponse::code(404, "not_found");
    }
    let Some(recording) = recording else {
        return HttpResponse::code(404, "not-recording");
    };
    let [microphone, system] = recording.tracks;
    let mut microphone = track(microphone);
    microphone["muted"] = json!(recording.muted);
    microphone["warning"] = json!(recording.warning);
    HttpResponse::json(
        200,
        &json!({
            "id": recording.id,
            "stopping": recording.stopping,
            "microphone": microphone,
            "system": track(system),
        }),
    )
}

fn track(activity: TrackActivity) -> Value {
    json!({
        "rms": activity.rms,
        "levelAgeMs": activity.level_age_ms,
        "soundAgeMs": activity.sound_age_ms,
        "stale": activity.stale,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(response: &HttpResponse) -> Value {
        serde_json::from_slice(&response.body).unwrap()
    }

    fn recording() -> Recording {
        Recording {
            id: "1700000000000-42".into(),
            stopping: false,
            muted: true,
            warning: Some(TrackWarning::DigitalSilence),
            tracks: [
                TrackActivity {
                    rms: 0.0,
                    level_age_ms: Some(12),
                    sound_age_ms: Some(40_000),
                    stale: false,
                },
                TrackActivity {
                    rms: 0.25,
                    level_age_ms: Some(8),
                    sound_age_ms: Some(8),
                    stale: false,
                },
            ],
        }
    }

    #[test]
    fn the_route_exists_only_with_the_lab_on_and_get() {
        for (get, enabled) in [(true, false), (false, true)] {
            let response = respond(get, enabled, Some(recording()));
            assert_eq!(response.status, 404);
            assert_eq!(body(&response), json!({ "code": "not_found" }));
        }
        let idle = respond(true, true, None);
        assert_eq!(idle.status, 404);
        assert_eq!(body(&idle), json!({ "code": "not-recording" }));
    }

    #[test]
    fn a_recording_reports_each_source_and_the_microphone_state() {
        let response = respond(true, true, Some(recording()));
        assert_eq!(response.status, 200);
        assert_eq!(
            body(&response),
            json!({
                "id": "1700000000000-42",
                "stopping": false,
                "microphone": {
                    "rms": 0.0, "levelAgeMs": 12, "soundAgeMs": 40_000, "stale": false,
                    "muted": true, "warning": "digital_silence",
                },
                "system": { "rms": 0.25, "levelAgeMs": 8, "soundAgeMs": 8, "stale": false },
            })
        );
    }
}
