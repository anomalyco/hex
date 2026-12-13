"""Corpus manifest types and validation."""
from __future__ import annotations

import dataclasses
from pathlib import Path
from typing import Any, List, Mapping, Optional, Tuple

from .common import json_load, require, sha256_path
from .text import identifier_count, normalized_words

SCHEMA = 1


@dataclasses.dataclass(frozen=True)
class Correction:
    accepted: str
    rejected: str


@dataclasses.dataclass(frozen=True)
class Case:
    id: str
    category: str
    verbatim: str
    final: str
    identifiers: Tuple[str, ...]
    corrections: Tuple[Correction, ...]
    notes: str
    audio: Optional[Path]
    audio_sha256: Optional[str]


@dataclasses.dataclass(frozen=True)
class Corpus:
    path: Path
    name: str
    provenance: Mapping[str, Any]
    cases: Tuple[Case, ...]
    sha256: str

    @property
    def case_ids(self) -> List[str]:
        return [case.id for case in self.cases]


def load_corpus(path: Path) -> Corpus:
    path = path.resolve()
    data = json_load(path)
    require(isinstance(data, dict), "corpus must be a JSON object")
    require(
        type(data.get("schema")) is int and data.get("schema") == SCHEMA,
        "corpus schema must be {}".format(SCHEMA),
    )
    name = data.get("name")
    require(isinstance(name, str) and name.strip(), "corpus name must be nonempty")
    provenance = data.get("provenance")
    require(isinstance(provenance, dict), "corpus provenance must be an object")
    for key in ("kind", "license"):
        require(
            isinstance(provenance.get(key), str) and provenance[key].strip(),
            "corpus provenance.{} must be nonempty".format(key),
        )
    require(
        isinstance(provenance.get("synthetic"), bool),
        "corpus provenance.synthetic must be true or false",
    )
    raw_cases = data.get("cases")
    require(isinstance(raw_cases, list) and raw_cases, "corpus cases must be nonempty")
    cases: List[Case] = []
    seen = set()
    for index, raw in enumerate(raw_cases):
        where = "cases[{}]".format(index)
        require(isinstance(raw, dict), where + " must be an object")
        case_id = raw.get("id")
        require(
            isinstance(case_id, str) and case_id.strip() == case_id and case_id,
            where + ".id must be a nonempty, trimmed string",
        )
        require(case_id not in seen, "duplicate case id: {}".format(case_id))
        seen.add(case_id)
        category = raw.get("category")
        require(
            isinstance(category, str) and category.strip(),
            "{} ({}) category must be nonempty".format(where, case_id),
        )
        verbatim = raw.get("verbatim")
        final = raw.get("final")
        require(
            isinstance(verbatim, str) and normalized_words(verbatim),
            "{} ({}) verbatim must hold words".format(where, case_id),
        )
        require(
            isinstance(final, str) and normalized_words(final),
            "{} ({}) final must hold words".format(where, case_id),
        )
        notes = raw.get("notes", "")
        require(isinstance(notes, str), where + ".notes must be a string")
        identifiers_raw = raw.get("identifiers", [])
        require(isinstance(identifiers_raw, list), where + ".identifiers must be a list")
        identifiers: List[str] = []
        for identifier in identifiers_raw:
            require(
                isinstance(identifier, str) and identifier and identifier.strip() == identifier,
                "{} ({}) identifiers must be nonempty, trimmed strings".format(where, case_id),
            )
            require(
                identifier not in identifiers,
                "{} ({}) duplicate identifier: {}".format(where, case_id, identifier),
            )
            require(
                identifier_count(final, identifier) > 0,
                "{} ({}) identifier is absent from final: {}".format(where, case_id, identifier),
            )
            identifiers.append(identifier)
        corrections_raw = raw.get("corrections", [])
        require(isinstance(corrections_raw, list), where + ".corrections must be a list")
        corrections: List[Correction] = []
        for correction_raw in corrections_raw:
            require(
                isinstance(correction_raw, dict),
                "{} ({}) corrections must be objects".format(where, case_id),
            )
            accepted = correction_raw.get("accepted")
            rejected = correction_raw.get("rejected")
            require(
                isinstance(accepted, str) and accepted.strip(),
                "{} ({}) correction.accepted must be nonempty".format(where, case_id),
            )
            require(
                isinstance(rejected, str) and rejected.strip(),
                "{} ({}) correction.rejected must be nonempty".format(where, case_id),
            )
            require(
                identifier_count(final, accepted, case_sensitive=False) > 0,
                "{} ({}) correction.accepted is absent from final: {}".format(
                    where, case_id, accepted
                ),
            )
            require(
                identifier_count(final, rejected, case_sensitive=False) == 0,
                "{} ({}) correction.rejected survives in final: {}".format(
                    where, case_id, rejected
                ),
            )
            corrections.append(Correction(accepted=accepted, rejected=rejected))
        audio_raw = raw.get("audio")
        audio: Optional[Path] = None
        audio_sha256: Optional[str] = None
        if audio_raw is not None:
            require(
                isinstance(audio_raw, str) and audio_raw.strip(),
                "{} ({}) audio must be a nonempty path".format(where, case_id),
            )
            audio = (path.parent / audio_raw).resolve()
            require(audio.is_file(), "{} ({}) audio is missing: {}".format(where, case_id, audio))
            audio_sha256_raw = raw.get("audio_sha256")
            if audio_sha256_raw is not None:
                require(
                    isinstance(audio_sha256_raw, str) and len(audio_sha256_raw) == 64,
                    "{} ({}) audio_sha256 must be 64 hex characters".format(where, case_id),
                )
                actual = sha256_path(audio)
                require(
                    actual == audio_sha256_raw.lower(),
                    "{} ({}) audio_sha256 does not match {} (expected {}, got {})".format(
                        where, case_id, audio.name, audio_sha256_raw.lower(), actual
                    ),
                )
                audio_sha256 = actual
        cases.append(
            Case(
                id=case_id,
                category=category,
                verbatim=verbatim.strip(),
                final=final.strip(),
                identifiers=tuple(identifiers),
                corrections=tuple(corrections),
                notes=notes,
                audio=audio,
                audio_sha256=audio_sha256,
            )
        )
    return Corpus(
        path=path,
        name=name,
        provenance=provenance,
        cases=tuple(cases),
        sha256=sha256_path(path),
    )
