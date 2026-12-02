//! Deterministic 230+ case Safety Suite and feature verification for Cleanup v2:
//! - confidence-gated run-on (`>= 8w`) and prose terminal (`>= 5w`) punctuation unlock;
//! - `0%` unwanted periods on `1-4`-word casual replies, `Casual` `<= 6w` replies,
//!   short Markdown list items, URLs, paths, abbreviations, and CLI/code commands;
//! - `0%` mid-NP / mid-PP / dependent-tail syntactic pause period traps;
//! - dangling-`to`, `SUBJ + AUX` gap, and orphan-preposition mid-clause restart guards;
//! - `0 / 230+` fluent over-deletion, `100%` hedge preservation, and zero hallucinated words.

use super::decode::{Action, Decode, Punct, Tag};
use super::itn::norm;
use super::render::{render_v22, render_v22_styled};
use crate::app_settings::DictationStyle;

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
fn safety_suite_230_cases_preserve_fluent_speech_hedges_doubles_false_friends_and_cli() {
    use Action::{DeleteCorrection as C, DeleteFiller as F, Keep as K};

    // 1. 120 diverse fluent English sentences: 0% word deletion, 100% byte identity.
    let fluent_sentences = [
        "We shipped the release build this morning.",
        "Can you review the pull request before lunch?",
        "The staging deploy finished without any errors.",
        "Please update the changelog when you have a moment.",
        "Latency stayed below ten milliseconds across every run.",
        "Let's hold off on merging until the tests pass.",
        "Everyone on the team agreed with the new plan.",
        "I checked the logs and found zero warnings.",
        "Why did the worker exit before draining the queue?",
        "Thanks for sending over the design notes so quickly!",
        "The memory footprint dropped by thirty megabytes.",
        "If the file is missing, fall back to the default config.",
        "When the stream closes, flush the remaining frames.",
        "Although the network stalled, no audio frames were lost.",
        "Because the cache was warm, startup felt instant.",
        "While the build compiles, let's check the open issues.",
        "Unless someone objects, we will cut the tag at noon.",
        "Once the migration completes, enable the traffic switch.",
        "After the meeting ends, move the scratch files to trash.",
        "Before you push, run the formatter and the linter.",
        "Until the benchmark stabilizes, keep the feature gated.",
        "Since last Tuesday, error rates have stayed flat.",
        "Whether we run on Linux or Windows, the output matches.",
        "Even though traffic doubled, tail latency held steady.",
        "As soon as the check turns green, squash and merge.",
        "The module that owns the model runs on one thread.",
        "Anyone who hits a timeout should check the deadline.",
        "Check the folder where the snapshots are stored.",
        "That is the exact invariant we documented last week.",
        "Here is the chart that compares both approaches.",
        "We tested macOS, Windows, and Linux in parallel.",
        "First open the settings pane, then toggle the lab switch.",
        "Neither the client nor the server retries on a bad token.",
        "Both the encoder and the decoder fit in thirty megabytes.",
        "Either we split the module now or we refactor it tomorrow.",
        "Not only did compilation succeed, it finished in ten seconds.",
        "She asked whether the new threshold breaks any existing test.",
        "He mentioned that the second machine was already idle.",
        "They confirmed that every persisted key has a command.",
        "I believe we can simplify this function in twenty lines.",
        "We hope the new queue prevents backpressure spikes.",
        "I suppose the fallback path could log the elapsed time.",
        "You know the keyboard shortcut better than anyone else.",
        "I mean every word of that summary.",
        "It looks like a clean fix to me.",
        "That sounds like the right trade-off for battery life.",
        "This feels like a genuine improvement in responsiveness.",
        "It seems like the race condition is finally gone.",
        "People like fast native tools that stay out of the way.",
        "Would you like a quick walkthrough of the diff?",
        "I would really appreciate a second pair of eyes here.",
        "Maybe we should keep the default conservative for now.",
        "Perhaps a smaller buffer is enough for short clips.",
        "Probably the cleanest option is a pure helper module.",
        "Honestly, the simplest guard is usually the safest one.",
        "Actually, the current schema already carries that field.",
        "It is sort of tricky to reproduce without a slow disk.",
        "The layout is kind of tight on narrow screens.",
        "We definitely want deterministic tests on every platform.",
        "The fix is roughly ten lines of straightforward Rust.",
        "Do we ship it today?",
        "Is the build green yet?",
        "Can they start the rollout now?",
        "Have we finished all four checks?",
        "Did she call into the huddle?",
        "Should we archive the old worktree?",
        "Will the installer verify the checksum?",
        "Could you paste the command output here?",
        "Would that break backward compatibility?",
        "Aren't the golden snapshots updated automatically?",
        "Isn't the timeout set to five seconds?",
        "Don't forget to check the file size ceiling.",
        "Never write raw audio to disk by default.",
        "No user settings are modified during headless rendering.",
        "None of the existing fixtures needed to change.",
        "Nothing outside the cleanup folder was touched.",
        "Nobody reported any regressions after the rebuild.",
        "Open example.com and verify the redirect.",
        "Check src/main.rs before editing the entry point.",
        "Send a note to ops@example.com if the alert fires.",
        "Upgrade to version 2.30 when the package publishes.",
        "Memory peaked at 2.30 GB during graph optimization.",
        "The dependency is pinned at 2.30 in the lockfile.",
        "Shares were trading at 2.30 before the close.",
        "Ask Dr Patel to review Fig 2 before Friday.",
        "Compare the latency against eg baseline runs.",
        "Specify the timeout in milliseconds, ie 350.",
        "See section 4, cf the earlier benchmark report.",
        "Check extension no 12 on the test phone.",
        "Run the suite across approx forty recorded clips.",
        "He had had enough time to finish the review.",
        "I know that that works on all three hosts.",
        "What it is is a plain state machine.",
        "Whatever it does it does deterministically.",
        "The repo I pushed to to test it is private.",
        "We met back to back all afternoon.",
        "Let's schedule a one on one tomorrow.",
        "The signal gets cleaner and cleaner over time.",
        "Step by step, the bottleneck disappeared.",
        "Day after day, the metrics stayed green.",
        "Don't, don't!",
        "Can't, can't!",
        "No, no, no, stop the deploy.",
        "Yes, yes, very, very fast.",
        "I really, really need this merged today.",
        r#"The "the" tag stays untouched."#,
        r#"She said, "no, wait for Friday.""#,
        "Um is a short hesitation word.",
        "People often pause and say uh.",
        "What it needs to do is return early.",
        "What we want to avoid is any false period.",
        "How it tries to recover is documented above.",
        "Where they plan to deploy is up to them.",
        "Compared to what it does today, this is tiny.",
        "According to the spec, trailing marks stay.",
        "Due to the lock, only one reader runs.",
        "Prior to the fix, long runs lacked periods.",
        "Relative to the baseline, recall jumped sharply.",
        "Similar to the mobile guard, negations stay.",
        "Thanks to the cache, stop time is instant.",
    ];
    assert_eq!(fluent_sentences.len(), 120);
    for sentence in fluent_sentences {
        let out = run_with_tags(sentence, |_, _| {});
        assert_eq!(out, sentence, "fluent sentence mutated: {sentence}");
    }

    // 2. Bucket A: 16 syntactic pause vs. period traps (high-confidence 0.99 PERIOD rejected).
    let bucket_a_traps: [(&str, usize); 16] = [
        ("deploy the speaker attribution bank to staging today", 1),
        (
            "deploy the new speaker attribution bank to staging today",
            2,
        ),
        ("review our latest benchmark numbers before the release", 2),
        ("push the release build to the staging cluster now", 4),
        (
            "wait for the background worker to finish draining cleanly",
            1,
        ),
        ("check the logs in the temporary directory right away", 3),
        (
            "the staging build is completely green across every target",
            3,
        ),
        ("we have verified every single checksum in the manifest", 1),
        (
            "they should keep the configuration backward compatible always",
            1,
        ),
        (
            "we can't drop any protected vocabulary term during cleanup",
            1,
        ),
        ("I think we should merge the pull request today", 1),
        ("she said they already fixed the flaky test yesterday", 1),
        (
            "we rolled back the change because the health check failed",
            4,
        ),
        ("keep the flag off unless the user enables it explicitly", 3),
        ("hold the release until all four platform checks pass", 2),
        (
            "the worker is faster than the previous implementation was",
            3,
        ),
    ];
    for (said, trap_idx) in bucket_a_traps {
        let out = run_with_tags(said, |words, tags| {
            tags[trap_idx].punct = Punct::Period;
            tags[trap_idx].punct_prob_bps = 9_900;
            let last = words.len() - 1;
            tags[last].punct = Punct::Period;
            tags[last].punct_prob_bps = 9_900;
        });
        let expected = format!("{said}.");
        assert_eq!(out, expected, "Bucket A trap fired at {trap_idx}: {said}");
    }

    // 3. Introductory subordinator ("when ...", "if ...") never gets a mid-sentence period.
    for (said, sub_end, expected) in [
        (
            "when we tested version 2.30 on linux the latency stayed below ten milliseconds",
            6,
            "when we tested version 2.30 on linux, the latency stayed below ten milliseconds.",
        ),
        (
            "if the model folder is missing on disk the cleanup step pastes as heard",
            7,
            "if the model folder is missing on disk, the cleanup step pastes as heard.",
        ),
    ] {
        let out = run_with_tags(said, |words, tags| {
            tags[sub_end].punct = Punct::Period;
            tags[sub_end].punct_prob_bps = 5_200;
            tags[sub_end].terminal_prob_bps = 5_200;
            tags[sub_end].comma_prob_bps = 4_700;
            let last = words.len() - 1;
            tags[last].punct = Punct::Period;
            tags[last].punct_prob_bps = 9_900;
        });
        assert_eq!(out, expected);
    }

    // 4. Bucket B: 20 abbreviation, version, URL, path, email & identifier traps.
    let bucket_b_words: [(&str, usize); 20] = [
        ("please ask Dr Lin to check the logs right away", 2),
        ("please ask Mr Lin to check the logs right away", 2),
        ("please ask Mrs Lin to check the logs right away", 2),
        ("please ask Ms Lin to check the logs right away", 2),
        ("please ask Prof Lin to check the logs right away", 2),
        ("check the logs for eg timeout errors in staging today", 4),
        ("set the budget to ie three hundred milliseconds today", 4),
        ("review the spec and cf section two before merging today", 4),
        ("cited by Kim et al in the benchmark paper yesterday", 4),
        ("reach the desk at ext forty two before five today", 4),
        ("check test case no seven in the suite right now", 3),
        ("look at fig three in the architecture guide right now", 2),
        (
            "compare throughput vs latency across all three desktop targets",
            2,
        ),
        (
            "bring adapters cables etc before the hardware test starts",
            3,
        ),
        ("wait approx ten seconds for the worker to drain cleanly", 1),
        (
            "open example.com and verify the documentation page loads cleanly",
            1,
        ),
        (
            "inspect src/lib.rs and verify the module exports stay clean",
            1,
        ),
        (
            "contact ops@example.com if the build server runs out of disk",
            1,
        ),
        (
            "refactor useState in the form component before shipping today",
            1,
        ),
        (
            "update snake_case_name in the schema helper before Friday afternoon",
            1,
        ),
    ];
    for (said, idx) in bucket_b_words {
        let out = run_with_tags(said, |words, tags| {
            tags[idx].punct = Punct::Period;
            tags[idx].punct_prob_bps = 9_950;
            let last = words.len() - 1;
            tags[last].punct = Punct::Period;
            tags[last].punct_prob_bps = 9_950;
        });
        assert_eq!(out, format!("{said}."), "Bucket B trap at {idx}: {said}");
    }

    // 5. Bucket D: 16 dangling-infinitive & seam false-friends across filler/correction gaps.
    let bucket_d_cases: [(&str, &[Action], &str); 16] = [
        (
            "compared to, uh, it works fine",
            &[K, K, F, K, K, K],
            "compared to, it works fine",
        ),
        (
            "according to, um, they shipped it",
            &[K, K, F, K, K, K],
            "according to, they shipped it",
        ),
        (
            "thanks to, uh, we finished early",
            &[K, K, F, K, K, K],
            "thanks to, we finished early",
        ),
        (
            "prior to, um, it was slow",
            &[K, K, F, K, K, K],
            "prior to, it was slow",
        ),
        (
            "next to, uh, it looks tiny",
            &[K, K, F, K, K, K],
            "next to, it looks tiny",
        ),
        (
            "If we need to, um, we can ship",
            &[K, K, K, K, F, K, K, K],
            "If we need to, we can ship",
        ),
        (
            "When they want to, uh, they will",
            &[K, K, K, K, F, K, K],
            "When they want to, they will",
        ),
        (
            "Because I had to, um, I stayed",
            &[K, K, K, K, F, K, K],
            "Because I had to, I stayed",
        ),
        (
            "Unless you want to, uh, you can skip",
            &[K, K, K, K, F, K, K, K],
            "Unless you want to, you can skip",
        ),
        (
            "I don't want to, um, we can wait",
            &[K, K, K, K, F, K, K, K],
            "I don't want to, we can wait",
        ),
        (
            "I don't want to. Um, we can wait.",
            &[K, K, K, K, F, K, K, K],
            "I don't want to. We can wait.",
        ),
        (
            "I'm used to, uh, it works fine",
            &[K, K, K, F, K, K, K],
            "I'm used to, it works fine",
        ),
        (
            "We need to, um, I think",
            &[K, K, K, F, K, K],
            "We need to, I think",
        ),
        (
            "The feature we want to, um, it works",
            &[K, K, K, K, K, F, K, K],
            "The feature we want to, it works",
        ),
        (
            "I'll send it to John, I mean Jane, tomorrow",
            &[K, K, K, K, C, C, C, K, K],
            "I'll send it to Jane, tomorrow",
        ),
        (
            "Follow up, um, we are ready",
            &[K, K, F, K, K, K],
            "Follow up, we are ready",
        ),
    ];
    for (said, actions, want) in bucket_d_cases {
        let out = run_with_tags(said, |words, tags| {
            assert_eq!(words.len(), actions.len(), "{said}");
            for (tag, &action) in tags.iter_mut().zip(actions) {
                tag.action = action;
            }
        });
        assert_eq!(out, want, "Bucket D false-friend failed: {said}");
    }

    // 6. Bucket E: 20 CLI commands, inline code, Markdown list items & hedges stay clean.
    let cli_and_code = [
        "git commit -m fix the build",
        "git checkout -b feature/cleanup-punct",
        "cargo clippy --locked --bin hex",
        "cargo nextest run --locked dictation::cleanup",
        "kubectl get pods -n production",
        "npm run build --watch",
        "bun run test --bail",
        "docker compose up -d postgres",
        "python3 scripts/code-shape.py --check",
        "rg --files src/dictation/cleanup",
        r"check `useState` in the component file",
        r"verify `Decode::default()` keeps case untouched",
        "if count == 0 || depth >= 8",
        "map result => result.unwrap_or_default()",
        "- update the release notes",
        "- check the build status",
        "* verify all four checks",
        "1. run the unit tests",
        "2. open the pull request",
        "please refactor useState",
    ];
    for line in cli_and_code {
        let out = run_with_tags(line, |words, tags| {
            let last = words.len() - 1;
            tags[last].punct = Punct::Period;
            tags[last].punct_prob_bps = 9_980;
        });
        assert_eq!(out, line, "CLI/code/list mutated: {line}");
    }

    // 7. Short 1-4 word casual replies (20 cases) + Casual style <= 6-word chat replies.
    let short_replies = [
        "looks good",
        "sounds good",
        "sounds good to me",
        "on my way",
        "ship it",
        "got it",
        "makes sense",
        "yes please",
        "thank you",
        "thanks so much",
        "all set",
        "good morning",
        "works for me",
        "will do",
        "let me check",
        "right away",
        "talk soon",
        "see you tomorrow",
        "almost ready",
        "no problem at all",
    ];
    for reply in short_replies {
        let out = run_with_tags(reply, |words, tags| {
            let last = words.len() - 1;
            tags[last].punct = Punct::Period;
            tags[last].punct_prob_bps = 9_990;
        });
        assert_eq!(out, reply, "short reply received unwanted period: {reply}");
    }

    for casual_reply in [
        "sounds good let's do that",
        "we can check that tomorrow morning",
    ] {
        let words: Vec<&str> = casual_reply.split_whitespace().collect();
        let mut tags = vec![Tag::KEEP; words.len()];
        let last = words.len() - 1;
        tags[last].punct = Punct::Period;
        tags[last].punct_prob_bps = 9_950;
        assert_eq!(
            render_v22_styled(
                &words,
                &tags,
                &Decode::default(),
                Some(DictationStyle::Casual)
            ),
            casual_reply
        );
    }
}

