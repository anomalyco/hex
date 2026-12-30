//! Canonical top-to-bottom annotation order shared by preview, export and
//! hit-testing. Marks keep creation order in `Editor::marks`; the live text
//! field replaces its edited mark in place and the active draft sits on top.

use super::Editor;
use super::image_layer;
use super::marks::{Mark, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StackItem {
    Mark { index: usize },
    Typing { index: Option<usize> },
    Draft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LayerKind {
    Vector,
    Highlight,
    Image,
    Spotlight,
    Redact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hit {
    Ink(usize),
    Image { index: usize, id: u64 },
}

pub(super) fn layer_kind(mark: &Mark) -> LayerKind {
    match mark {
        Mark::Image(_) => LayerKind::Image,
        Mark::Ink(ink) => match ink.tool {
            Tool::Highlight => LayerKind::Highlight,
            Tool::Spotlight => LayerKind::Spotlight,
            Tool::Redact => LayerKind::Redact,
            Tool::Pen
            | Tool::Line
            | Tool::Arrow
            | Tool::Box
            | Tool::Text
            | Tool::Step
            | Tool::Select
            | Tool::Crop => LayerKind::Vector,
        },
    }
}

pub(super) fn build(s: &Editor) -> Vec<StackItem> {
    let mut items = Vec::with_capacity(s.marks.len() + 2);
    let editing = s.writing.editing_index();
    let mut typing_emitted = false;
    for (index, mark) in s.marks.iter().enumerate() {
        let editing_here = s.typing.is_some()
            && editing == Some(index)
            && matches!(mark, Mark::Ink(ink) if ink.tool == Tool::Text);
        if editing_here {
            items.push(StackItem::Typing { index: Some(index) });
            typing_emitted = true;
        } else {
            items.push(StackItem::Mark { index });
        }
    }
    if s.typing.is_some() && !typing_emitted {
        items.push(StackItem::Typing { index: None });
    }
    if s.draft.is_some() {
        items.push(StackItem::Draft);
    }
    items
}

pub(super) fn build_marks(marks: &[Mark]) -> Vec<StackItem> {
    (0..marks.len())
        .map(|index| StackItem::Mark { index })
        .collect()
}

pub(super) fn hit(s: &Editor, at: [f32; 2], scale: f32) -> Option<Hit> {
    for item in build(s).into_iter().rev() {
        let StackItem::Mark { index } = item else {
            continue;
        };
        let Some(mark) = s.marks.get(index) else {
            continue;
        };
        match mark {
            Mark::Ink(ink)
                if !matches!(ink.tool, Tool::Select | Tool::Crop) && ink.hit(at, scale) =>
            {
                return Some(Hit::Ink(index));
            }
            Mark::Image(img) if image_layer::hit_body(img.rect, at) => {
                return Some(Hit::Image { index, id: img.id });
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::rune_ui::screenshot_thumbnail::editor::image_layer::ImageMark;
    use crate::rune_ui::screenshot_thumbnail::editor::marks::Ink;
    use crate::rune_ui::screenshot_thumbnail::editor::style::Style;

    fn editor_with(marks: Vec<Mark>) -> Editor {
        let mut editor = Editor::default();
        editor.marks = marks;
        editor
    }

    fn ink(tool: Tool, points: &[[f32; 2]]) -> Mark {
        let style = if tool == Tool::Text {
            Style::text()
        } else {
            Style::default()
        };
        let mut mark = Ink::new(tool, points[0], style);
        mark.points = points.to_vec();
        if tool == Tool::Text {
            mark.text = "Hello".into();
        }
        Mark::Ink(mark)
    }

    fn image(id: u64, rect: [f32; 4]) -> Mark {
        let rgba = Arc::new(vec![255u8; 4]);
        let image = rune::ImageCache::new(Arc::new(|| {})).rgba(1, 1, vec![255u8; 4]);
        image.wait().unwrap();
        Mark::Image(ImageMark {
            id,
            rect,
            rgba,
            source_size: [1, 1],
            image,
        })
    }

    fn typing_at(editor: &mut Editor, index: Option<usize>) {
        editor.typing = Some(([20.0, 20.0], String::new()));
        editor.writing.index = index;
    }

    #[test]
    fn layer_kind_separates_effects_images_and_vector_ink() {
        assert_eq!(
            layer_kind(&image(1, [0.0, 0.0, 10.0, 10.0])),
            LayerKind::Image
        );
        assert_eq!(
            layer_kind(&ink(Tool::Highlight, &[[0.0, 0.0], [10.0, 10.0]])),
            LayerKind::Highlight
        );
        assert_eq!(
            layer_kind(&ink(Tool::Spotlight, &[[0.0, 0.0], [10.0, 10.0]])),
            LayerKind::Spotlight
        );
        assert_eq!(
            layer_kind(&ink(Tool::Redact, &[[0.0, 0.0], [10.0, 10.0]])),
            LayerKind::Redact
        );
        for tool in [
            Tool::Pen,
            Tool::Line,
            Tool::Arrow,
            Tool::Box,
            Tool::Text,
            Tool::Select,
            Tool::Crop,
        ] {
            assert_eq!(
                layer_kind(&ink(tool, &[[0.0, 0.0], [10.0, 10.0]])),
                LayerKind::Vector,
                "{tool:?}"
            );
        }
    }

    #[test]
    fn build_keeps_creation_order_and_replaces_edited_text_in_place() {
        let marks = vec![
            ink(Tool::Pen, &[[0.0, 0.0], [10.0, 10.0]]),
            ink(Tool::Text, &[[20.0, 20.0], [20.0, 20.0]]),
            ink(Tool::Redact, &[[0.0, 0.0], [100.0, 100.0]]),
        ];
        let mut editor = editor_with(marks.clone());
        assert_eq!(
            build(&editor),
            vec![
                StackItem::Mark { index: 0 },
                StackItem::Mark { index: 1 },
                StackItem::Mark { index: 2 },
            ]
        );
        assert_eq!(build_marks(&marks), build(&editor));

        typing_at(&mut editor, Some(1));
        assert_eq!(
            build(&editor),
            vec![
                StackItem::Mark { index: 0 },
                StackItem::Typing { index: Some(1) },
                StackItem::Mark { index: 2 },
            ]
        );
    }

    #[test]
    fn new_text_and_draft_sit_on_top() {
        let marks = vec![
            ink(Tool::Pen, &[[0.0, 0.0], [10.0, 10.0]]),
            ink(Tool::Redact, &[[0.0, 0.0], [100.0, 100.0]]),
        ];
        let mut editor = editor_with(marks);
        typing_at(&mut editor, None);
        assert_eq!(
            build(&editor),
            vec![
                StackItem::Mark { index: 0 },
                StackItem::Mark { index: 1 },
                StackItem::Typing { index: None },
            ]
        );

        editor.draft = Some(ink(Tool::Box, &[[0.0, 0.0], [10.0, 10.0]]));
        assert_eq!(
            build(&editor),
            vec![
                StackItem::Mark { index: 0 },
                StackItem::Mark { index: 1 },
                StackItem::Typing { index: None },
                StackItem::Draft,
            ]
        );

        // A stale editing index that cannot replace a text mark still puts the
        // live field on top rather than dropping it.
        editor.typing = Some(([20.0, 20.0], String::new()));
        editor.writing.index = Some(0);
        assert_eq!(
            build(&editor),
            vec![
                StackItem::Mark { index: 0 },
                StackItem::Mark { index: 1 },
                StackItem::Typing { index: None },
                StackItem::Draft,
            ]
        );
    }

    #[test]
    fn hit_walks_the_stack_top_to_bottom() {
        let box_ink = ink(Tool::Box, &[[0.0, 0.0], [100.0, 100.0]]);
        let mut editor = editor_with(vec![box_ink.clone(), image(7, [10.0, 10.0, 80.0, 80.0])]);
        assert_eq!(
            hit(&editor, [50.0, 50.0], 1.0),
            Some(Hit::Image { index: 1, id: 7 }),
            "image over ink wins"
        );
        assert_eq!(
            hit(&editor, [5.0, 5.0], 1.0),
            Some(Hit::Ink(0)),
            "ink left uncovered by the image is reachable"
        );

        editor.marks = vec![image(7, [10.0, 10.0, 80.0, 80.0]), box_ink];
        assert_eq!(
            hit(&editor, [50.0, 50.0], 1.0),
            Some(Hit::Ink(1)),
            "ink over image wins"
        );
    }

    #[test]
    fn hit_skips_live_typing_and_hits_text_over_redaction() {
        let mut editor = editor_with(vec![
            ink(Tool::Redact, &[[0.0, 0.0], [200.0, 100.0]]),
            ink(Tool::Text, &[[20.0, 20.0], [20.0, 20.0]]),
        ]);
        assert_eq!(
            hit(&editor, [30.0, 30.0], 1.0),
            Some(Hit::Ink(1)),
            "text over redaction wins"
        );

        typing_at(&mut editor, Some(1));
        assert_eq!(
            hit(&editor, [30.0, 30.0], 1.0),
            Some(Hit::Ink(0)),
            "typing is not an ink hit target"
        );

        editor.marks = vec![
            ink(Tool::Select, &[[0.0, 0.0], [100.0, 100.0]]),
            ink(Tool::Crop, &[[0.0, 0.0], [100.0, 100.0]]),
        ];
        editor.typing = None;
        assert_eq!(hit(&editor, [50.0, 50.0], 1.0), None);
    }
}
