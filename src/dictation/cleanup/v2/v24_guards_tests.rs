//! Deterministic unit and negative-safety tests for Cleanup v2.4 guards ported
//! from `cleanup/itn.py` plus stranded single-pronoun restart repair.

use super::decode::{Action, Decode, Tag};
use super::itn::norm;
use super::render::render_v22;

fn assert_no_hallucinated_words(heard: &[&str], rendered: &str) {
    let allowed: Vec<String> = heard
        .iter()
        .map(|w| norm(w).replace('\u{2019}', "'"))
        .filter(|w| !w.is_empty())
        .collect();
    for out_word in rendered.split_whitespace() {
        let core = norm(out_word).replace('\u{2019}', "'");
        if core.is_empty() || core.chars().any(|ch| !ch.is_alphabetic() && ch != '\'') {
            continue;
        }
        assert!(
            allowed.contains(&core),
            "hallucinated word {out_word:?} (core {core:?}) not in {heard:?} -> {rendered:?}"
        );
    }
}

fn run_with_tags(said: &str, configure: impl FnOnce(&[&str], &mut [Tag])) -> String {
    let words: Vec<&str> = said.split_whitespace().collect();
    let mut tags = vec![Tag::KEEP; words.len()];
    configure(&words, &mut tags);
    let out = render_v22(&words, &tags, &Decode::default());
    assert_no_hallucinated_words(&words, &out);
    out
}
#[test]
fn sibling_anchor_and_semicolon_colon_guards_block_false_correction_cuts() {
    use Action::{DeleteCorrection as C, DeleteFiller as F};

    // Guard 1: Unrelated contrasting clauses before weak cues stay whole.
    assert_eq!(
        run_with_tags(
            "We shipped backend, actually frontend needs tests.",
            |_, tags| {
                for tag in &mut tags[..4] {
                    tag.action = C;
                }
            }
        ),
        "We shipped backend, actually frontend needs tests."
    );
    assert_eq!(
        run_with_tags(
            "Do not drop tables, actually archive logs first.",
            |_, tags| {
                for tag in &mut tags[2..5] {
                    tag.action = C;
                }
            }
        ),
        "Do not drop tables, actually archive logs first."
    );
    // Intervening filler still drops even when the false correction clamps to Keep.
    assert_eq!(
        run_with_tags(
            "The worker drained, um, actually latency stayed flat.",
            |_, tags| {
                tags[1].action = C;
                tags[2].action = C;
                tags[3].action = F;
                tags[4].action = C;
            }
        ),
        "The worker drained, actually latency stayed flat."
    );

    // Guard 1 valid repairs: shared frame anchor, hard erase, meta start, numbers/dates, and 1-word cuts.
    assert_eq!(
        run_with_tags("Use Redis. Actually, use Postgres.", |_, tags| {
            for tag in &mut tags[..3] {
                tag.action = C;
            }
        }),
        "Use Postgres."
    );
    assert_eq!(
        run_with_tags(
            "Route jobs to the billing queue, I meant the audit queue.",
            |_, tags| {
                for tag in &mut tags[3..8] {
                    tag.action = C;
                }
            }
        ),
        "Route jobs to the audit queue."
    );
    assert_eq!(
        run_with_tags(
            "Check the old dashboard, never mind, open the trace view.",
            |_, tags| {
                for tag in &mut tags[..6] {
                    tag.action = C;
                }
            }
        ),
        "Open the trace view."
    );
    assert_eq!(
        run_with_tags("I was going to ask, sorry, let's ship it.", |_, tags| {
            for tag in &mut tags[..6] {
                tag.action = C;
            }
        }),
        "Let's ship it."
    );
    assert_eq!(
        run_with_tags(
            "Budget is forty thousand, actually no, fifty thousand.",
            |_, tags| {
                for tag in &mut tags[2..6] {
                    tag.action = C;
                }
            }
        ),
        "Budget is fifty thousand."
    );
    assert_eq!(
        run_with_tags(
            "The flight lands in Denver, uh, not Denver, Dallas.",
            |_, tags| {
                tags[4].action = C;
                tags[5].action = F;
                tags[6].action = C;
                tags[7].action = C;
            }
        ),
        "The flight lands in Dallas."
    );
    assert_eq!(
        run_with_tags(
            "Make the cancel button secondary, or rather ghost, in dark mode.",
            |_, tags| {
                tags[4].action = C;
                tags[5].action = C;
                tags[6].action = C;
            }
        ),
        "Make the cancel button ghost, in dark mode."
    );

    // Guard 2: Corrections never reach backward across `;` or `:`.
    assert_eq!(
        run_with_tags(
            "The patch fixes a race between the watcher and the writer; no API changes.",
            |_, tags| {
                tags[10].action = C;
                tags[11].action = C;
            }
        ),
        "The patch fixes a race between the watcher and the writer; no API changes."
    );
    assert_eq!(
        run_with_tags("Rollout summary: no config changes needed.", |_, tags| {
            tags[1].action = C;
            tags[2].action = C;
        }),
        "Rollout summary: no config changes needed."
    );
    // A self-correction strictly after `;` still deletes cleanly.
    assert_eq!(
        run_with_tags(
            "Check the logs; Tuesday, sorry, Wednesday works.",
            |_, tags| {
                tags[3].action = C;
                tags[4].action = C;
            }
        ),
        "Check the logs; Wednesday works."
    );
}

