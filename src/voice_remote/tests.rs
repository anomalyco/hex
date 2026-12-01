//! Deterministic verification suite for Labs › Voice remote:
//! - 220+ adversarial dictation traps proving 0.00% false command triggers
//! - 66 real isolated commands proving >= 98% recall with exact HUD echoes
//! - < 1 ms per-utterance Tier 0 latency budget
//! - MRU stack transitions, OpenCode JSON parsing, streaming partial guards,
//!   headless Rune HUD echo AccessKit checks, CoreGraphics FFI event fields,
//!   and log-privacy verification.

use std::path::Path;
use std::time::Instant;

use rune::Runtime;
use rune::text::TextSystem;

use super::grammar::ScrollDirection;
use super::hud::{EchoKind, EchoPlate};
use super::macos_bridge::pixel_burst_frames;
use super::sessions::{
    MAX_MRU_ENTRIES, MruEntry, SessionCandidate, SessionCatalog, is_valid_session_id,
    parse_sessions_json,
};
use super::state::{
    CommanderState, Coordinator, DispatchOutcome, NAV_QUIET_FRAMES, RemoteAction,
    SCROLL_QUIET_FRAMES,
};
use super::{RemoteExecutor, dispatch_with};

#[derive(Default)]
struct MockExecutor {
    scrolls: Vec<ScrollDirection>,
    opened_sessions: Vec<String>,
    echoes: Vec<EchoKind>,
}

impl RemoteExecutor for MockExecutor {
    fn scroll(&mut self, direction: ScrollDirection) -> bool {
        self.scrolls.push(direction);
        true
    }

    fn open_rune_session(&mut self, session_id: &str) -> bool {
        self.opened_sessions.push(session_id.to_owned());
        true
    }

    fn show_echo(&mut self, echo: &EchoKind) {
        self.echoes.push(echo.clone());
    }
}

fn fixture_catalog() -> SessionCatalog {
    SessionCatalog {
        service_running: true,
        sessions: vec![
            SessionCandidate {
                id: "ses_hex001".into(),
                title: "Hex voice remote".into(),
                directory: Some("/workspace/code/hex".into()),
                updated_ms: 1_700_000_500,
                viewed_ms: Some(1_700_000_500),
            },
            SessionCandidate {
                id: "ses_rune02".into(),
                title: "Rune desktop".into(),
                directory: Some("/workspace/code/rune".into()),
                updated_ms: 1_700_000_400,
                viewed_ms: Some(1_700_000_400),
            },
            SessionCandidate {
                id: "ses_scrawl03".into(),
                title: "Scrawl router".into(),
                directory: Some("/workspace/code/scrawl".into()),
                updated_ms: 1_700_000_300,
                viewed_ms: Some(1_700_000_300),
            },
            SessionCandidate {
                id: "ses_api004".into(),
                title: "API migration".into(),
                directory: Some("/workspace/code/api-server".into()),
                updated_ms: 1_700_000_200,
                viewed_ms: None,
            },
            SessionCandidate {
                id: "ses_site05".into(),
                title: "Site docs".into(),
                directory: Some("/workspace/code/site".into()),
                updated_ms: 1_700_000_100,
                viewed_ms: None,
            },
            SessionCandidate {
                id: "ses_auth06".into(),
                title: "Fix login timeout".into(),
                directory: Some("/workspace/code/auth".into()),
                updated_ms: 1_700_000_050,
                viewed_ms: None,
            },
        ],
    }
}

