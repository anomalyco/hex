# Blood Hex Annotate Eval Suite

Persistent, private-data-free, 3-track pure-Blood evaluation suite for Blood Hex Annotate (Blood `0.0.23`, `pkg/image` pinned in `package.lock`, no `.Net` capability; optional live HTTP calls shell out to `curl`).

## Privacy & Storage Rules

- **Code only in git.** Never commit real `.hexannotation` bundles, transcripts, bundle IDs, window titles, URLs, usernames, home-directory paths, or screenshots.
- **Private outputs live outside git** in `~/.local/share/blood-hex-evals/` (mode `0700`, files `0600`; override with `BLOOD_HEX_EVALS_DIR` or `--out`). Never write persistent eval artifacts to `/tmp` or push them to shared dashboards.
- **Stdout is aggregate-only.** Every CLI prints counts, percentages, token estimates, and costs — never transcripts or bundle IDs.
- **Read-only on real bundles.** None of these scripts modify or delete any `.hexannotation` or `.scrawl` bundle.
- **Allowed model routes only.** `media.blood` blocks all `*-free` models plus any comma-separated route prefixes configured in `ANNOT_EVAL_BLOCKED_PREFIXES` so private captures are never sent to free-tier or disallowed endpoints.

## Quick Start

Run from `evals/annotate/` (standalone Blood package; `blood pkg fetch` pulls the locked `pkg/image` dependency if not already cached):

```sh
# 0. Self-tests (100% synthetic fixtures, zero network calls)
blood test

# 1. Index local .hexannotation bundles -> ~/.local/share/blood-hex-evals/manifest.json
blood run -- index
# Optional: --roots <dir1,dir2> --out <dir> --seed 20261224 --skip-screen-diff

# 2. Track 1 — Deterministic alignment, dedup, codec & sheet-geometry ($0)
blood run -- track1
# Optional: --codecs png,png-or-jpeg88,jpeg90,webp,webp82-via-png --ref-words <json> --skip-codecs

# 3. Track 2 — VLM comprehension & token-Pareto (start with --dry-run!)
# Requires --models/--model (or ANNOT_EVAL_MODEL; ANNOT_EVAL_SCREEN_MODEL for --screen)
# and --judge (or ANNOT_EVAL_JUDGE_MODEL). Optional: ANNOT_EVAL_BLOCKED_PREFIXES, ANNOT_EVAL_TOKENIZER.
export ANNOT_EVAL_MODEL=provider-a/model-a,provider-b/model-b
export ANNOT_EVAL_JUDGE_MODEL=provider-b/model-b,provider-a/model-a
blood run -- track2 --dry-run
blood run -- track2 --dry-run --screen --limit 16 --model provider-a/model-a --judge provider-b/model-b
blood run -- track2 --dry-run --arms A0_bh_current,A1_rh_parity,A4_lazy_prompt \
  --models provider-a/model-a,provider-b/model-b \
  --judge provider-b/model-b,provider-a/model-a

# 4. Track 3 — Routing eval (deterministic + optional Jev)
blood run -- track3 --dry-run
blood run -- track3 --arms BH_ladder,BH_weigh   # $0 deterministic baseline
```

Subcommand aliases `track1-align`, `track2-vlm`, and `track3-route` are also accepted, and you can build a standalone binary with `blood build annotate_evals.main -o annotate-evals`.

### Live Runs (Track 2 & Track 3)

- **Track 2 live:** requires a private 2-family ground-truth file at `~/.local/share/blood-hex-evals/gt.json` (or `--gt <path>`), optional pre-rendered arm payloads (`--rendered <dir>`), and `OPENCODE_API_KEY` (plus optional `OPENCODE_GATEWAY_URL`). Omit `--dry-run` to execute.
  - Solvers run in **tool-enabled mode** with `read_frame(n)` and `read_manifest()`, so `total_input_tokens` includes every zoomed frame the model actually opens.
  - Judges are **blind** (arm IDs and solver names stripped, arm order shuffled per case) and **cross-family** by default: routes are grouped by their `provider/` prefix (before `/`), so a family never grades itself unless `--allow-same-family` is passed.
  - Composite score: `clamp(0.45·legibility + 0.35·referent + 0.20·intent − 0.20·hallucination, 0, 1)`.
- **Track 3 live:** requires `OPENCODE_API_KEY` (and optional `JEV_ENDPOINT`) for Jev arms (`jev-1.13-v1`, `jev-1.13-v2-img`, `jev-1.14-v1`). Default reps: `2` normal + `1` shuffled candidate order (`--normal-reps`, `--shuffled-reps`). Uses `SEND_AT=0.88`, `MARGIN_AT=0.30`, `SEND_FITS_AT=0.30`, `OFFER_AT=0.50`, `NO_FIT_AT=0.20`, `MAX_TARGETS=20`, `3000 ms` timeout.

### Track 1 Image & Tokenizer Details

