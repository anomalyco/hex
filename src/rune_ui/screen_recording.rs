//! macOS Screen Recording registration and permission row.

use rune::El;

use crate::capture_host::ScreenAccess;
use crate::desktop::i18n::tr;
use crate::desktop::onboarding::{PermissionAction, PermissionKind};
use crate::rune_ui::Ui;
use crate::rune_ui::controls::{self, ButtonKind, Paint};
use crate::rune_ui::lists::{PermissionControl, permission_control};
use crate::rune_ui::platform::PlatformRequest;

/// Turning a Screen Recording-backed lab on asks macOS to register Hex for
/// Screen Recording at most once per process. It does not open the guide by
/// itself: the state row below offers Allow, Fix it, or Restart Hex, and the
/// watched read that draws it sees a grant made in System Settings within
/// seconds.
pub(super) fn request() {
    if crate::capture_host::screen_access_watched() != ScreenAccess::Off {
        return;
    }
    // macOS can show its prompt from inside the request, so it never runs on
    // the UI thread. `quiet::request_screen_recording` binds it to once per
    // process; a thread that fails to start asks nothing.
    if std::thread::Builder::new()
        .name("hex-screen-request".into())
        .spawn(crate::screenshots::quiet::request_screen_recording)
        .is_err()
    {
        tracing::warn!("could not ask macOS to register Screen Recording");
    }
    // A grant made since the last read shows on the next one.
    crate::capture_host::invalidate_screen_access();
}

/// The Screen Recording state for a lab switch, through the same watched read,
/// permission control, and native guide as the rest of Settings. Off offers
/// Allow (Fix it for a stale TCC entry), a grant that needs a restart offers
/// Restart Hex, and Allowed draws nothing. The switch stays on either way; a
/// capture without the grant is skipped instead of attaching something else.
pub(super) fn row(ui: &Ui, p: Paint, key: &str) -> Option<El> {
    row_with_kind(ui, p, key, ButtonKind::Secondary)
}

/// Like [`row`], styled with `kind` for the primary action (`Allow` or
/// `Restart Hex`).
pub(in crate::rune_ui) fn row_with_kind(
    ui: &Ui,
    p: Paint,
    key: &str,
    kind: ButtonKind,
) -> Option<El> {
    let permission = PermissionKind::ScreenRecording;
    let (description, control, action) = match crate::capture_host::screen_access_watched() {
        ScreenAccess::Allowed => return None,
        ScreenAccess::NeedsRestart => (
            tr("Turns on when Hex restarts"),
            PermissionControl::Restart,
            PermissionAction::Restart,
        ),
        ScreenAccess::Off => {
            let stale = ui.platform.stale(permission);
            (
                if stale {
                    tr("An older Hex entry can keep this off")
                } else {
                    tr("Hex can't see your screen yet")
                },
                ui.platform.control_for(permission, false),
                if stale {
                    PermissionAction::ResetAndPrompt(permission)
                } else {
                    PermissionAction::ShowGuide(permission)
                },
            )
        }
    };
    Some(controls::setting_row(
        p,
        key,
        tr("Screen Recording"),
        Some(description),
        permission_control(
            p,
            &format!("{key}-allow"),
            control,
            kind,
            move |ui: &mut Ui| ui.ask(PlatformRequest::Permission(action)),
        ),
    ))
}
