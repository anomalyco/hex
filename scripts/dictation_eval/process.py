"""Subprocess protocol for the locally built Hex binary.

The wire format is the production ControlResponse: a JSON object with a
`version` and a flattened `status`-tagged reply. The older nested `reply`
object is still accepted so an older local build can be compared.
"""
from __future__ import annotations

import json
import platform
import subprocess
import time
from pathlib import Path
from typing import Any, Mapping, Optional, Sequence, Tuple

from .common import EvalError, require


def monotonic_ms() -> float:
    return time.monotonic() * 1000.0


def supports_command(hex_path: Path, arguments: Sequence[str]) -> bool:
    """Whether this build accepts an offline command, without loading a model."""
    try:
        completed = subprocess.run(
            [str(hex_path), *arguments, "--help"],
            text=True,
            capture_output=True,
            timeout=20,
        )
    except (OSError, subprocess.TimeoutExpired):
        return False
    return completed.returncode == 0


def binary_mentions_fixture(path: Path) -> bool:
    """Refuse a build that has no HEX_AUDIO_FIXTURE before it opens a mic.

    The string is compiled into builds that support the fixture. A build that
    lacks it may ignore the variable and open a real device, which this harness
    must never risk.
    """
    needle = b"HEX_AUDIO_FIXTURE"
    overlap = len(needle) - 1
    tail = b""
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(4 * 1024 * 1024), b""):
            window = tail + chunk
            if needle in window:
                return True
            tail = window[-overlap:] if overlap else b""
    return False


def hex_version(path: Path) -> Optional[str]:
    try:
        completed = subprocess.run(
            [str(path), "--version"],
            text=True,
            capture_output=True,
            timeout=15,
        )
    except (OSError, subprocess.TimeoutExpired):
        return None
    text = (completed.stdout or completed.stderr).strip()
    return text.splitlines()[0] if text else None


def run(
    argv: Sequence[str],
    env: Mapping[str, str],
    timeout: float,
    input_text: Optional[str] = None,
) -> subprocess.CompletedProcess:
    try:
        return subprocess.run(
            list(argv),
            text=True,
            capture_output=True,
            input=input_text,
            timeout=timeout,
            env=dict(env),
        )
    except subprocess.TimeoutExpired as error:
        raise EvalError(
            "command timed out after {:.0f}s: {}".format(timeout, " ".join(argv))
        ) from error
    except OSError as error:
        raise EvalError("could not run {}: {}".format(argv[0], error)) from error


def cli(
    hex_path: Path,
    env: Mapping[str, str],
    arguments: Sequence[str],
    timeout: float,
    input_text: Optional[str] = None,
) -> subprocess.CompletedProcess:
    return run([str(hex_path), *arguments], env, timeout, input_text=input_text)


def reply(completed: subprocess.CompletedProcess, what: str) -> Mapping[str, Any]:
    try:
        payload = json.loads(completed.stdout)
    except json.JSONDecodeError:
        raise EvalError(
            "{} did not answer JSON (exit {}): {}{}".format(
                what,
                completed.returncode,
                completed.stderr.strip()[:400],
                completed.stdout.strip()[:400],
            )
        )
    require(isinstance(payload, dict), "{} JSON is not an object: {}".format(what, str(payload)[:400]))
    nested = payload.get("reply")
    if isinstance(nested, dict):
        return nested
    # ControlResponse flattens ControlReply with #[serde(flatten)], so the
    # production wire object carries "status" at the top level. Older dev
    # builds nested the same reply object under "reply"; accept both.
    if isinstance(payload.get("status"), str):
        return payload
    raise EvalError("{} JSON has no reply object: {}".format(what, json.dumps(payload)[:400]))


def wait_for_api(process: subprocess.Popen, workdir: Path, timeout: float) -> None:
    discovery = workdir / "data" / "local-api.json"
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if process.poll() is not None:
            log = workdir / "app.log"
            tail = ""
            if log.is_file():
                try:
                    tail = "\n".join(
                        log.read_text(encoding="utf-8", errors="replace").splitlines()[-20:]
                    )
                except OSError:
                    tail = ""
            raise EvalError(
                "Hex exited with {} before its local API was ready{}".format(
                    process.returncode, "\n" + tail if tail else ""
                )
            )
        if discovery.is_file():
            return
        time.sleep(0.1)
    raise EvalError("Hex did not publish local-api.json within {:.0f}s".format(timeout))


