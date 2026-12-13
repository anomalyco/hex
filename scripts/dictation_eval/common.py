"""Errors, owner-only files, hashing, and small numeric helpers."""
from __future__ import annotations

import hashlib
import json
import math
import os
from pathlib import Path
from typing import Any, Mapping, Optional, Sequence


class EvalError(Exception):
    """A malformed corpus, observation, or collection input."""


def require(condition: bool, message: str) -> None:
    if not condition:
        raise EvalError(message)


def sha256_path(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def json_load(path: Path) -> Any:
    try:
        text = path.read_text(encoding="utf-8")
    except OSError as error:
        raise EvalError("no such file or unreadable file: {} ({})".format(path, error)) from error
    except UnicodeError as error:
        raise EvalError("{} is not UTF-8 text: {}".format(path, error)) from error
    try:
        return json.loads(text)
    except json.JSONDecodeError as error:
        raise EvalError("{} is not valid JSON: {}".format(path, error)) from error


def _restrict_descriptor(descriptor: int) -> None:
    # os.fchmod is POSIX-only; Windows opens the file for this user already.
    fchmod = getattr(os, "fchmod", None)
    if fchmod is not None:
        fchmod(descriptor, 0o600)


def owner_only_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    _restrict_descriptor(descriptor)
    with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
        handle.write(text)


def owner_only_append(path: Path):
    path.parent.mkdir(parents=True, exist_ok=True)
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    _restrict_descriptor(descriptor)
    return os.fdopen(descriptor, "ab")


def json_dump(path: Path, value: Any) -> None:
    owner_only_text(
        path, json.dumps(value, ensure_ascii=False, indent=2, sort_keys=False) + "\n"
    )


def jsonl_dump(path: Path, rows: Sequence[Mapping[str, Any]]) -> None:
    owner_only_text(
        path,
        "".join(
            json.dumps(row, ensure_ascii=False, sort_keys=False) + "\n"
            for row in rows
        ),
    )


def finite_number(value: Any) -> bool:
    return (
        isinstance(value, (int, float))
        and not isinstance(value, bool)
        and math.isfinite(value)
    )


def nonnegative_number(value: Any) -> bool:
    return finite_number(value) and value >= 0


def percentile(values: Sequence[float], fraction: float) -> Optional[float]:
    """Nearest-rank percentile, matching the Rust benchmarks."""
    if not values:
        return None
    ordered = sorted(values)
    index = max(0, min(len(ordered) - 1, math.ceil(len(ordered) * fraction) - 1))
    return float(ordered[index])


def ratio(numerator: float, denominator: float) -> Optional[float]:
    return None if denominator == 0 else numerator / denominator
