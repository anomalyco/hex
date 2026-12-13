"""Deterministic text measures: words, punctuation, identifiers, formatting."""
from __future__ import annotations

import re
from typing import Any, Dict, List, Mapping, Optional, Tuple

PUNCTUATION = ".,!?;:"


def normalized_words(text: str) -> List[str]:
    """Case-insensitive alphanumeric words, as the Rust WER scorer uses."""
    return re.findall(r"[^\W_]+", text.lower(), re.UNICODE)


def word_errors(reference: str, hypothesis: str) -> Tuple[int, int]:
    reference_words = normalized_words(reference)
    hypothesis_words = normalized_words(hypothesis)
    previous = list(range(len(hypothesis_words) + 1))
    for reference_index, reference_word in enumerate(reference_words):
        current = [reference_index + 1]
        for hypothesis_index, hypothesis_word in enumerate(hypothesis_words):
            current.append(
                min(
                    previous[hypothesis_index] + (reference_word != hypothesis_word),
                    previous[hypothesis_index + 1] + 1,
                    current[hypothesis_index] + 1,
                )
            )
        previous = current
    return previous[-1], len(reference_words)


def _is_scored_punctuation(text: str, index: int, mark: str) -> bool:
    before = text[index - 1] if index else ""
    after = text[index + 1] if index + 1 < len(text) else ""
    if mark == ".":
        if before == "." or after == ".":
            return False
        if before.isdigit() and after.isdigit():
            return False
        return after == "" or after.isspace() or after in "\"')]}"
    if mark == ",":
        return not (before.isdigit() and after.isdigit())
    if mark == ":":
        # A sentence colon is followed by whitespace; dictation::cleanup and
        # https:// contain a colon that is part of an identifier or URL.
        return before != ":" and (after == "" or after.isspace())
    return True


def punctuation_marks(text: str) -> List[Dict[str, Any]]:
    """Sentence marks with their line and zero-based word position.

    A position counts alphanumeric word tokens before the mark on its line, so
    "Run tests, then ship." has a comma at word 2 and a period at word 4.
    Dots inside identifiers, paths, and decimals and colons inside URLs are not
    sentence punctuation.
    """
    marks: List[Dict[str, Any]] = []
    line = 0
    word = 0
    for match in re.finditer(r"\n|[^\W_]+|[^\w\s]", text, re.UNICODE):
        token = match.group(0)
        if token == "\n":
            line += 1
            word = 0
        elif token[0].isalnum():
            word += 1
        elif token in PUNCTUATION and _is_scored_punctuation(
            text, match.start(), token
        ):
            marks.append({"line": line, "word": word, "mark": token})
    return marks


def mark_key(mark: Mapping[str, Any]) -> Tuple[int, int, str]:
    return int(mark["line"]), int(mark["word"]), str(mark["mark"])


def line_break_positions(text: str) -> List[int]:
    positions: List[int] = []
    word = 0
    for match in re.finditer(r"\n|[^\W_]+", text, re.UNICODE):
        if match.group(0) == "\n":
            positions.append(word)
        else:
            word += 1
    return positions


def sentence_start_positions(text: str) -> List[int]:
    """Word positions that begin a line or follow ., !, or ? and whitespace."""
    starts: List[int] = []
    word = 0
    previous_end = 0
    for match in re.finditer(r"[^\W_]+", text, re.UNICODE):
        gap = text[previous_end : match.start()]
        if word == 0 or "\n" in gap or re.search(r"[.!?][\"')}\]]*\s+$", gap):
            starts.append(word)
        word += 1
        previous_end = match.end()
    return starts


def word_at(text: str, position: int) -> Optional[str]:
    words = [match.group(0) for match in re.finditer(r"[^\W_]+", text, re.UNICODE)]
    return words[position] if 0 <= position < len(words) else None


def _identifier_char(character: str) -> bool:
    return bool(character) and (character.isalnum() or character == "_")


def _identifier_boundary(text: str, start: int, end: int) -> bool:
    """Whether start..end is a whole identifier, not a path or scope fragment."""
    before = text[start - 1] if start else ""
    after = text[end] if end < len(text) else ""
    if _identifier_char(before) or _identifier_char(after):
        return False
    if before == "/":
        return False
    if before == ":" and start >= 2:
        preceding = text[start - 2]
        if _identifier_char(preceding) or preceding == ":":
            return False
    if after == "/":
        return False
    if after == ":":
        following = text[end + 1] if end + 1 < len(text) else ""
        if following == ":" or _identifier_char(following):
            return False
    if before == "." and start >= 2 and _identifier_char(text[start - 2]):
        return False
    if after == ".":
        following = text[end + 1] if end + 1 < len(text) else ""
        if _identifier_char(following) or (following and following in "/:"):
            return False
    return True


def identifier_count(text: str, identifier: str, *, case_sensitive: bool = True) -> int:
    """Non-overlapping whole occurrences, not path or scope fragments."""
    if not identifier:
        return 0
    haystack = text if case_sensitive else text.lower()
    needle = identifier if case_sensitive else identifier.lower()
    count = 0
    start = 0
    while True:
        index = haystack.find(needle, start)
        if index < 0:
            return count
        end = index + len(needle)
        if _identifier_boundary(haystack, index, end):
            count += 1
            start = end
        else:
            start = index + 1
