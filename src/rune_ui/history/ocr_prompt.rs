//! The History detail's optional local OCR prompt.

use rune::{El, col, text};

use crate::desktop::i18n::tr;
use crate::rune_ui::controls::Paint;
use crate::rune_ui::lists::section_label;

pub(super) fn section(p: Paint, prompt: &str) -> El {
    col()
        .key("ocr-prompt")
        .gap(6.0)
        .child(section_label(p, "label", tr("OCR prompt")))
        .child(
            text(prompt.to_owned())
                .key("value")
                .font(p.k.ty.body)
                .color(p.muted())
                .wrap(),
        )
}
