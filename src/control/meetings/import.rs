//! `hex meetings import` (Labs › Import audio from the command line): what
//! the running Hex checks before an import reaches the recorder, so a
//! refused command answers with an exit code instead of opening the
//! Meetings window with an error.

use std::sync::Arc;

use crate::control::ControlReply;
use crate::meeting::MeetingRequest;
use crate::meeting::import_request::{ImportClaim, ImportRequest, is_supported, unused_meeting_id};
use crate::meeting::watcher::MeetingMenuState;

/// What turns `hex meetings import` away before it reaches the recorder.
#[derive(Clone, Debug)]
pub(crate) struct ImportGates {
    /// Labs › Import audio from the command line.
    pub(crate) lab: bool,
    pub(crate) meetings: bool,
    /// The selected speech model is valid and installed, or why not.
    pub(crate) model: Result<(), String>,
}

impl ImportGates {
    /// The gates as the running Hex reads them now.
    pub(crate) fn current() -> Self {
        Self {
            lab: crate::labs::meeting_import_cli(),
            meetings: crate::app_settings::meetings_enabled(),
            model: selected_model_installed(),
        }
    }
}

/// The check the import itself makes first: a model it can't run would
/// fail on the worker, after the command already answered.
fn selected_model_installed() -> Result<(), String> {
    let (_, selection) = crate::app_settings::transcription_selection();
    let model =
        crate::transcription::models::validate(&selection).map_err(|error| format!("{error:#}"))?;
    if crate::transcription::models::is_installed(&model, &selection.language) {
        Ok(())
    } else {
        Err(format!(
            "{} is not installed; install it in Hex or with `hex model install`",
            model.name
        ))
    }
}

/// The recorder request `hex meetings import` sends, with the reply naming
/// the new meeting's id, or the refusal.
///
/// `claim` is the one-import-at-a-time claim the caller just tried to take
/// (`None` when another import holds it); the request carries it to the
/// recorder's worker, and dropping it anywhere on the way releases it.
/// `now_ms` names the meeting, as a recording's id does, moving past any id
/// `taken` reports.
pub(crate) fn plan_import(
    state: &MeetingMenuState,
    gates: ImportGates,
    request: ImportRequest,
    now_ms: u64,
    claim: Option<ImportClaim>,
    taken: impl Fn(&str) -> bool,
) -> Result<(MeetingRequest, ControlReply), ControlReply> {
    if !gates.lab {
        return Err(ControlReply::error(
            "disabled",
            "turn on Labs › Import audio from the command line first",
        ));
    }
    if !gates.meetings {
        return Err(ControlReply::error(
            "feature-off",
            crate::app_settings::meetings_off_reason(),
        ));
    }
    match state {
        MeetingMenuState::Idle => {}
        MeetingMenuState::Transcribing { .. } => {
            return Err(ControlReply::error(
                "busy",
                "the last meeting is still transcribing; try again when it finishes",
            ));
        }
        MeetingMenuState::Starting { .. } | MeetingMenuState::Recording { .. } => {
            return Err(ControlReply::error(
                "busy",
                "stop the meeting recording before importing audio",
            ));
        }
    }
    let Some(claim) = claim else {
        return Err(ControlReply::error(
            "busy",
            "an audio import is already running; try again when it finishes",
        ));
    };
    if let Err(message) = gates.model {
        return Err(ControlReply::error("not-installed", message));
    }
    let path = &request.path;
    if !path.is_absolute() {
        return Err(ControlReply::error(
            "invalid-value",
            format!("{} is not an absolute path", path.display()),
        ));
    }
    if !path.is_file() {
        return Err(ControlReply::error(
            "not-found",
            format!("there is no file at {}", path.display()),
        ));
    }
    if !is_supported(path) {
        return Err(ControlReply::error(
            "invalid-value",
            format!(
                "{} is not a supported audio file; use a WAV, M4A, MP3, AIFF, or CAF file",
                path.display()
            ),
        ));
    }
    if request
        .started_at_ms
        .is_some_and(|started| started > now_ms)
    {
        return Err(ControlReply::error(
            "invalid-value",
            "the start time is in the future",
        ));
    }
    let id = unused_meeting_id(now_ms, taken);
    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let message = format!(
        "Importing {file}; Meetings shows it once it is transcribed, and `hex meetings show {id}` reads it"
    );
    let request = ImportRequest {
        id: Some(id.clone()),
        claim: Some(Arc::new(claim)),
        ..request
    };
    Ok((
        MeetingRequest::Import(request),
        ControlReply::done_with_id(message, id),
    ))
}

