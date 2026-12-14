//! What settings search leaves on a row: the id its coverage test finds
//! every settings row by, and the shade on the row a result opened.

use rune::{El, SpringPair, Transition, el};

use super::Paint;

/// The shade behind a row settings search opened: it shows at once, then
/// fades as it leaves.
pub(super) fn landing_shade(p: Paint) -> El {
    let mut fade = Transition::opacity().springs(SpringPair::new(
        rune::Spring::new(0.15, 0.0),
        rune::Spring::new(0.6, 0.0),
    ));
    fade.insertion.opacity = 1.0;
    el().key("landing")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .radius(p.k.radius.md)
        .fill(p.selection())
        .a11y_hidden()
        .transition(fade)
}

/// The test id of every [`super::copy_row`], which settings search must index.
pub(in crate::rune_ui) const SETTING_ROW: &str = "setting-row";
