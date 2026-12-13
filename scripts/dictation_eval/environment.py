"""Isolated data roots, model seeding, and fixture WAV preparation."""
from __future__ import annotations

import json
import os
import platform
import shutil
import time
import wave
from pathlib import Path
from typing import Dict, List, Mapping, Optional, Sequence

from .common import EvalError, owner_only_text, require
from .corpus import Case, Corpus

ASR_MODEL = "parakeet-unified-en-0.6b-Q8_0.gguf"
VAD_MODEL = "silero-vad-v6.2-F32.gguf"
MODEL_RECEIPTS = (ASR_MODEL + ".verified.json", VAD_MODEL + ".verified.json")
FIXTURE_END_MARGIN_MS = 50.0
# The fixture appends 1.5 s of silence before looping. Stop before that.
FIXTURE_LOOP_GUARD_MS = 1000.0


def resolve_hex(value: str) -> Path:
    path = Path(value).expanduser().resolve()
    require(path.is_file(), "no Hex binary at {}".format(path))
    require(os.access(path, os.X_OK), "Hex binary is not executable: {}".format(path))
    return path


def link_or_copy(source: Path, destination: Path) -> None:
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.exists():
        return
    try:
        os.link(source, destination)
    except OSError:
        shutil.copy2(source, destination)


def link_models(source: Path, destination: Path) -> Dict[str, bool]:
    """Link the default model, detector, and cleanup folders.

    cleanup-v3 is the production default. cleanup-v2 stays available for an
    older local install; its caller must pass HEX_CLEANUP_V2_DIR explicitly
    because production no longer looks there by default.
    """
    destination.mkdir(parents=True, exist_ok=True)
    for name in (ASR_MODEL, *MODEL_RECEIPTS, VAD_MODEL):
        candidate = source / name
        if candidate.is_file():
            link_or_copy(candidate, destination / name)
    linked = {"cleanup-v3": False, "cleanup-v2": False}
    for folder in ("cleanup-v3", "cleanup-v2"):
        cleanup = source / folder
        if not cleanup.is_dir():
            continue
        linked[folder] = True
        for root, directories, files in os.walk(cleanup):
            relative = Path(root).relative_to(cleanup)
            target_root = destination / folder / relative
            target_root.mkdir(parents=True, exist_ok=True)
            for directory in directories:
                (target_root / directory).mkdir(parents=True, exist_ok=True)
            for name in files:
                link_or_copy(Path(root) / name, target_root / name)
    return linked


def discover_models() -> Optional[Path]:
    candidates = []
    seed = os.environ.get("HEX_SEED_MODELS")
    if seed:
        candidates.append(Path(seed).expanduser())
    home = Path.home()
    candidates.extend(
        [
            home / "Library" / "Application Support" / "hex" / "models",
            Path(os.environ.get("XDG_DATA_HOME") or (home / ".local" / "share"))
            / "hex"
            / "models",
        ]
    )
    if os.environ.get("HEX_APPLICATION_SUPPORT_DIR"):
        candidates.append(
            Path(os.environ["HEX_APPLICATION_SUPPORT_DIR"]).expanduser() / "models"
        )
    if os.environ.get("LOCALAPPDATA"):
        candidates.append(Path(os.environ["LOCALAPPDATA"]) / "hex" / "models")
    if os.environ.get("APPDATA"):
        candidates.append(Path(os.environ["APPDATA"]) / "hex" / "models")
    for candidate in candidates:
        if (candidate / ASR_MODEL).is_file():
            return candidate.resolve()
    return None


def models_directory(value: Optional[str]) -> Path:
    if value:
        path = Path(value).expanduser().resolve()
        if (path / "models").is_dir():
            path = path / "models"
        require(path.is_dir(), "no model directory at {}".format(path))
        return path
    discovered = discover_models()
    if discovered is None:
        raise EvalError(
            "no local Hex models found; pass --models <hex models folder> or "
            "set HEX_SEED_MODELS. Nothing is downloaded."
        )
    return discovered