#[test]
fn parallel_coordination_and_epistemic_matrix_guards_keep_fluent_clauses_and_cut_stutters() {
    use Action::{DeleteFiller as F, DeleteRestart as R};

    // Guard 3: Parallel coordination ("once on [Friday and] once on, uh, Monday") stays whole,
    // including before `collapse_bridged_stutters` ("for [Friday and] for Monday").
    assert_eq!(
        run_with_tags(
            "I called twice, once on Friday and once on, uh, Monday.",
            |_, tags| {
                tags[5].action = R;
                tags[6].action = R;
                tags[9].action = F;
            }
        ),
        "I called twice, once on Friday and once on, Monday."
    );
    assert_eq!(
        run_with_tags("Schedule it for Friday and for Monday.", |_, tags| {
            tags[3].action = R;
            tags[4].action = R;
        }),
        "Schedule it for Friday and for Monday."
    );
    assert_eq!(
        run_with_tags(
            "Test either in staging or in production today.",
            |_, tags| {
                tags[2].action = R;
                tags[3].action = R;
                tags[4].action = R;
            }
        ),
        "Test either in staging or in production today."
    );
    assert_eq!(
        run_with_tags("Neither the client nor the server retries.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = R;
        }),
        "Neither the client nor the server retries."
    );

    // Guard 3 negatives: verbatim conjunction stutters and cut-off conjunction restarts still delete.
    assert_eq!(
        run_with_tags("we should and uh we should ship it.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = F;
        }),
        "We should ship it."
    );
    assert_eq!(
        run_with_tags("the build and the build is green.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = R;
        }),
        "The build is green."
    );
    assert_eq!(
        run_with_tags("Friday and, uh, let's do Monday.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = F;
        }),
        "Let's do Monday."
    );

    // Guard 4: Epistemic zero-complementizer matrix clauses stay whole.
    assert_eq!(
        run_with_tags("So I was thinking we could move it.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = R;
        }),
        "So I was thinking we could move it."
    );
    assert_eq!(
        run_with_tags("I was thinking we could move the standup.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
        }),
        "I was thinking we could move the standup."
    );
    assert_eq!(
        run_with_tags("We were hoping they would finish early.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
        }),
        "We were hoping they would finish early."
    );
    assert_eq!(
        run_with_tags("I was wondering that we might simplify it.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = R;
        }),
        "I was wondering that we might simplify it."
    );
    assert_eq!(
        run_with_tags("I was thinking I could help tomorrow.", |_, tags| {
            tags[2].action = R;
        }),
        "I was thinking I could help tomorrow."
    );

    // Guard 4 negatives: same-subject restarts and pause/filler-broken starts still delete.
    assert_eq!(
        run_with_tags("I was thinking I should wait until tomorrow.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = R;
        }),
        "I should wait until tomorrow."
    );
    assert_eq!(
        run_with_tags("I was thinking, uh, we should wait.", |_, tags| {
            tags[0].action = R;
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = F;
        }),
        "We should wait."
    );
}