/// 220 normal dictation utterances packed with command verbs, directions,
/// session nouns, and live project names ("hex", "rune", "scrawl", "api", "site").
const ADVERSARIAL_DICTATION_TRAPS: &[&str] = &[
    // --- Scroll traps (short <= 7w and full sentences) ---
    "tell the user to scroll down",
    "tell them to scroll up",
    "ask the tester to scroll to bottom",
    "have the client scroll to the top",
    "we should scroll down first",
    "you can scroll up from there",
    "users might scroll down quickly",
    "they scroll to the bottom",
    "I usually scroll up here",
    "let's scroll down the timeline",
    "don't scroll down",
    "do not scroll up",
    "never scroll to the bottom",
    "please don't scroll to the top",
    "not scroll down",
    "avoid scrolling down",
    "scroll",
    "scrolling",
    "scrolling down",
    "scrolling up fast",
    "scrolled to the bottom",
    "scrolled up already",
    "scrolls down smoothly",
    "scrolls to top on click",
    "scroll down?",
    "scroll up?",
    "scroll to the bottom?",
    "scroll to top?",
    "page down?",
    "page up?",
    r#""scroll down""#,
    "'scroll up'",
    "`scroll to bottom`",
    "scroll down the page",
    "scroll down the list",
    "scroll up the sidebar",
    "scroll down in settings",
    "scroll up in history",
    "scroll down to the footer",
    "scroll up to the header",
    "scroll to the top of the file",
    "scroll to the bottom of the modal",
    "scroll to top of page",
    "scroll to bottom of list",
    "scroll down and click save",
    "scroll up and check logs",
    "scroll down or press enter",
    "scroll up then select general",
    "scroll down, then click submit",
    "scroll up. Then read the header.",
    "scroll down twenty pixels",
    "scroll up two lines",
    "scroll down is broken",
    "scroll up feels laggy",
    "scroll to bottom jumps",
    "scroll bar disappears",
    "scroll lock key",
    "scroll wheel event",
    "scroll view container",
    "scroll area height",
    "scroll offset resets",
    "page up key",
    "page down button",
    "page up and page down",
    "page down handler",
    "if you scroll down",
    "when you scroll up",
    "while scrolling to the bottom",
    "after you scroll to the top",
    "before we scroll down",
    "make scroll down smoother in the pane",
    "the scroll to bottom button overlaps the composer",
    "clicking back to top should animate smoothly",
    "jump to top link is missing focus ring",
    "tell the user to scroll down and click send that",
    // --- Go back / MRU traps (short <= 7w and full sentences) ---
    "we should go back to the earlier design",
    "we should go back",
    "let's go back",
    "I want to go back",
    "can we go back",
    "should we switch back",
    "don't go back",
    "do not go back",
    "never go back",
    "go back?",
    "switch back?",
    "previous session?",
    r#""go back""#,
    "go back home",
    "go back to work",
    "go back to sleep",
    "go back to main",
    "go back to dev",
    "go back to line forty",
    "go back to step one",
    "go back to hex",
    "go back to rune",
    "go back two commits",
    "go back one screen",
    "go back in history",
    "go back and forth",
    "go back and fix the test",
    "go back or cancel",
    "go back, wait a second",
    "go back. Actually stay here.",
    "go back tomorrow",
    "go back later",
    "go back button",
    "go back arrow",
    "go back is disabled",
    "switch back to light mode",
    "switch back to dark mode",
    "switch back after lunch",
    "switch back and retry",
    "switch back when ready",
    "previous session crashed",
    "previous session had two errors",
    "last session timed out",
    "last session was archived",
    "the previous session logs",
    "in the last session",
    "from the previous session",
    "if we go back now",
    "when users go back",
    // --- Go to / Switch to traps (short <= 7w and full sentences) ---
    "switch to the new API after lunch",
    "switch to the new API",
    "switch to API",
    "go to API",
    "go to site",
    "switch to site",
    "go to auth",
    "switch to auth",
    "go to login",
    "switch to login",
    "go to fix",
    "switch to fix",
    "go to main",
    "switch to main",
    "go to dev",
    "switch to dev",
    "go to production",
    "switch to production",
    "go to staging",
    "switch to staging",
    "go to localhost",
    "go to settings",
    "switch to settings",
    "go to preferences",
    "go to system settings",
    "switch to dark mode",
    "switch to light mode",
    "switch to release mode",
    "switch to debug mode",
    "switch to full screen",
    "switch to airplane mode",
    "go to definition",
    "go to declaration",
    "go to implementation",
    "go to references",
    "go to type definition",
    "go to line 42",
    "go to line one hundred",
    "go to step two",
    "go to page three",
    "go to row five",
    "go to item one",
    "go to sleep",
    "go to bed",
    "go to lunch",
    "go to dinner",
    "go to work",
    "go to home",
    "go to school",
    "go to hex?",
    "switch to rune?",
    "go to my rune session?",
    r#""go to hex""#,
    "go to my Rune session is broken",
    "go to my Rune session is broken right now",
    "go to hex and run tests",
    "switch to rune and build",
    "go to scrawl or hex",
    "switch to hex but keep settings",
    "go to hex after lunch",
    "switch to rune before release",
    "go to scrawl for now",
    "switch to hex in terminal",
    "go to rune with debug logs",
    "switch to hex without cache",
    "go to hex because it failed",
    "switch to rune when ready",
    "go to hex if needed",
    "switch to rune now",
    "go to hex later",
    "switch to rune tomorrow",
    "go to hex, then build",
    "switch to rune. Check clippy.",
    "go to /workspace/code/hex",
    "switch to https://example.com",
    "go to it",
    "switch to that",
    "go to this",
    "switch to another branch",
    "go to every file",
    "switch to some other model",
    "go to the user session",
    "switch to the audio session",
    "go to the checkout session",
    "switch to the browser tab",
    "go to the next tab",
    "switch to the first tab",
    "we should go to hex",
    "can you switch to rune",
    "don't switch to rune",
    "never go to scrawl",
    "tell him to switch to hex",
    "I need to switch to postgres",
    "let's switch to a bounded queue for audio frames",
    "please update the README and explain how to switch to dark mode",
    "when the socket closes we fall back instead of trying to go to network",
    "check why clicking the link does not go to the right anchor",
    "dictating normal prose with seven words total",
    "short note",
    "fix the clippy warning",
    "ship it",
    "thank you",
];