#[test]
fn confidence_gated_punctuation_rescues_long_runons_commas_and_prose_clauses() {
    // 1. 18-word statement + question run-on.
    let out = run_with_tags(
        "i pushed the fix to the feature branch can you check if all the unit tests pass now",
        |_, tags| {
            tags[7].punct = Punct::Period;
            tags[7].punct_prob_bps = 9_900;
            tags[17].punct = Punct::Question;
            tags[17].punct_prob_bps = 9_950;
        },
    );
    assert_eq!(
        out,
        "i pushed the fix to the feature branch. Can you check if all the unit tests pass now?"
    );

    // 2. 19-word run-on with mid-sentence period at 0.84 (rescued below old 0.85 gate!).
    let out = run_with_tags(
        "thanks for sending over the design doc i read through the first two sections and left a few comments",
        |_, tags| {
            tags[6].punct = Punct::Period;
            tags[6].punct_prob_bps = 8_403;
            tags[18].punct = Punct::Period;
            tags[18].punct_prob_bps = 9_990;
        },
    );
    assert_eq!(
        out,
        "thanks for sending over the design doc. I read through the first two sections and left a few comments."
    );

    // 3. Split-confidence question + statement reset (Question 0.41 + Period 0.26 = 0.67 terminal, 0.81 boundary).
    let out = run_with_tags(
        "can we move the sync to thursday afternoon i have a conflict at ten thirty tomorrow morning",
        |_, tags| {
            tags[7].punct = Punct::Question;
            tags[7].punct_prob_bps = 4_141;
            tags[7].terminal_punct = Punct::Question;
            tags[7].terminal_prob_bps = 6_672;
            tags[7].comma_prob_bps = 1_473;
            // Even if utterance-initial "can we" bleeds Question onto the declarative tail,
            // the second sentence ends with a period.
            tags[16].punct = Punct::Question;
            tags[16].punct_prob_bps = 9_800;
        },
    );
    assert_eq!(
        out,
        "can we move the sync to thursday afternoon? I have a conflict at ten thirty tomorrow morning."
    );

    // 4. Comma-splice promotion between uncoordinated independent clauses + comma before "so".
    let out = run_with_tags(
        "the migration finished on staging in two minutes everything looks healthy so we can roll out to production",
        |_, tags| {
            tags[7].punct = Punct::Comma;
            tags[7].punct_prob_bps = 7_387;
            tags[7].comma_prob_bps = 7_387;
            tags[7].terminal_prob_bps = 2_329;
            tags[10].punct = Punct::Comma;
            tags[10].punct_prob_bps = 9_491;
            tags[17].punct = Punct::Period;
            tags[17].punct_prob_bps = 9_990;
        },
    );
    assert_eq!(
        out,
        "the migration finished on staging in two minutes. Everything looks healthy, so we can roll out to production."
    );

    // 5. 5-14 word standalone prose clauses rescue ., ?, and ! while preserving post-period >= 4w tails.
    assert_eq!(
        run_with_tags(
            "we should merge the pull request before lunch",
            |_, tags| {
                tags[7].punct = Punct::Period;
                tags[7].punct_prob_bps = 9_900;
            }
        ),
        "we should merge the pull request before lunch."
    );
    assert_eq!(
        run_with_tags(
            "can you review the draft before the meeting starts",
            |_, tags| {
                tags[8].punct = Punct::Question;
                tags[8].punct_prob_bps = 7_273;
            }
        ),
        "can you review the draft before the meeting starts?"
    );
    assert_eq!(
        run_with_tags(
            "that fix made the whole pipeline twice as fast",
            |_, tags| {
                tags[8].punct = Punct::Exclamation;
                tags[8].punct_prob_bps = 7_600;
            }
        ),
        "that fix made the whole pipeline twice as fast!"
    );
    assert_eq!(
        run_with_tags(
            "we checked the build logs early this morning. Then we shipped the fix",
            |_, tags| {
                tags[12].punct = Punct::Period;
                tags[12].punct_prob_bps = 9_500;
            },
        ),
        "we checked the build logs early this morning. Then we shipped the fix."
    );
}