#[test]
fn compound_scale_and_number_guard_prevents_half_formatted_numbers() {
    use super::decode::Span::{Begin as B, Inside as I, Outside as O};
    use super::itn::Kind::{Number, Unit};

    // Guard 5: Partial `<scale> and <ones/tens/ordinals>` never formats only one side.
    assert_eq!(
        run_with_tags("said three hundred and eighty dollars", |_, tags| {
            tags[1].span = B(Number);
            tags[2].span = I(Number);
        }),
        "said three hundred and eighty dollars"
    );
    assert_eq!(
        run_with_tags("in two thousand and twenty four", |_, tags| {
            tags[1].span = B(Number);
            tags[2].span = I(Number);
        }),
        "in two thousand and twenty four"
    );
    assert_eq!(
        run_with_tags("three hundred and eighty dollars", |_, tags| {
            tags[3].span = B(Number);
            tags[4].span = I(Number);
        }),
        "three hundred and eighty dollars"
    );
    assert_eq!(
        run_with_tags("move it to the twenty second", |_, tags| {
            tags[4].span = B(Number);
        }),
        "move it to the twenty second"
    );
    assert_eq!(
        run_with_tags("came to four hundred twelve dollars", |_, tags| {
            tags[4].span = B(Number);
            tags[5].span = I(Number);
        }),
        "came to four hundred twelve dollars"
    );
    assert_eq!(
        run_with_tags("under one hundred milliseconds", |_, tags| {
            tags[2].span = B(Unit);
            tags[3].span = I(Unit);
        }),
        "under one hundred milliseconds"
    );

    // Guard 5 negatives: fully tagged compounds and non-compound `and` clauses still format.
    assert_eq!(
        run_with_tags("said three hundred and eighty dollars", |_, tags| {
            tags[1].span = B(Number);
            tags[2].span = I(Number);
            tags[3].span = O;
            tags[4].span = B(Number);
            tags[5].span = I(Number);
        }),
        "said $380"
    );
    assert_eq!(
        run_with_tags("shipped three hundred and we celebrated", |_, tags| {
            tags[1].span = B(Number);
            tags[2].span = I(Number);
        }),
        "shipped 300 and we celebrated"
    );
    assert_eq!(
        run_with_tags("step one, two hundred milliseconds", |_, tags| {
            tags[2].span = B(Unit);
            tags[3].span = I(Unit);
            tags[4].span = I(Unit);
        }),
        "step one, 200 milliseconds"
    );
}

#[test]
fn stranded_single_pronoun_restarts_clean_up_without_touching_valid_subjects() {
    use Action::{DeleteCorrection as C, DeleteFiller as F, DeleteRestart as R};

    // Stranded bare subject pronoun before a fresh repair clause drops cleanly.
    assert_eq!(
        run_with_tags("I need you to you need to check the logs.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = R;
        }),
        "You need to check the logs."
    );
    assert_eq!(
        run_with_tags(
            "So I need you to, uh, you need to check the logs.",
            |_, tags| {
                tags[2].action = R;
                tags[3].action = R;
                tags[4].action = R;
                tags[5].action = F;
            }
        ),
        "So you need to check the logs."
    );
    assert_eq!(
        run_with_tags("We were going to they're handling it.", |_, tags| {
            tags[1].action = R;
            tags[2].action = R;
            tags[3].action = R;
        }),
        "They're handling it."
    );
    assert_eq!(
        run_with_tags(
            "Done. He wanted to, sorry, she can take over.",
            |_, tags| {
                tags[2].action = R;
                tags[3].action = R;
                tags[4].action = C;
            }
        ),
        "Done. She can take over."
    );

    // Safety cases: coordinated subjects, subordinators, filler-only pauses, and epistemic tags stay intact.
    assert_eq!(
        run_with_tags("Tom and I were going to we should wait.", |_, tags| {
            tags[3].action = R;
            tags[4].action = R;
            tags[5].action = R;
        }),
        "Tom and I we should wait."
    );
    assert_eq!(
        run_with_tags("If I needed to we can wait.", |_, tags| {
            tags[2].action = R;
            tags[3].action = R;
        }),
        "If I we can wait."
    );
    assert_eq!(
        run_with_tags("I, um, really like it.", |_, tags| {
            tags[1].action = F;
        }),
        "I, really like it."
    );
    assert_eq!(
        run_with_tags("It was, I think, ready.", |_, tags| {
            tags[1].action = R;
        }),
        "It I think, ready."
    );
}
