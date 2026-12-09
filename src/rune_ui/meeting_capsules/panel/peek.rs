//! The open recording's link to its meeting in Hex.
use super::*;

/// The plain link and the gap above it.
pub(in crate::rune_ui::meeting_capsules) const LINK_FOOT: f32 = ROW_GAP + ROW_HEIGHT;
const ROW: usize = stage::ACTIONS - 1;

pub(super) fn height(_: &Capsule) -> f32 {
    LINK_FOOT
}

pub(super) fn foot(p: Paint, capsule: &Capsule, shown: &Recording) -> El {
    let presence = capsule.action_presence(ROW).opacity;
    let link = row()
        .key("open-live")
        .px(ROW_PX)
        .gap(6.0)
        .radius(ROW_RADIUS)
        .role("link")
        .label(tr_fill("Open {} in Hex", &shown.title))
        .cursor(Cursor::Pointer)
        .focus_ring(2., -2., p.k.c.border_focus)
        // The surface steps the foot's presence; nothing eases it twice.
        .transition(Transition::none())
        .hover(p.k.c.hover)
        .hover_group();
    // An action row like the copies above it: its glyph on the icon
    // spine and its words on the label rail.
    let label = text(tr("Open in Hex").to_owned())
        .key("label")
        .font(p.k.ty.ui)
        .color(p.muted())
        .truncate()
        .a11y_hidden();
    let glyph = icon(&icons::OUTLINE_SQUARE_ARROW, 16.0)
        .key("glyph")
        .color(p.muted())
        .a11y_hidden();
    let link = link
        .h(ROW_HEIGHT)
        .gap(8.0)
        .center_y()
        .child(glyph)
        .child(label);
    pressed(link, |c, _| {
        if let (Some(open), State::Recording { recording, .. }) = (&c.open_meeting, &c.state) {
            open(recording.id.clone());
        }
    })
    .opacity(presence)
}
