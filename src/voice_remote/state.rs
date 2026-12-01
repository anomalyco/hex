//! Pure Voice Remote state machine and deterministic Tier 0 dispatcher.
//!
//! Handles both completed utterances (< 1 ms) and streaming partial + 20 ms
//! quiet-frame confirmation so transient partials ("scroll" -> "scrolling logs")
//! or trailing predicates ("go to my Rune session is broken") never misfire.

#[cfg(test)]
use super::grammar::MAX_COMMAND_WORDS;
use super::grammar::{ParsedIntent, ScrollDirection, parse_tier0};
use super::hud::EchoKind;
use super::sessions::{
    MruEntry, MruStack, SessionCatalog, SessionMatch, match_tier0, most_recent_other_session,
};

/// Quiet 20 ms frames required after a scroll partial (60 ms) to block
/// prefix flicker such as "scroll" -> "scrolling logs".
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const SCROLL_QUIET_FRAMES: u32 = 3;

/// Quiet 20 ms frames required after a session navigation partial (140 ms)
/// to confirm no trailing predicate follows.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) const NAV_QUIET_FRAMES: u32 = 7;

/// Concrete silent side effect produced by a validated Tier 0 command.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum RemoteAction {
    Scroll(ScrollDirection),
    OpenSession(MruEntry),
    NoticeOnly,
}

impl RemoteAction {
    pub(crate) const fn kind_name(&self) -> &'static str {
        match self {
            Self::Scroll(dir) => dir.name(),
            Self::OpenSession(_) => "open_session",
            Self::NoticeOnly => "notice_only",
        }
    }
}

/// Result of evaluating an utterance against the Tier 0 FSM and session catalog.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum DispatchOutcome {
    /// Not a voice remote command: normal dictation pastes verbatim.
    PassThrough,
    /// Validated silent command with its action and HUD echo.
    Handled {
        action: RemoteAction,
        echo: EchoKind,
    },
}

/// Formal Voice Remote state machine.
#[cfg_attr(not(test), allow(dead_code))]
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum CommanderState {
    Idle,
    Armed,
    Classifying {
        last_intent: Option<ParsedIntent>,
        consecutive_partials: u32,
        quiet_frames: u32,
    },
    CommandExec(RemoteAction),
    Composing {
        words: usize,
    },
}

/// Stateful coordinator owning the bounded MRU stack and formal state.
pub(crate) struct Coordinator {
    pub(crate) mru: MruStack,
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) state: CommanderState,
}

impl Default for Coordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl Coordinator {
    pub(crate) const fn new() -> Self {
        Self {
            mru: MruStack::new(),
            state: CommanderState::Idle,
        }
    }

    #[cfg(test)]
    pub(crate) fn arm(&mut self) {
        self.state = CommanderState::Armed;
    }

    /// Evaluates a completed utterance deterministically in < 1 ms.
    pub(crate) fn evaluate_utterance(
        &mut self,
        utterance: &str,
        catalog: &SessionCatalog,
    ) -> DispatchOutcome {
        let Some(intent) = parse_tier0(utterance) else {
            return DispatchOutcome::PassThrough;
        };
        self.resolve_intent(intent, catalog)
    }

    /// Steps a streaming partial with acoustic quiet-frame confirmation.
    ///
    /// Requires >= 2 consecutive matching partials plus the command family's
    /// quiet-frame threshold before firing, routing > 7 words or non-command
    /// continuations into Composing.
    #[cfg(test)]
    pub(crate) fn step_partial(
        &mut self,
        partial_text: &str,
        quiet_frames: u32,
        catalog: &SessionCatalog,
    ) -> DispatchOutcome {
        let word_count = partial_text.split_whitespace().count();
        if word_count == 0 {
            return DispatchOutcome::PassThrough;
        }
        if word_count > MAX_COMMAND_WORDS {
            self.state = CommanderState::Composing { words: word_count };
            return DispatchOutcome::PassThrough;
        }
        let intent = parse_tier0(partial_text);
        let Some(current_intent) = intent else {
            if quiet_frames >= NAV_QUIET_FRAMES && word_count >= 2 {
                self.state = CommanderState::Composing { words: word_count };
            } else {
                self.state = CommanderState::Classifying {
                    last_intent: None,
                    consecutive_partials: 0,
                    quiet_frames,
                };
            }
            return DispatchOutcome::PassThrough;
        };

        let consecutive = match &self.state {
            CommanderState::Classifying {
                last_intent: Some(prev),
                consecutive_partials,
                ..
            } if *prev == current_intent => consecutive_partials.saturating_add(1),
            _ => 1,
        };
        let needed_quiet = match &current_intent {
            ParsedIntent::Scroll(_) => SCROLL_QUIET_FRAMES,
            ParsedIntent::GoBack | ParsedIntent::SwitchSession { .. } => NAV_QUIET_FRAMES,
        };

        if consecutive < 2 || quiet_frames < needed_quiet {
            self.state = CommanderState::Classifying {
                last_intent: Some(current_intent),
                consecutive_partials: consecutive,
                quiet_frames,
            };
            return DispatchOutcome::PassThrough;
        }

        let outcome = self.resolve_intent(current_intent, catalog);
        match &outcome {
            DispatchOutcome::Handled { action, .. } => {
                self.state = CommanderState::CommandExec(action.clone());
                self.state = CommanderState::Armed;
            }
            DispatchOutcome::PassThrough => {
                self.state = CommanderState::Composing { words: word_count };
            }
        }
        outcome
    }

    fn resolve_intent(
        &mut self,
        intent: ParsedIntent,
        catalog: &SessionCatalog,
    ) -> DispatchOutcome {
        match intent {
            ParsedIntent::Scroll(direction) => DispatchOutcome::Handled {
                action: RemoteAction::Scroll(direction),
                echo: EchoKind::from_scroll(direction),
            },
            ParsedIntent::GoBack => match self.mru.go_back() {
                Some(previous) => DispatchOutcome::Handled {
                    echo: EchoKind::SwitchedBack(previous.label.clone()),
                    action: RemoteAction::OpenSession(previous),
                },
                None => DispatchOutcome::Handled {
                    action: RemoteAction::NoticeOnly,
                    echo: EchoKind::NoPreviousSession,
                },
            },
            ParsedIntent::SwitchSession {
                query_tokens,
                explicit_session_noun,
                possessive,
            } => match match_tier0(&query_tokens, explicit_session_noun, &catalog.sessions) {
                SessionMatch::Matched(chosen) => {
                    let prior = most_recent_other_session(&catalog.sessions, &chosen.id);
                    self.mru.record_switch(chosen.clone(), prior);
                    DispatchOutcome::Handled {
                        echo: EchoKind::SwitchedTo(chosen.label.clone()),
                        action: RemoteAction::OpenSession(chosen),
                    }
                }
                SessionMatch::Ambiguous => DispatchOutcome::Handled {
                    action: RemoteAction::NoticeOnly,
                    echo: EchoKind::MultipleMatchingSessions,
                },
                SessionMatch::None => {
                    if !catalog.service_running && explicit_session_noun && possessive {
                        DispatchOutcome::Handled {
                            action: RemoteAction::NoticeOnly,
                            echo: EchoKind::OpenCodeNotRunning,
                        }
                    } else {
                        DispatchOutcome::PassThrough
                    }
                }
            },
        }
    }
}
