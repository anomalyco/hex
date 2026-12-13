#!/usr/bin/env python3
"""Score Hex dictation and cleanup output against a checked-in reference corpus.

This is the one-command, zero-dependency entrypoint. The implementation lives
in `scripts/dictation_eval/` so each module stays reviewable; Python's standard
library is the only dependency.

  validate       validate a corpus manifest
  score          score JSONL observations into JSON + Markdown
  ingest-events  merge wall-clock Hex event timings as offline estimates
  self-test      deterministically score the checked-in synthetic sample
  collect        drive an offline local Hex interface (asr, cleanup, final)

The final collector starts an isolated local Hex with `HEX_AUDIO_FIXTURE`, then
runs `dictation start` and `dictation stop --print`. It never pastes, opens a
microphone, downloads a model, or touches user data. Its
fixture-end -> final-text estimate is measured on the harness's monotonic clock
and is reported separately from any observed paste latency and from ASR or
cleanup diagnostics.
"""
from __future__ import annotations

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

# Older callers (including the harness's own first tests) loaded this file as
# a module named "dictation_eval". Free that name so the package can load;
# then re-export its helpers on this module for the same callers.
if __name__ == "dictation_eval":
    sys.modules.pop(__name__, None)

from dictation_eval.cli import main  # noqa: E402

if __name__ != "__main__":
    import dictation_eval as _package

    for _name in dir(_package):
        if not _name.startswith("__"):
            globals()[_name] = getattr(_package, _name)

if __name__ == "__main__":
    raise SystemExit(main())