def wait_for_ready(hex_path: Path, env: Mapping[str, str], timeout: float) -> None:
    """Wait for the isolated copy, failing fast only on missing macOS grants.

    `status --json` reports `permissions.transcription_model` from the pinned
    receipt, but a macOS launch only needs the model file present. Treating a
    pending receipt as a TCC failure would abort a run that can transcribe;
    `dictation start` reports a genuinely missing model. Microphone and
    Accessibility are the only grants worth stopping for.
    """
    deadline = time.monotonic() + min(timeout, 20.0)
    last: Optional[str] = None
    tcc_missing = False
    while time.monotonic() < deadline:
        completed = cli(hex_path, env, ["status", "--json"], 10)
        if completed.returncode == 3:
            time.sleep(0.2)
            continue
        try:
            status_reply = reply(completed, "status")
        except EvalError as error:
            last = str(error)
            time.sleep(0.2)
            continue
        permissions = status_reply.get("permissions")
        if platform.system() != "Darwin":
            return
        if not isinstance(permissions, dict):
            last = "status has no permissions object yet"
            time.sleep(0.2)
            continue
        microphone = permissions.get("microphone")
        accessibility = permissions.get("accessibility")
        last = "microphone={}, accessibility={}, transcription_model={}".format(
            microphone,
            accessibility,
            permissions.get("transcription_model"),
        )
        if microphone == "ready" and accessibility == "ready":
            return
        if isinstance(microphone, str) or isinstance(accessibility, str):
            tcc_missing = True
            break
        time.sleep(0.2)
    if tcc_missing:
        raise EvalError(
            "Hex is waiting for setup ({}). Grant this binary Microphone and "
            "Accessibility in System Settings, then rerun. The harness never "
            "changes TCC grants.".format(last or "no status answer")
        )
    raise EvalError(
        "Hex did not report ready permissions within {:.0f}s ({}). The harness "
        "never changes TCC grants.".format(min(timeout, 20.0), last or "no status answer")
    )


def start_dictation(
    hex_path: Path, env: Mapping[str, str], timeout: float
) -> Mapping[str, float]:
    deadline = time.monotonic() + timeout
    last = "no answer"
    while time.monotonic() < deadline:
        sent = monotonic_ms()
        completed = cli(hex_path, env, ["dictation", "start", "--json"], 20)
        accepted = monotonic_ms()
        if completed.returncode == 3:
            last = (completed.stderr or completed.stdout).strip()
            time.sleep(0.25)
            continue
        try:
            start_reply = reply(completed, "dictation start")
        except EvalError as error:
            last = str(error)
            time.sleep(0.25)
            continue
        status = start_reply.get("status")
        if status == "done":
            return {"sent_ms": sent, "accepted_ms": accepted}
        code = start_reply.get("code") if status == "error" else None
        last = "{} {}".format(status, start_reply.get("message") or code or "")
        if code in ("not-ready", "busy", "starting", "listener-starting"):
            time.sleep(0.25)
            continue
        raise EvalError("dictation start refused: {}".format(last.strip()))
    raise EvalError("dictation start never became ready: {}".format(last.strip()))


def stop_dictation(
    hex_path: Path, env: Mapping[str, str], timeout: float
) -> Tuple[str, float, float]:
    started = monotonic_ms()
    completed = cli(hex_path, env, ["dictation", "stop", "--print", "--json"], timeout)
    final_ready = monotonic_ms()
    stop_reply = reply(completed, "dictation stop --print")
    if stop_reply.get("status") == "transcript" and isinstance(stop_reply.get("text"), str):
        return stop_reply["text"], final_ready - started, final_ready
    raise EvalError(
        "dictation stop --print answered {}: {}".format(
            stop_reply.get("status"),
            stop_reply.get("message") or stop_reply.get("code") or completed.stderr.strip(),
        )
    )


def quit_process(
    hex_path: Path, env: Mapping[str, str], process: subprocess.Popen
) -> None:
    try:
        cli(hex_path, env, ["quit", "--force", "--json"], 15)
    except EvalError:
        pass
    try:
        process.wait(timeout=10)
    except subprocess.TimeoutExpired:
        process.terminate()
        try:
            process.wait(timeout=5)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=5)