def base_environment(workdir: Path, fixture: Optional[Path] = None) -> Dict[str, str]:
    data = workdir / "data"
    home = workdir / "home"
    for directory in (data, home, workdir / "hf-cache"):
        directory.mkdir(parents=True, exist_ok=True)
    env = dict(os.environ)
    for inherited in list(env):
        if (
            inherited.startswith("HEX_")
            or inherited.startswith("WGPU_")
            or inherited.startswith("RUNE_")
            or inherited in ("HF_HOME", "HF_ENDPOINT", "RUST_LOG")
        ):
            env.pop(inherited, None)
    env.update(
        {
            "HEX_APPLICATION_SUPPORT_DIR": str(data),
            "HEX_DISABLE_UPDATES": "1",
            "HOME": str(home),
            "USERPROFILE": str(home),
            "APPDATA": str(home / "AppData" / "Roaming"),
            "LOCALAPPDATA": str(home / "AppData" / "Local"),
            "XDG_DATA_HOME": str(home / ".local" / "share"),
            "XDG_CONFIG_HOME": str(home / ".config"),
            "XDG_CACHE_HOME": str(home / ".cache"),
            "HF_HUB_CACHE": str(workdir / "hf-cache"),
        }
    )
    if fixture is not None:
        env["HEX_AUDIO_FIXTURE"] = str(fixture)
    else:
        env.pop("HEX_AUDIO_FIXTURE", None)
    return env


def cleanup_v3_pin() -> str:
    # Pinned cleanup tagger artifacts in src/dictation/cleanup/model.rs.
    if platform.system() == "Darwin":
        return "7fe0c6d2d0330ad0ed7ceaf82c518cef4c04b12b28dfd12490a7dca9cdc1f603"
    return "e8e468e3e36b45a0c62f6aab136a49ecb0de451e43690f02bffe5303140c42ce"


def cleanup_v3_ready(folder: Path) -> bool:
    try:
        # Production compares the exact file contents; it never trims.
        pin_text = (folder / ".pin").read_text(encoding="utf-8")
    except OSError:
        return False
    if pin_text != cleanup_v3_pin():
        return False
    if not (folder / "tokenizer.json").is_file():
        return False
    if not (folder / "runtime.json").is_file():
        return False
    if platform.system() == "Darwin":
        return (folder / "CleanupTaggerV3.mlpackage").is_dir()
    return (folder / "cleanup_tagger_v3.int8.onnx").is_file()


def cleanup_v2_ready(folder: Path) -> bool:
    """Whether production can load a schema-2 folder from HEX_CLEANUP_V2_DIR."""
    if not (folder / "tokenizer.json").is_file():
        return False
    if platform.system() == "Darwin":
        return (folder / "CleanupTaggerV2.mlpackage").is_dir()
    return (folder / "cleanup_tagger_v2.int8.onnx").is_file() or (
        folder / "cleanup_tagger_v2.onnx"
    ).is_file()


def _settings_document() -> Mapping[str, object]:
    return {
        "enable_on_launch": True,
        "release_microphone_while_idle": True,
        "sound_effects": False,
        "show_dock_icon": False,
        "dictation_hotkey": {"keys": [{"code": 80, "label": "F19"}]},
        "paste_last_hotkey": None,
        "capture": {
            "enabled": True,
            "hotkey": {"keys": [{"code": 79, "label": "F18"}]},
        },
        # A fresh settings file is not a pre-identity file. Recording every
        # current migration keeps the macOS copy out of the identity-recheck
        # onboarding path (perf seeds do the same).
        "migrations": [
            "streaming-english-model",
            "annotate-on-by-default",
            "anomaly-hex-identity",
            "meeting-retention-default",
            "meeting-summaries-choice",
            "meeting-labs-settings",
            "yearly-stats-merge",
            "scrawl-capture-settings",
            "scrawl-routing-settings",
        ],
    }


