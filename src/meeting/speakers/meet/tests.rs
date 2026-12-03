//! The Google Meet adapter on hand-written trees, shaped like the ones the
//! Google Meet app's page gives through UI Automation: nobody here is a real
//! person.

use super::*;
use crate::meeting::speakers::evidence::Evidence;
use crate::meeting::speakers::reader::PollState;
use crate::meeting::speakers::registry::{CallApp, adapter_for};

fn node(role: &str, classes: &[&str], children: Vec<Node>) -> Node {
    Node {
        role: Some(role.into()),
        dom_classes: classes.iter().map(|class| (*class).into()).collect(),
        children,
        ..Default::default()
    }
}

fn group(classes: &[&str], children: Vec<Node>) -> Node {
    node("AXGroup", classes, children)
}

fn text(value: &str) -> Node {
    Node {
        value: Some(value.into()),
        ..node("AXStaticText", &[], Vec::new())
    }
}

fn with(mut classes: Vec<&'static str>, speaking: bool) -> Vec<&'static str> {
    classes.extend(speaking.then_some(SPEAKING));
    classes
}

/// The name part of a tile, as Meet nests it.
fn name_part(shown: &str) -> Node {
    group(&[NAME, "adnwBd"], vec![group(&[], vec![text(shown)])])
}

/// A remote person's tile on the stage. Meet marks the tile itself and a
/// group inside it while they speak.
fn tile(shown: &str, speaking: bool) -> Node {
    group(
        &with(vec![TILE, "i8wGAe", REMOTE, "MVbbRb", "tSl2vc"], speaking),
        vec![group(
            &["oZRSLe"],
            vec![
                group(&[], vec![name_part(shown)]),
                group(
                    &with(vec!["lH9pqf", "atLQQ", REMOTE], speaking),
                    vec![group(&["JHK7jb", "Nep7Ue", REMOTE], Vec::new())],
                ),
            ],
        )],
    )
}

/// The user's own tile in the corner, marked only by the ring inside it.
fn own_tile(shown: &str, speaking: bool) -> Node {
    group(
        &[SELF_VIEW, "picrje"],
        vec![group(
            &[OWN_TILE, "xAAdmc", "anRTjc", LOCAL],
            vec![
                group(&[], vec![name_part(shown)]),
                group(
                    &with(vec!["tC2Wod", "ACcyyc", LOCAL, "t9yCsb"], speaking),
                    Vec::new(),
                ),
            ],
        )],
    )
}

/// The Google Meet app's window with `stage` as its call stage, as the
/// Windows reader hands it over: the page read from the render widget.
fn window(stage: Vec<Node>) -> Node {
    let page = node(
        "AXWebArea",
        &[],
        vec![
            group(&["controls"], vec![text("Meet - abc-defg-hij")]),
            group(&["axUSnc", "P9KVBf"], stage),
        ],
    );
    node("AXWindow", &[], vec![page])
}

fn snapshot(windows: Vec<Node>) -> Snapshot {
    Snapshot {
        windows,
        ..Default::default()
    }
}

fn id(shown: &str) -> AppParticipantId {
    AppParticipantId::parse(shown).unwrap()
}

fn own_id() -> AppParticipantId {
    id(OWN_ID)
}

/// Carol's own view of a call with Alice and Bob.
fn a_call(alice: bool, bob: bool, carol: bool) -> Snapshot {
    snapshot(vec![window(vec![
        tile("Alice", alice),
        tile("Bob", bob),
        own_tile("Carol", carol),
    ])])
}

fn everyone() -> Vec<ObservedParticipant> {
    let person = |id, name, is_local| ObservedParticipant {
        id,
        name: SpeakerName::parse(name),
        is_local,
    };
    vec![
        person(id("Alice"), "Alice", false),
        person(id("Bob"), "Bob", false),
        person(own_id(), "Carol", true),
    ]
}

fn floor(observation: &Observation) -> Option<AppParticipantId> {
    match observation {
        Observation::Active { floor, .. } => floor.clone(),
        other => panic!("no call was read: {other:?}"),
    }
}

fn local_speaking(observation: &Observation) -> bool {
    match observation {
        Observation::Active { local_speaking, .. } => *local_speaking,
        other => panic!("no call was read: {other:?}"),
    }
}

#[test]
fn a_call_is_read_as_everyone_on_it_and_the_one_person_speaking() {
    assert_eq!(
        observe(&a_call(true, false, false)),
        Observation::Active {
            roster: everyone(),
            floor: Some(id("Alice")),
            local_speaking: false,
        }
    );
    // The user's own ring gives them the floor while nobody remote speaks.
    let own = observe(&a_call(false, false, true));
    assert_eq!(floor(&own), Some(own_id()));
    assert!(local_speaking(&own));
    // And leaves a lone remote speaker the floor.
    let both = observe(&a_call(false, true, true));
    assert_eq!(floor(&both), Some(id("Bob")));
    assert!(local_speaking(&both));
}

#[test]
fn nobody_holds_the_floor_when_nobody_or_several_remote_people_are_marked() {
    let quiet = observe(&a_call(false, false, false));
    assert_eq!(floor(&quiet), None);
    assert!(!local_speaking(&quiet));
    for carol in [false, true] {
        let overlap = observe(&a_call(true, true, carol));
        assert_eq!(floor(&overlap), None, "{carol}");
        assert_eq!(local_speaking(&overlap), carol);
    }
}

#[test]
fn the_mark_counts_on_the_tile_or_inside_it_and_nowhere_else() {
    // Only the inner group marked, as on the user's own tile.
    let mut alice = tile("Alice", false);
    alice.children[0].children[1]
        .dom_classes
        .push(SPEAKING.into());
    let inner = observe(&snapshot(vec![window(vec![
        alice,
        own_tile("Carol", false),
    ])]));
    assert_eq!(floor(&inner), Some(id("Alice")));

    // The class outside any tile marks nobody.
    let stray = group(&[SPEAKING], Vec::new());
    let seen = observe(&snapshot(vec![window(vec![
        tile("Alice", false),
        stray,
        own_tile("Carol", false),
    ])]));
    assert_eq!(floor(&seen), None);
}

#[test]
fn the_users_own_tile_is_told_by_its_place_not_its_name() {
    // Both accounts named alike, as in a call between two of one person's
    // accounts: the remote one is still someone else.
    let seen = observe(&snapshot(vec![window(vec![
        tile("Carol", true),
        own_tile("Carol", false),
    ])]));
    assert_eq!(
        seen,
        Observation::Active {
            roster: vec![
                ObservedParticipant {
                    id: id("Carol"),
                    name: SpeakerName::parse("Carol"),
                    is_local: false,
                },
                ObservedParticipant {
                    id: own_id(),
                    name: SpeakerName::parse("Carol"),
                    is_local: true,
                },
            ],
            floor: Some(id("Carol")),
            local_speaking: false,
        }
    );
}

#[test]
fn a_tile_meet_no_longer_draws_as_this_adapter_knows_names_nobody() {
    // A remote tile that has lost its remote class is no one, and its mark
    // leaves the floor nobody's even beside a marked known speaker.
    let mut unknown = tile("Dana", true);
    unknown.dom_classes.retain(|class| class != REMOTE);
    let seen = observe(&snapshot(vec![window(vec![
        tile("Alice", true),
        unknown,
        own_tile("Carol", false),
    ])]));
    assert_eq!(floor(&seen), None);
    match seen {
        Observation::Active { roster, .. } => assert_eq!(roster.len(), 2),
        other => panic!("{other:?}"),
    }

    // A remote tile that shows no name is no one either.
    let mut nameless = tile("Alice", true);
    nameless.children[0].children.remove(0);
    let seen = observe(&snapshot(vec![window(vec![
        nameless,
        own_tile("Carol", false),
    ])]));
    assert_eq!(floor(&seen), None);

    // A page with no tile on it, like the screen before joining, is no call.
    let lobby = window(vec![group(&["lobby"], vec![text("Ready to join?")])]);
    assert_eq!(observe(&snapshot(vec![lobby])), Observation::NoCallWindow);
}

#[test]
fn two_windows_with_tiles_are_not_believed() {
    let one = a_call(true, false, false).windows.remove(0);
    let seen = observe(&snapshot(vec![one.clone(), window(Vec::new()), one]));
    assert_eq!(seen, Observation::Untrusted(Untrusted::TwoWindows));
}

#[test]
fn only_the_meet_apps_own_window_is_read() {
    for app in ["Google Meet", " Google Meet "] {
        assert!(is_app_window(app), "{app:?}");
    }
    for other in [
        "Google Meet - Google Chrome",
        "Meet - abc-defg-hij - Google Chrome",
        "Google Meet and 2 more pages - Personal - Microsoft\u{200b} Edge",
        "Google Meetings",
        "Meet - abc-defg-hij",
        "Slack",
        "",
    ] {
        assert!(!is_app_window(other), "{other:?}");
    }
}

#[test]
fn meet_is_read_by_this_adapter_under_its_site() {
    let adapter = adapter_for(CallApp::Site(SITE)).unwrap();
    let call = a_call(false, true, false);
    assert_eq!(Observation::of(&call, adapter), observe(&call));
    assert!(adapter_for(CallApp::Bundle(SITE)).is_none());
}

#[test]
fn what_the_reader_saves_of_a_call_holds_names_and_nothing_else() {
    let mut reader = PollState::continuing(&[]);
    let mut saved = Vec::new();
    for (at_ms, alice, bob) in [(0, false, false), (500, true, false), (1_000, false, true)] {
        let seen = Observation::of(&a_call(alice, bob, false), &ADAPTER);
        let printed = format!("{seen:?}");
        assert!(!printed.contains("Alice"), "{printed}");
        saved.extend(reader.observe(at_ms, seen).evidence);
    }
    let lines = saved
        .iter()
        .map(|line| serde_json::to_string(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            r#"{"kind":"participant","key":"p1","name":"Alice","is_local":false,"at_ms":0}"#,
            r#"{"kind":"participant","key":"p2","name":"Bob","is_local":false,"at_ms":0}"#,
            r#"{"kind":"participant","key":"p3","name":"Carol","is_local":true,"at_ms":0}"#,
            r#"{"kind":"floor","at_ms":0,"holder":null}"#,
            r#"{"kind":"floor","at_ms":500,"holder":"p1"}"#,
            r#"{"kind":"floor","at_ms":1000,"holder":"p2"}"#,
        ]
    );
    assert!(
        saved
            .iter()
            .all(|line| !matches!(line, Evidence::Untrusted { .. }))
    );
}
