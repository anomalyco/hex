//! Borderless filled search field (`30 pt`, `radius.lg`) shared by pane headers
//! and list columns.

// Used in PR 4 behind RefinedNavigation.
#![allow(dead_code)]

use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, row};
use rune_kit::TextInput;

use super::Paint;
use crate::desktop::i18n::tr;
use crate::rune_ui::{Ui, sidebar_v2};

/// Height of a borderless filled search field.
pub(in crate::rune_ui) const SEARCH_HEIGHT: f32 = 30.0;

type EditFn = fn(&mut Ui) -> &mut TextEdit;
type Hook = Rc<dyn Fn(&mut Ui, &mut Tx)>;
type EscapeHook = Rc<dyn Fn(&mut Ui, &mut Tx) -> bool>;

/// Builder for a `30 pt`, `radius.lg` borderless filled search field.
///
/// Defaults to filling its parent (`width(None)`), clearing and keeping focus
/// (plus invoking `on_change`) when cleared, and clearing or blurring on Escape
/// while not composing.
pub(in crate::rune_ui) struct FilledSearch<'a> {
    key: &'a str,
    state: &'a TextEdit,
    placeholder: &'a str,
    label: Option<&'a str>,
    width: Option<f32>,
    min_w: Option<f32>,
    edit: EditFn,
    on_change: Option<Hook>,
    on_clear: Option<Hook>,
    on_escape: Option<EscapeHook>,
}

impl<'a> FilledSearch<'a> {
    pub(in crate::rune_ui) fn new(
        key: &'a str,
        state: &'a TextEdit,
        placeholder: &'a str,
        edit: EditFn,
    ) -> Self {
        Self {
            key,
            state,
            placeholder,
            label: None,
            width: None,
            min_w: None,
            edit,
            on_change: None,
            on_clear: None,
            on_escape: None,
        }
    }

    /// Sets an accessible name distinct from the placeholder.
    pub(in crate::rune_ui) fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    /// Sets a fixed width (allowing the shell to shrink) or `None` to fill the
    /// parent via `w_full()`.
    pub(in crate::rune_ui) fn width(mut self, width: Option<f32>) -> Self {
        self.width = width;
        self
    }

    /// Sets a minimum width on the outer shell.
    pub(in crate::rune_ui) fn min_w(mut self, min_w: f32) -> Self {
        self.min_w = Some(min_w);
        self
    }

    /// Runs after the query changes (and after the default clear action).
    pub(in crate::rune_ui) fn on_change(mut self, f: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        self.on_change = Some(Rc::new(f));
        self
    }

    /// Replaces the default clear behavior (clear text, keep focus, call
    /// `on_change`) for both the clear button and default Escape-when-non-empty.
    pub(in crate::rune_ui) fn on_clear(mut self, f: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        self.on_clear = Some(Rc::new(f));
        self
    }

    /// Replaces the default Escape behavior when not composing; return `true`
    /// to consume the key event.
    pub(in crate::rune_ui) fn on_escape(
        mut self,
        f: impl Fn(&mut Ui, &mut Tx) -> bool + 'static,
    ) -> Self {
        self.on_escape = Some(Rc::new(f));
        self
    }

    pub(in crate::rune_ui) fn build(self, p: Paint) -> El {
        let edit = self.edit;
        let clear: Hook = match (self.on_clear, self.on_change.clone()) {
            (Some(custom), _) => custom,
            (None, change) => Rc::new(move |ui: &mut Ui, tx: &mut Tx| {
                let field = edit(ui);
                field.clear();
                field.focused = true;
                if let Some(change) = &change {
                    change(ui, tx);
                }
            }),
        };
        let escape_clear = Rc::clone(&clear);
        let on_escape = self.on_escape;

        let mut input = TextInput::new(self.state)
            .plain()
            .placeholder(self.placeholder)
            .width(None)
            .height(SEARCH_HEIGHT)
            .leading(sidebar_v2::search_icon(p))
            .on_edit(move |ui: &mut Ui| edit(ui))
            .on_key(move |ui: &mut Ui, e: &KeyEvent, tx: &mut Tx| {
                if e.key != Key::Escape || edit(ui).is_composing() {
                    return false;
                }
                if let Some(escape) = &on_escape {
                    return escape(ui, tx);
                }
                if edit(ui).text.is_empty() {
                    edit(ui).focused = false;
                } else {
                    escape_clear(ui, tx);
                }
                true
            });
        if let Some(label) = self.label {
            input = input.label(label);
        }
        if let Some(change) = self.on_change {
            input = input.on_change(move |ui: &mut Ui, tx: &mut Tx| change(ui, tx));
        }
        if !self.state.text.is_empty() {
            input = input
                .clear_button()
                .clear_button_label(tr("Clear search"))
                .on_action(move |ui: &mut Ui, tx: &mut Tx| clear(ui, tx));
        }

        let c = &p.k.c;
        let mut shell = row().key(self.key);
        shell = match self.width {
            Some(width) => shell.w(width).shrink(),
            None => shell.w_full(),
        };
        if let Some(min_w) = self.min_w {
            shell = shell.min_w(min_w);
        }
        shell = shell
            .radius(p.k.radius.lg)
            .fill(if p.k.dark { c.layer_01 } else { c.layer_02 })
            .hover(c.hover)
            .child(input.build(p.k).grow(1.0).shrink().min_w(0.0));
        if self.state.focused {
            shell.border(p.hair.max(1.0), c.border_focus)
        } else {
            shell
        }
    }
}