#[test]
fn two_hundred_plus_adversarial_traps_produce_zero_false_triggers() {
    assert!(
        ADVERSARIAL_DICTATION_TRAPS.len() >= 220,
        "expected >= 220 traps, got {}",
        ADVERSARIAL_DICTATION_TRAPS.len()
    );
    let catalog = fixture_catalog();
    let mut false_triggers = Vec::new();
    let started = Instant::now();

    for &trap in ADVERSARIAL_DICTATION_TRAPS {
        let mut coordinator = Coordinator::new();
        // Pre-seed MRU history so any leaked GoBack would fire a real switch.
        coordinator.mru.record_switch(
            MruEntry {
                id: "ses_hex001".into(),
                label: "Hex voice remote".into(),
            },
            Some(MruEntry {
                id: "ses_rune02".into(),
                label: "Rune desktop".into(),
            }),
        );
        let mut exec = MockExecutor::default();
        if dispatch_with(&mut coordinator, trap, &catalog, &mut exec) {
            false_triggers.push(trap);
        }
    }

    let elapsed = started.elapsed();
    let per_case_us = elapsed.as_micros() as f64 / ADVERSARIAL_DICTATION_TRAPS.len() as f64;
    assert!(
        false_triggers.is_empty(),
        "expected 0.00% false triggers across {} traps, but triggered on: {false_triggers:?}",
        ADVERSARIAL_DICTATION_TRAPS.len()
    );
    assert!(
        per_case_us < 1_000.0,
        "Tier 0 per-utterance budget is < 1000 us, got {per_case_us:.1} us"
    );
}

