//! The inline post-send `Always…` rule configurator's state: what a pick
//! or an auto-send can save, and where the rule sends it.
use crate::capture_host::routing::rule_match::shorten_home;

use super::*;

/// State of the inline post-send `Always…` rule configurator.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AlwaysConfig {
    pub(crate) rule_match: RuleMatch,
    /// For website matches with a subpath: true = subpath, false = whole site.
    pub(crate) use_subpath: bool,
    pub(crate) session_id: String,
    pub(crate) session_name: String,
    /// `(target_folder, display_name)` when the target session's project folder is known.
    pub(crate) project_dir: Option<(String, String)>,
    /// True = specific session (`ses_…`), false = project folder's newest session.
    pub(crate) to_session: bool,
}

impl AlwaysConfig {
    pub(crate) fn new(
        rule_match: RuleMatch,
        session_id: String,
        session_name: String,
        directory: Option<&str>,
    ) -> Self {
        let use_subpath = match &rule_match {
            RuleMatch::Site {
                default_subpath, ..
            } => *default_subpath,
            _ => false,
        };
        let project_dir = directory
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(|dir| {
                let path = std::path::Path::new(dir);
                let target = shorten_home(path);
                let display = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| target.clone());
                (target, display)
            });
        Self {
            rule_match,
            use_subpath,
            session_id,
            session_name,
            project_dir,
            to_session: true,
        }
    }

    /// The `(RuleKind, key, target)` that clicking `Save rule` persists.
    pub(crate) fn save_spec(&self) -> (scrawl_capture::RuleKind, String, String) {
        let (kind, key) = self.rule_match.rule_key(self.use_subpath);
        let target = if self.to_session {
            self.session_id.clone()
        } else {
            self.project_dir
                .as_ref()
                .map(|(path, _)| path.clone())
                .unwrap_or_else(|| self.session_id.clone())
        };
        (kind, key, target)
    }
}