- **OpenCode `photon-normalize` parity:** matches `2000×2000` max dimensions, `5 MiB` max base64, `384 KiB` base64 (`288 KiB` = `294,912` raw bytes) PNG passthrough, `256×256` small-PNG passthrough, `64×64` alpha `< 250` (`> 5%`) transparency check, and opaque PNG → JPEG Q80 replacement (only when strictly smaller in base64). For stored `.webp` sheets, Track 1 reports both direct `image/webp` wire bytes and Rust Hex `#4035` `WebP → PNG → JPEG Q80` inline-send bytes.
- **Image dependencies:** full-resolution blank-pixel stats, 64×36 luma screen diffs, PNG/JPEG/WebP decoding, Lanczos resizing, and in-memory PNG/JPEG codec comparisons all run in pure Blood via `pkg/image` (no Python or Pillow). `cwebp` is optional and enables lossy `webp` (Q88) and `webp82-via-png` in an auto-cleaned `0700` temp dir (`pkg/image` currently encodes lossless VP8L only).
- **Token estimators** (select in Track 2 via `--tokenizer` or `ANNOT_EVAL_TOKENIZER`, default `patch28`):
  - `patch28`: `⌈w/28⌉ × ⌈h/28⌉` (max `2,576 px`, `4,784` tok; `patch28_standard`: max `1,568 px`, `1,568` tok)
  - `patch32`: `⌈⌈w/32⌉ × ⌈h/32⌉ × 1.2⌉` (max `2,500` patches / `3,000` tok)
  - `flat`: `1,120` tok/image default (`280` low / `560` med / `2,240` ultra-high)

## Go / No-Go Thresholds

| Track | Gate |
|---|---|
| **Track 1 — Alignment & invariants** | `0.0%` unbound marks; `0%` cross-screen smear; `100%` monotonic `words[]`; median `\|Δt0\| ≤ 120 ms` (p90 `≤ 250 ms`); `DP_deictic` ≥ `RH_said_per_kf` + `≥ 5 pp` clause/deictic accuracy, `≤ 2%` swap rate; wasted blank px `< 12%`; OCR retention `≥ 0.95` vs PNG. |
| **Track 2 — VLM Pareto** | Winning arm beats `A0_bh_current` by `≥ +15 pp` per-mark referent accuracy on dense cases; non-inferior to `A1_rh_parity` (paired 95% CI lower bound `≥ −2 pp`) on referent, intent, and legibility across all 3 model families; `≥ 30%` lower total input tokens (including tool-read `frames/`) vs `A1` in tool mode; hallucination rate no worse than `A1`; `A5_cond_hero` / `A6_plus_ax` / `libwebp` ship only if they beat `A4_lazy_prompt` by `≥ +3 pp` referent/legibility (or `> 40%` wire KB for WebP) at acceptable token cost. |
| **Track 3 — Routing** | `8/8` sanitized router fixtures pass; `jev-1.13-v1` matches Rust Hex (`≥ 72%` top-1, `≥ 94%` offer hit, **wrong auto-send `≤ 3.3%`**, p95 `< 1,500 ms`); `jev-1.13-v2-img` only if wrong auto-send drops `≥ 1 pp` with explicit opt-in. |

## Historical Baselines (Reference Only, Zero Private Data)

### 2026-12-05 — Crucible `r_01m945a7p79c1n7awjzka5dede` (`hex-annotate-context-pareto`)

16 stratified captures × 5 arms = 80 trials (13 strictly paired, 7 dense 6–8 KF; single-family solver and grader; single-turn, no `read_frame` tool; `score = 0.45·legibility + 0.35·grounding + 0.20·intent`):

| Arm | Paired Score (n=13) | Legib / Grnd / Intnt | Paired InTok | Dense Score (n=7) | Dense InTok | Sc/kTok | Wire KB |
|---|---:|---:|---:|---:|---:|---:|---:|
| `A_current_sheet` (1 PNG, all KFs) | 0.973 | 1.000 / 0.923 / 1.000 | 1,914 | 0.950 | 2,010 | 0.511 | 558.3 |
| `B_smart_single_sheet` (1 WebP Q85, cap ≤4) | 0.952 | 1.000 / 0.885 / 0.962 | 1,889 | 0.911 | 2,017 | 0.509 | 62.9 |
| `C_strip_plus_hero` (1–2 WebP Q80/90) | 0.987 | 1.000 / 0.962 / 1.000 | 2,763 | 0.975 | 3,176 | 0.382 | 75.8 |
| `D_overview_plus_crops` (2–5 WebP Q80/90) | 0.987 | 1.000 / 0.962 / 1.000 | 5,134 | 0.975 | 6,488 | 0.259 | 188.1 |
| `E_crops_only` (1–2 WebP Q90, no overview) | 0.792 | 0.846 / 0.692 / 0.846 | 2,670 | 0.614 | 3,023 | 0.326 | 96.5 |

*Caveats:* single-family judge, ceiling-saturated on simple/medium (all `1.000`), flat per-image tokenizer only, confounded arms, and no `read_frame` tool or `photon-normalize` pass.

### 2026-11-24 — DUMBER Jev Routing (1,080 trials, 60 captures, 55 user-chosen)

| Cell | Top-1 (all / chosen) | Wrong Auto-Send | Auto-Send Prec. | Offer Hit | Order Flip | p50 ms | $/call |
|---|---:|---:|---:|---:|---:|---:|---:|
| `baseline:jev-1.13` / `1.14` | 68.3/70.9% vs 50.0/52.7% | 3.3% / 3.3% | 88.9% / 86.7% | 89.5% / 92.1% | 25.0% / 28.3% | 222 / 227 | $0.000097 |
| `v1:jev-1.13` / `1.14` | 72.5/75.5% vs 64.2/68.2% | 4.2% (2.7% chosen) / 3.3% | 89.6% / 90.5% | 95.3% / 89.7% | 18.3% / 11.7% | 221 / 229 | $0.000095 |
| `v2_img:jev-1.13` / `1.14` | 73.3/76.4% vs 63.3/67.3% | 1.7% / 4.2% | 95.8% / 87.2% | 92.9% / 88.1% | 11.7% / 15.0% | 402 / 386 | $0.000180 |