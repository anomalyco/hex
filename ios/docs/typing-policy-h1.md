# English typing policy verification

## The policies reduce errors without adding a new model

The English iOS gate replays 2,000 held-out sentences, 13,870 reference words and
4,689 raw noisy word errors through `FullKeyboardEngine`. These runs use the same
bundled iOS `en.hextm`, simulator runtime (iOS 27) and input geometry.

| Configuration | Noisy errors | WER | Clean false changes | Clean change rate |
| --- | ---: | ---: | ---: | ---: |
| Before | 613 | 4.41961% | 49 | 0.35328% |
| New guards, seven-nat real-word margin | 571 | 4.11680% | 14 | 0.10094% |
| New guards, conditional 5.5-nat margin | 568 | 4.09517% | 14 | 0.10094% |

The conditional margin removes three additional noisy errors with identical clean
false-change counts. Both critical cases pass. The final result clears the stricter
0.35% ceiling (at most 48 changes), not just the existing gate script's 0.5% ceiling.
Lowercase replay capitalization remains a separate metric; these guards do not
attempt to improve it.

## Token shape and explicit Shift supply independent evidence

`AutocorrectEngine+TokenPolicy.swift` owns token inspection. Whitespace-delimited
technical chunks, including URL queries, handles, dotted names, underscores,
digits, flags and code backticks, cannot expose a trailing fragment to correction.
Existing all-caps and mixed-case guards remain. Exact center taps protect unknown
title-case names and a lowercase identifier's initial letter from deletion;
ordinary spelling and missed-space repairs remain available.

A missed-space Shift split requires one lowercase prefix of at least two letters,
a unigram cost no greater than ten nats, and a title-case proper-name suffix or
`I`. It is rejected at an attached code/operator boundary. Ordinary code nouns
such as `Data`, `View`, `Model` and `Name` do not qualify as names.

`en.names` is a byte-identical copy of the existing
`android/app/src/main/assets/typing/en.capitals` capitalization-share table:
20,581 rows, 236,102 bytes, SHA-256
`f56f6e2f834bcac12f8363968c03587f9c28af6328fb10b4c457a8391753bfe5`.
It is memory-mapped through `HexWordList`; a share of at least 90% supplies name
evidence (including names with a lowercase dictionary sense). Its separate
extension deliberately avoids changing `SystemTextChecker.ownWords` behavior.
`AutocorrectEngine.hasTwoLetterNameEvidence` also checks `en.names` (alongside
the typing model and the user's own terms) so `UITextChecker`'s title-case
acceptance alone does not mark a two-letter token known or capitalise it.
When both taps of an unknown two-letter token are precise geometric hits
(`TypingDecoder.arePrecise`, within `0.25` key pitch of unshifted keycap
centres), `suggestionSearch` retains the real-word seven-nat margin without
applying title-case capitalisation.
Refresh it from the existing Android corpus output, never from evaluation answers.

Unknown title-case possessives require a known proper-name stem. Whole words in
the dictionary, model, name table or personal vocabulary win. UIKit accepts
invented capitalized plurals, so lowercase validity and exact title-case spelling
guesses distinguish attested names such as `Lukas` from `Marys`. Ambiguous `-ians`
nationality plurals stay literal. `Marys`, `Melanies` and `Vladimirs` restore the
apostrophe; `Toms` deliberately stays because `toms` is an attested plural.

## A shifted pronoun waits for both tap and following-word evidence

Only uppercase `J`, `O`, `U` or `K` on English QWERTY can become `I`. The original
tap must be displaced at least 0.2 key pitches from its literal center, within
0.85 pitches of `I`, and no more than 0.35 pitches farther from `I` than the
literal. A lowercase predicate and attested `I` bigram must confirm it on the
following Space. Initials, exact center taps and punctuation commits stay literal.
The existing retroactive proxy checks, explicit-keep suppression and undo apply.

## The relaxed real-word margin has narrow eligibility

The seven-nat default remains for capitalized, short, neutral-context and personal
words. The 5.5-nat exception requires an explicit English bigram, at least three
nats of language-model gain, one same-length letter substitution, non-center taps,
and at most 1.5 nats of spatial disadvantage at the changed letter. Both the main
decision and baseline-center confirmation apply the same rule.

Existing context groups already repair `Were demanding` and `Its like` at a
sentence start and preserve `Were you`, `Were the`, `Well done` and `Its color`.
Modal verbs and infinitival `to` now block a following finite contraction, keeping
`will wed her` literal instead of changing it to `will we'd her`.
No new `to/too`, `lose/loose` or `form/from` context-only groups were added:
the new margin requires touch evidence, and existing retroactive transposition
repair already handles `form/from` when its two-sided evidence clears the gate.

## Verification uses held-out inputs and targeted regression tests

`TypingPolicyH1Tests` covers the rules, negative identifier/name traps, shifted
pronoun Space-versus-punctuation commits and undo. Existing autocorrect,
precision and retroactive-repair tests also pass: 116 targeted XCTest cases,
zero failures, followed by both gate replays.

The optional `TypingPolicyStrataTests` reads `tools/typing-lm/eval-suites/` without
modifying it. It measures the focus token's Space decision and following-word
revision at exact key centers, scored case-insensitively like the quality gate,
not a full-field touch replay (existing spellings such as `sqlite` → `SQLite` remain):

| Stratum | Correct focus outputs |
| --- | ---: |
| False-correction traps | 215 / 215 |
| Missed-space cases and compound traps | 210 / 210 |
| Contested context | 101 / 225 |

All 40 mixed/snake-case traps stay literal. These focus-level counts are not
directly comparable to another platform's whole-field replay.

Run XCTest only through `hivemind run --kind xcode-test`. Prepare/replay/score with
`ios/scripts/typing-gate.py run <output> en --destination "id=$SIM_UDID"` on the
leased worker. Set `TEST_RUNNER_HEX_TYPING_GATE_CONTEXT_MARGIN=7` for the margin
ablation. Strata replay takes `TEST_RUNNER_HEX_H1_SUITES=<suite directory>` and
`TEST_RUNNER_HEX_H1_OUTPUT=<report.json>`. The source privacy audit and
`python3 scripts/code-shape.py` pass; the binary privacy audit was not run.
