//! Labs › Vocabulary menu: the menu bar's Vocabulary ▸ submenu, rebuilt as
//! the menu opens. Kept beside the status item so it stays under the source
//! cap.

use objc2::sel;
use objc2_app_kit::NSMenuItem;
use objc2_foundation::MainThreadMarker;

use super::{STATUS_ITEM, add_item, plain_item, recent_title};
use crate::desktop::i18n::{menu_label as label, tr};
use crate::dictation::vocabulary::VocabularyEntry;

/// How many saved terms the Vocabulary submenu lists.
const VOCABULARY_TERMS: usize = 5;

/// What the Vocabulary submenu lists from the saved terms: the newest five,
/// newest first, one menu line each.
#[derive(Debug, Default, Eq, PartialEq)]
pub(super) struct VocabularyList {
    pub(super) terms: Vec<String>,
}

pub(super) fn vocabulary_list(entries: &[VocabularyEntry]) -> VocabularyList {
    VocabularyList {
        terms: entries
            .iter()
            .rev()
            .take(VOCABULARY_TERMS)
            .map(|entry| recent_title(&entry.term))
            .collect(),
    }
}

pub(super) fn add_vocabulary_term() -> String {
    label("Add Term…", tr("Add term"))
}

pub(super) fn open_vocabulary() -> String {
    label("Open Vocabulary…", tr("Open vocabulary"))
}

/// Rebuilds the Vocabulary submenu as the menu opens: Add term…, the last
/// saved terms newest first, and Open vocabulary…, with no separator while
/// the list is empty. The saved list is read only while Labs › Vocabulary
/// menu is on; the row stays hidden while it is off.
pub(super) fn refresh_vocabulary() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let shown = crate::labs::vocabulary_menu();
    let list = if shown {
        vocabulary_list(&crate::dictation::vocabulary::entries())
    } else {
        VocabularyList::default()
    };
    STATUS_ITEM.with(|controller| {
        let controller = controller.borrow();
        let Some(controller) = controller.as_ref() else {
            return;
        };
        controller.vocabulary.setHidden(!shown);
        if !shown {
            return;
        }
        let menu = &controller.vocabulary_menu;
        menu.removeAllItems();
        add_item(
            menu,
            &controller.target,
            &add_vocabulary_term(),
            sel!(addVocabularyTerm:),
            mtm,
        );
        if !list.terms.is_empty() {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            for term in &list.terms {
                let item = plain_item(term, mtm);
                item.setEnabled(false);
                menu.addItem(&item);
            }
        }
        add_item(
            menu,
            &controller.target,
            &open_vocabulary(),
            sel!(openVocabulary:),
            mtm,
        );
    });
}