#[test]
fn isolated_commands_achieve_high_recall_and_exact_echoes() {
    let catalog = fixture_catalog();
    #[rustfmt::skip]
    let cases: &[(&str, RemoteAction, EchoKind)] = &[
        // Scroll up (10)
        ("scroll up", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("Scroll up.", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("please scroll up", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("scroll up please", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("um scroll up", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("uh, scroll up, please.", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("scroll up now", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("scroll up a bit", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("scroll up a little", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        ("page up", RemoteAction::Scroll(ScrollDirection::Up), EchoKind::ScrollUp),
        // Scroll down (11)
        ("scroll down", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("Scroll down!", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("please scroll down", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("scroll down please", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("um scroll down", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("erm scroll down please", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("scroll down now", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("scroll down a bit", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("scroll down a little", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("page down", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        ("please page down", RemoteAction::Scroll(ScrollDirection::Down), EchoKind::ScrollDown),
        // Scroll to top (11)
        ("scroll to top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("scroll to the top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("please scroll to the top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("scroll to top please", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("go to top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("go to the top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("jump to top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("jump to the top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("back to top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("back to the top", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        ("scroll all the way up", RemoteAction::Scroll(ScrollDirection::Top), EchoKind::ScrollTop),
        // Scroll to bottom (10)
        ("scroll to bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("scroll to the bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("please scroll to the bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("scroll to bottom please", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("go to bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("go to the bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("jump to bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("jump to the bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("um scroll to the bottom", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        ("scroll all the way down", RemoteAction::Scroll(ScrollDirection::Bottom), EchoKind::ScrollBottom),
        // Go back / MRU (12)
        ("go back", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("Go back.", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("please go back", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("go back please", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("um go back", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("switch back", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("previous session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("last session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("go to previous session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("go to the previous session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("switch to previous session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        ("switch to my last session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedBack("Rune desktop".into())),
        // Session switch (16)
        ("go to hex", RemoteAction::OpenSession(MruEntry { id: "ses_hex001".into(), label: "Hex voice remote".into() }), EchoKind::SwitchedTo("Hex voice remote".into())),
        ("switch to hex", RemoteAction::OpenSession(MruEntry { id: "ses_hex001".into(), label: "Hex voice remote".into() }), EchoKind::SwitchedTo("Hex voice remote".into())),
        ("go to my hex session", RemoteAction::OpenSession(MruEntry { id: "ses_hex001".into(), label: "Hex voice remote".into() }), EchoKind::SwitchedTo("Hex voice remote".into())),
        ("switch to the hex session", RemoteAction::OpenSession(MruEntry { id: "ses_hex001".into(), label: "Hex voice remote".into() }), EchoKind::SwitchedTo("Hex voice remote".into())),
        ("go to hex voice remote", RemoteAction::OpenSession(MruEntry { id: "ses_hex001".into(), label: "Hex voice remote".into() }), EchoKind::SwitchedTo("Hex voice remote".into())),
        ("go to rune", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedTo("Rune desktop".into())),
        ("switch to rune", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedTo("Rune desktop".into())),
        ("go to my Rune session", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedTo("Rune desktop".into())),
        ("switch to rune desktop", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedTo("Rune desktop".into())),
        ("go to session rune", RemoteAction::OpenSession(MruEntry { id: "ses_rune02".into(), label: "Rune desktop".into() }), EchoKind::SwitchedTo("Rune desktop".into())),
        ("go to scrawl", RemoteAction::OpenSession(MruEntry { id: "ses_scrawl03".into(), label: "Scrawl router".into() }), EchoKind::SwitchedTo("Scrawl router".into())),
        ("switch to scrawl router", RemoteAction::OpenSession(MruEntry { id: "ses_scrawl03".into(), label: "Scrawl router".into() }), EchoKind::SwitchedTo("Scrawl router".into())),
        ("please go to scrawl", RemoteAction::OpenSession(MruEntry { id: "ses_scrawl03".into(), label: "Scrawl router".into() }), EchoKind::SwitchedTo("Scrawl router".into())),
        ("go to api migration", RemoteAction::OpenSession(MruEntry { id: "ses_api004".into(), label: "API migration".into() }), EchoKind::SwitchedTo("API migration".into())),
        ("switch to the api session", RemoteAction::OpenSession(MruEntry { id: "ses_api004".into(), label: "API migration".into() }), EchoKind::SwitchedTo("API migration".into())),
        ("go to site docs", RemoteAction::OpenSession(MruEntry { id: "ses_site05".into(), label: "Site docs".into() }), EchoKind::SwitchedTo("Site docs".into())),
    ];

    let mut matched = 0usize;
    for (utterance, expected_action, expected_echo) in cases {
        let mut coordinator = Coordinator::new();
        coordinator.mru.record_switch(
            MruEntry {
                id: "ses_hex001".into(),
                label: "Hex voice remote".into(),
            },
            Some(MruEntry {
                id: "ses_rune02".into(),
                label: "Rune desktop".into(),
            }),
        );
        let outcome = coordinator.evaluate_utterance(utterance, &catalog);
        if outcome
            == (DispatchOutcome::Handled {
                action: expected_action.clone(),
                echo: expected_echo.clone(),
            })
        {
            matched += 1;
        }
    }
    let recall = matched as f64 / cases.len() as f64;
    assert!(
        recall >= 0.98,
        "expected >= 98% command recall, got {:.2}% ({matched}/{})",
        recall * 100.0,
        cases.len()
    );
    assert_eq!(matched, cases.len(), "every canonical command must match");
}

#[test]
fn mru_go_back_seeds_prior_session_walks_history_and_caps_at_sixteen() {
    let catalog = fixture_catalog();
    let mut coordinator = Coordinator::new();
    let mut exec = MockExecutor::default();

    // Empty MRU stack reports NoPreviousSession without opening any URL.
    assert!(dispatch_with(
        &mut coordinator,
        "go back",
        &catalog,
        &mut exec
    ));
    assert!(exec.opened_sessions.is_empty());
    assert_eq!(exec.echoes.last(), Some(&EchoKind::NoPreviousSession));

    // Switching to "rune" seeds the most recently viewed other session ("hex")
    // beneath it, so an immediate "go back" returns to "hex".
    assert!(dispatch_with(
        &mut coordinator,
        "go to rune",
        &catalog,
        &mut exec
    ));
    assert_eq!(
        exec.opened_sessions.last().map(String::as_str),
        Some("ses_rune02")
    );
    assert_eq!(exec.echoes.last().unwrap().text(), "↳ Rune desktop");

    assert!(dispatch_with(
        &mut coordinator,
        "go back",
        &catalog,
        &mut exec
    ));
    assert_eq!(
        exec.opened_sessions.last().map(String::as_str),
        Some("ses_hex001")
    );
    assert_eq!(exec.echoes.last().unwrap().text(), "↶ Hex voice remote");

    // Cap check: pushing 24 distinct sessions retains the newest 16.
    for idx in 0..24 {
        coordinator.mru.record_switch(
            MruEntry {
                id: format!("ses_cap_{idx:02}"),
                label: format!("Session {idx}"),
            },
            None,
        );
    }
    assert_eq!(coordinator.mru.len(), MAX_MRU_ENTRIES);
}

#[test]
fn opencode_json_parser_filters_subagents_archived_and_detects_ties() {
    let raw = br#"[
        {"id":"ses_root1","title":"Feature A","location":{"directory":"/workspace/worktrees/myrepo/feat-a"},"time":{"updated":200,"viewed":200}},
        {"id":"ses_root2","title":"Feature B","directory":"/workspace/worktrees/myrepo/feat-b","time":{"updated":190,"viewed":190}},
        {"id":"ses_child","title":"Subagent scout","parentID":"ses_root1","time":{"updated":300}},
        {"id":"ses_arch","title":"Old work","time":{"updated":100,"archived":150}},
        {"id":"bad/../id","title":"Injected","time":{"updated":400}}
    ]"#;
    let parsed = parse_sessions_json(raw);
    assert_eq!(parsed.len(), 2);
    assert!(is_valid_session_id("ses_abc123"));
    assert!(!is_valid_session_id("http://127.0.0.1"));
    assert!(!is_valid_session_id("ses_bad?x=1"));

    let catalog = SessionCatalog {
        service_running: true,
        sessions: parsed,
    };
    let mut coordinator = Coordinator::new();
    // Both worktrees belong to "myrepo" -> ambiguous tie!
    assert_eq!(
        coordinator.evaluate_utterance("go to myrepo", &catalog),
        DispatchOutcome::Handled {
            action: RemoteAction::NoticeOnly,
            echo: EchoKind::MultipleMatchingSessions,
        }
    );
    // Specific title disambiguates cleanly.
    assert_eq!(
        coordinator.evaluate_utterance("go to feature b", &catalog),
        DispatchOutcome::Handled {
            action: RemoteAction::OpenSession(MruEntry {
                id: "ses_root2".into(),
                label: "Feature B".into(),
            }),
            echo: EchoKind::SwitchedTo("Feature B".into()),
        }
    );
}

#[test]
fn offline_opencode_keeps_scroll_and_surfaces_not_running_only_for_my_session() {
    let offline = SessionCatalog {
        service_running: false,
        sessions: Vec::new(),
    };
    let mut coordinator = Coordinator::new();
    assert_eq!(
        coordinator.evaluate_utterance("scroll down", &offline),
        DispatchOutcome::Handled {
            action: RemoteAction::Scroll(ScrollDirection::Down),
            echo: EchoKind::ScrollDown,
        }
    );
    assert_eq!(
        coordinator.evaluate_utterance("go to my rune session", &offline),
        DispatchOutcome::Handled {
            action: RemoteAction::NoticeOnly,
            echo: EchoKind::OpenCodeNotRunning,
        }
    );
    assert_eq!(
        coordinator.evaluate_utterance("switch to the new API", &offline),
        DispatchOutcome::PassThrough
    );
}

#[test]
fn streaming_partials_require_stability_and_quiet_frames_before_firing() {
    let catalog = fixture_catalog();
    let mut coordinator = Coordinator::new();
    coordinator.arm();

    // Trap 9: transient "scroll" -> "scroll down" without quiet frames -> "scrolling logs"
    assert_eq!(
        coordinator.step_partial("scroll", 0, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("scroll down", 1, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("scrolling logs", 8, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(coordinator.state, CommanderState::Composing { words: 2 });

    // Trap 2: "go to my Rune session" mid-sentence before 7 quiet frames -> "...is broken right now"
    coordinator.arm();
    assert_eq!(
        coordinator.step_partial("go to my Rune session", 0, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("go to my Rune session", 3, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("go to my Rune session is broken right now", 8, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(coordinator.state, CommanderState::Composing { words: 9 });

    // Real standalone scroll fires once 2 partials + SCROLL_QUIET_FRAMES arrive.
    coordinator.arm();
    assert_eq!(
        coordinator.step_partial("scroll up", 1, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("scroll up", SCROLL_QUIET_FRAMES, &catalog),
        DispatchOutcome::Handled {
            action: RemoteAction::Scroll(ScrollDirection::Up),
            echo: EchoKind::ScrollUp,
        }
    );
    assert_eq!(coordinator.state, CommanderState::Armed);

    // Real standalone session switch fires once 2 partials + NAV_QUIET_FRAMES arrive.
    assert_eq!(
        coordinator.step_partial("go to scrawl", 2, &catalog),
        DispatchOutcome::PassThrough
    );
    assert_eq!(
        coordinator.step_partial("go to scrawl", NAV_QUIET_FRAMES, &catalog),
        DispatchOutcome::Handled {
            action: RemoteAction::OpenSession(MruEntry {
                id: "ses_scrawl03".into(),
                label: "Scrawl router".into(),
            }),
            echo: EchoKind::SwitchedTo("Scrawl router".into()),
        }
    );
}

#[test]
fn hud_echo_pill_renders_accessible_status_in_light_and_dark_themes() {
    for dark in [false, true] {
        let mut empty = Runtime::with_text(
            EchoPlate::default(),
            super::hud::view,
            super::hud::SIZE,
            rune::Env {
                system_dark: dark,
                scale: 2.0,
            },
            TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        empty.set_srgb_blend(true);
        assert!(
            empty.find("echo-pill").is_none(),
            "hidden when message is None"
        );

        let mut rt: Runtime<EchoPlate> = Runtime::with_text(
            EchoPlate {
                message: Some(EchoKind::SwitchedTo("Rune desktop".into()).text()),
                shown: true,
            },
            super::hud::view,
            super::hud::SIZE,
            rune::Env {
                system_dark: dark,
                scale: 2.0,
            },
            TextSystem::new(rune_theme_opencode::FONTS, rune_theme_opencode::FAMILIES),
        );
        rt.set_srgb_blend(true);
        rt.settle_all();
        rt.frame(0.0);
        let pill = rt
            .elements()
            .into_iter()
            .find(|el| el.key.as_deref() == Some("echo-pill"))
            .expect("echo-pill rendered");
        assert_eq!(pill.role, "status");
        assert_eq!(pill.label.as_deref(), Some("↳ Rune desktop"));
        assert_eq!(pill.rect[3], 32.0);
    }
}

#[test]
fn pixel_scroll_bursts_have_expected_signs_and_magnitudes() {
    let down: i32 = pixel_burst_frames(ScrollDirection::Down).into_iter().sum();
    let up: i32 = pixel_burst_frames(ScrollDirection::Up).into_iter().sum();
    let bottom: i32 = pixel_burst_frames(ScrollDirection::Bottom)
        .into_iter()
        .sum();
    let top: i32 = pixel_burst_frames(ScrollDirection::Top).into_iter().sum();
    assert_eq!(down, -420);
    assert_eq!(up, 420);
    assert!(bottom <= -20_000);
    assert!(top >= 20_000);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_pixel_scroll_cgevent_carries_location_delta_and_synthetic_marker() {
    let (x, y, delta, marker) =
        super::macos_bridge::imp::create_scroll_event_for_test(640.0, 480.0, -84)
            .expect("CoreGraphics created scroll wheel event");
    assert!((x - 640.0).abs() < 0.5);
    assert!((y - 480.0).abs() < 0.5);
    assert_eq!(delta, -84);
    assert_eq!(marker, crate::keyboard::SYNTHETIC_EVENT_MARKER);
}

#[test]
fn prepare_transcript_leaves_commands_untouched_while_lab_is_off() {
    use crate::dictation::modes::output::{OutputTarget, PreparedTranscript, prepare_transcript};

    assert!(!crate::labs::voice_remote(), "VoiceRemote must default off");
    for sample in ["scroll down", "go back", "go to hex"] {
        assert_eq!(
            prepare_transcript(sample.to_owned(), None, OutputTarget::Paste),
            PreparedTranscript::Ready(sample.to_owned())
        );
    }
}

#[test]
fn voice_remote_sources_never_log_user_text_or_titles() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/voice_remote");
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "rs") || path.ends_with("tests.rs") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        for line in src.lines() {
            if line.contains("tracing::") {
                for forbidden in [
                    "transcript",
                    "utterance",
                    "title",
                    "query",
                    "session_id",
                    "deep_link",
                ] {
                    assert!(
                        !line.contains(forbidden),
                        "{}: tracing line references {forbidden}: {line}",
                        path.display()
                    );
                }
            }
        }
    }
}
