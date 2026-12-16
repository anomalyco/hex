//! Labs › OpenCode Console's secondary annotations switch: full Annotate
//! screen captures use the chosen OpenCode Console model and send annotated
//! frames with the audio.

use rune::{El, col, text};

use super::super::Ui;
use super::super::controls::{self, DESCRIPTION, Paint};
use crate::desktop::i18n::tr;

const KEY: &str = "console-annotations";
const NOTE_KEY: &str = "console-annotations-note";

pub(super) fn body(ui: &Ui, p: Paint) -> El {
    let locked = crate::policy::Policy::current().locks(crate::policy::Lock::Annotate);
    let description = tr(
        "Transcribe annotated screen recordings with a signed-in Console model and send your annotated frames with the audio",
    );
    let row = if locked {
        controls::setting_row(
            p,
            KEY,
            tr("OpenCode Console annotations"),
            Some(description),
            controls::disabled_row_switch(p),
        )
        .role("switch")
        .checked(false)
        .disabled(true)
    } else {
        controls::toggle_row(
            p,
            KEY,
            tr("OpenCode Console annotations"),
            Some(description),
            ui.settings.labs.annotate_console,
            |ui: &mut Ui| {
                ui.update(|settings| {
                    settings.labs.annotate_console = !settings.labs.annotate_console;
                });
            },
        )
    };
    let mut body = col().key("console-annotations-extra").gap(4.0).child(row);
    if locked {
        body = body.child(
            text(super::super::managed_note())
                .key(NOTE_KEY)
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );
    }
    body
}