/// Whether a meeting folder named `id` already exists.
pub(crate) fn meeting_exists(id: &str) -> bool {
    crate::meeting::root().is_ok_and(|root| root.join(id).exists())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn recording() -> MeetingMenuState {
        MeetingMenuState::Recording {
            started: Instant::now(),
            started_at_ms: 1_700_000_000_000,
            id: "1700000000000".into(),
            title: "Design sync".into(),
            chapters: Vec::new(),
            warning: None,
            stopping: false,
        }
    }

    fn code(reply: &ControlReply) -> &str {
        match reply {
            ControlReply::Error { code, .. } => code,
            ControlReply::Done { changed: false, .. } => "unchanged",
            _ => "changed",
        }
    }

    /// A fresh scratch folder holding the test's audio file.
    fn import_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("hex-control-import-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn gates() -> ImportGates {
        ImportGates {
            lab: true,
            meetings: true,
            model: Ok(()),
        }
    }

    fn request(path: PathBuf) -> ImportRequest {
        ImportRequest {
            title: Some("Weekly standup".into()),
            started_at_ms: Some(1_700_000_000_000),
            ..ImportRequest::file(path)
        }
    }

    fn claim() -> Option<ImportClaim> {
        Some(ImportClaim::detached())
    }

    #[test]
    fn an_import_names_its_meeting_and_keeps_the_title_start_and_claim() {
        let dir = import_dir("accepted");
        let file = dir.join("standup.m4a");
        std::fs::write(&file, b"audio").unwrap();
        let now = 1_790_000_000_000;
        let first = crate::meeting::import_request::new_meeting_id(now);
        // The id a meeting already has is never reused.
        let (planned, reply) = plan_import(
            &MeetingMenuState::Idle,
            gates(),
            request(file.clone()),
            now,
            claim(),
            |id| id == first,
        )
        .unwrap();
        let expected_id = crate::meeting::import_request::new_meeting_id(now + 1);
        let MeetingRequest::Import(planned) = planned else {
            panic!("an import must ask the recorder to import");
        };
        assert_eq!(planned.path, file);
        assert_eq!(planned.id.as_deref(), Some(expected_id.as_str()));
        assert_eq!(planned.title.as_deref(), Some("Weekly standup"));
        assert_eq!(planned.started_at_ms, Some(1_700_000_000_000));
        assert!(planned.claim.is_some(), "the claim travels to the worker");
        let ControlReply::Done { id, changed, .. } = reply else {
            panic!("an import under way answers done");
        };
        assert!(changed);
        assert_eq!(id, Some(expected_id));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_import_is_refused_before_it_reaches_the_recorder() {
        let dir = import_dir("refused");
        let file = dir.join("standup.m4a");
        std::fs::write(&file, b"audio").unwrap();
        let text = dir.join("notes.txt");
        std::fs::write(&text, b"text").unwrap();
        let now = 1_790_000_000_000;
        let refused = |state: &MeetingMenuState,
                       gates: ImportGates,
                       request: ImportRequest,
                       claim: Option<ImportClaim>| {
            let reply = plan_import(state, gates, request, now, claim, |_| false)
                .expect_err("this import must be refused");
            code(&reply).to_owned()
        };
        let idle = MeetingMenuState::Idle;
        let lab_off = ImportGates {
            lab: false,
            ..gates()
        };
        assert_eq!(
            refused(&idle, lab_off, request(file.clone()), claim()),
            "disabled"
        );
        let meetings_off = ImportGates {
            meetings: false,
            ..gates()
        };
        assert_eq!(
            refused(&idle, meetings_off, request(file.clone()), claim()),
            "feature-off"
        );
        assert_eq!(
            refused(&recording(), gates(), request(file.clone()), claim()),
            "busy"
        );
        assert_eq!(
            refused(
                &MeetingMenuState::Transcribing { id: None },
                gates(),
                request(file.clone()),
                claim()
            ),
            "busy"
        );
        // Another import holds the claim.
        assert_eq!(refused(&idle, gates(), request(file.clone()), None), "busy");
        let no_model = ImportGates {
            model: Err("Parakeet is not installed".into()),
            ..gates()
        };
        assert_eq!(
            refused(&idle, no_model, request(file.clone()), claim()),
            "not-installed"
        );
        assert_eq!(
            refused(&idle, gates(), request(dir.join("missing.m4a")), claim()),
            "not-found"
        );
        assert_eq!(
            refused(&idle, gates(), request(text), claim()),
            "invalid-value"
        );
        assert_eq!(
            refused(&idle, gates(), request("standup.m4a".into()), claim()),
            "invalid-value"
        );
        let future = ImportRequest {
            started_at_ms: Some(now + 60_000),
            ..request(file)
        };
        assert_eq!(refused(&idle, gates(), future, claim()), "invalid-value");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