def prepare_data_root(
    workdir: Path, models: Optional[Path] = None, require_cleanup: bool = False
) -> Dict[str, str]:
    data = workdir / "data"
    data.mkdir(parents=True, exist_ok=True)
    owner_only_text(
        data / "settings.json", json.dumps(_settings_document()) + "\n"
    )
    marker = data / "onboarding-complete"
    if not marker.exists():
        marker.write_bytes(b"")
    require(
        not require_cleanup or models is not None,
        "final mode needs a models directory to verify a cleanup bundle",
    )
    linked = {"cleanup-v3": False, "cleanup-v2": False}
    v3_ready = False
    v2_ready = False
    if models is not None:
        linked = link_models(models, data / "models")
        v3 = data / "models" / "cleanup-v3"
        v2 = data / "models" / "cleanup-v2"
        v3_ready = linked["cleanup-v3"] and cleanup_v3_ready(v3)
        v2_ready = linked["cleanup-v2"] and cleanup_v2_ready(v2)
        if require_cleanup:
            require(
                linked["cleanup-v3"] or linked["cleanup-v2"],
                "models folder has neither cleanup-v3 nor cleanup-v2; refusing "
                "to start a copy that would download a cleanup model",
            )
            if not (v3_ready or v2_ready):
                if linked["cleanup-v3"] and not linked["cleanup-v2"]:
                    raise EvalError(
                        "cleanup-v3 is incomplete; refusing to start a copy that "
                        "would download or skip cleanup"
                    )
                if linked["cleanup-v2"] and not linked["cleanup-v3"]:
                    raise EvalError(
                        "cleanup-v2 is incomplete; refusing to start a copy that "
                        "would download or skip cleanup"
                    )
                raise EvalError(
                    "cleanup-v3 and cleanup-v2 are incomplete; refusing to start "
                    "a copy that would download or skip cleanup"
                )
    env = base_environment(workdir)
    if require_cleanup and v2_ready and not v3_ready:
        env["HEX_CLEANUP_V2_DIR"] = str(data / "models" / "cleanup-v2")
    return env


def make_fixture(source: Path, destination: Path) -> float:
    """Copy a PCM WAV to mono, append 1.5 s of silence, return source seconds.

    The returned duration is the annotated fixture end: the source audio
    without the appended silence. The collector adds that silence so a stop
    command has time to land before the fixture loops.
    """
    try:
        reader = wave.open(str(source), "rb")
    except (wave.Error, EOFError) as error:
        raise EvalError("{} is not a readable WAV: {}".format(source, error)) from error
    with reader:
        channels = reader.getnchannels()
        width = reader.getsampwidth()
        rate = reader.getframerate()
        frames = reader.getnframes()
        compression = reader.getcomptype()
        require(
            compression == "NONE" and width in (1, 2, 3, 4),
            "{} must be uncompressed PCM WAV (got {} / {} bytes)".format(
                source, compression, width
            ),
        )
        payload = reader.readframes(frames)
    require(channels >= 1 and rate > 0 and frames > 0, "{} holds no audio".format(source))
    frame_size = channels * width
    output = bytearray()
    for start in range(0, len(payload), frame_size):
        frame = payload[start : start + frame_size]
        if channels == 1:
            output.extend(frame)
            continue
        samples = []
        for channel in range(channels):
            raw = frame[channel * width : (channel + 1) * width]
            samples.append(int.from_bytes(raw, "little", signed=width > 1))
        value = int(sum(samples) / channels)
        output.extend(int(value).to_bytes(width, "little", signed=width > 1))
    silence_frames = int(rate * 1.5)
    silent_sample = b"\x80" if width == 1 else b"\x00" * width
    output.extend(silent_sample * silence_frames)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with wave.open(str(destination), "wb") as writer:
        writer.setnchannels(1)
        writer.setsampwidth(width)
        writer.setframerate(rate)
        writer.writeframes(bytes(output))
    if os.name != "nt":
        os.chmod(destination, 0o600)
    return frames / float(rate)


def fixture_stop_delay_seconds(duration_s: float, start_bracket_ms: float) -> float:
    """Sleep from the accepted start to land just after the fixture end.

    `accepted_ms` is already `start_bracket_ms` after `sent_ms`, so sleeping
    the source duration plus the fixed margin from there puts stop at
    `fixture_end + start_bracket_ms + margin`. Charging the bracket to the
    sleep as well would double it and can cross the fixture's silence.
    """
    require(
        FIXTURE_END_MARGIN_MS + start_bracket_ms < FIXTURE_LOOP_GUARD_MS,
        "dictation start took {:.0f} ms; the fixture would loop before the "
        "stop".format(start_bracket_ms),
    )
    return duration_s + FIXTURE_END_MARGIN_MS / 1000.0


def wait_for_fixture_end(duration_s: float, start_bracket_ms: float) -> float:
    delay = fixture_stop_delay_seconds(duration_s, start_bracket_ms)
    time.sleep(delay)
    return delay


def selected_cases(corpus: Corpus, only: Optional[Sequence[str]]) -> List[Case]:
    if not only:
        return list(corpus.cases)
    wanted = set(only)
    known = set(corpus.case_ids)
    unknown = sorted(wanted - known)
    require(not unknown, "unknown case ids: {}".format(", ".join(unknown)))
    return [case for case in corpus.cases if case.id in wanted]
