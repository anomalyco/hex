//! The last completed dictation Paste Last reinserts.
//!
//! Its text and whether it carries the signature line are remembered
//! together: a signed dictation pastes standalone, so a later dictation never
//! joins its signature line, and that decision never depends on how the
//! signature is set when Paste Last runs. A saved signature that changed or
//! a lab switched off still reinserts exactly what was kept.
//!
//! A dictation History kept also remembers its entry, so a Replace or Use
//! this version on that entry changes what Paste Last reinserts, as the
//! macOS picker does.

/// The last completed dictation Paste Last can reinsert.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LastDictation {
    text: String,
    signed: bool,
    /// The History entry that kept this dictation, if one did.
    entry: Option<u64>,
}

impl LastDictation {
    pub fn new(text: String, signed: bool) -> Self {
        Self {
            text,
            signed,
            entry: None,
        }
    }

    /// The same dictation, kept by History entry `entry`.
    pub fn kept_as(mut self, entry: Option<u64>) -> Self {
        self.entry = entry;
        self
    }

    /// The History entry that kept this dictation, if one did.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn entry(&self) -> Option<u64> {
        self.entry
    }

    /// What to reinsert once History's entry reads `current`: its text when
    /// a Replace or Use this version changed it, else what was kept. A
    /// replaced text has no signature line, so it no longer stands alone.
    #[cfg_attr(target_os = "macos", allow(dead_code))]
    pub fn following(&self, current: Option<&str>) -> Self {
        match current {
            Some(current) if current != self.text => Self {
                text: current.to_owned(),
                signed: false,
                entry: self.entry,
            },
            _ => self.clone(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether a reinsertion stands alone. A signed dictation must: it ends in
    /// the signature line, which a following (unsigned) dictation would
    /// otherwise continue.
    pub fn standalone(&self) -> bool {
        self.signed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signed_dictation_reinserts_standalone() {
        let last = LastDictation::new("we ship friday\nSent from Hex".to_owned(), true);
        assert!(last.standalone());
        assert_eq!(last.text(), "we ship friday\nSent from Hex");
    }

    #[test]
    fn an_unsigned_dictation_reinserts_as_a_continuation() {
        let last = LastDictation::new("we ship friday".to_owned(), false);
        assert!(!last.standalone());
        assert_eq!(last.text(), "we ship friday");
    }

    #[test]
    fn a_replaced_entry_reinserts_its_new_text() {
        let last =
            LastDictation::new("we ship friday\nSent from Hex".to_owned(), true).kept_as(Some(7));
        let replaced = last.following(Some("we ship Thursday"));
        assert_eq!(replaced.text(), "we ship Thursday");
        assert!(!replaced.standalone());
        assert_eq!(replaced.entry(), Some(7));
        // Use this version back to the original keeps its signature rule,
        // and an entry History no longer has keeps what was kept.
        assert_eq!(last.following(Some(last.text())), last);
        assert_eq!(last.following(None), last);
    }
}
