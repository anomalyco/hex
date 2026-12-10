#!/usr/bin/env python3
"""Adds everyday Polish words the corpus never wrote to HEXKeyboard/TypingModel/pl.validb.

`build-typing-model.py pl` keeps a word only when the National Corpus of Polish (NKJP)
and ParlaMint use it: a word people type but the books and transcripts don't ("postować",
"postuje") is in neither, so a correct spelling reads as a new word and autocorrect may
correct it. This unions the words below into the packed list and repacks it with
`pack-valid-words.py` (which verifies every page decodes to the same sorted set).

    python3 scripts/add-polish-valid-words.py                     # rewrite the shipped list
    python3 scripts/add-polish-valid-words.py --check             # only report what it would add

Run it after rebuilding pl.validb from the corpus, since a rebuild drops them again.
"""
import argparse
import runpy
from pathlib import Path

PACK = runpy.run_path(str(Path(__file__).with_name("pack-valid-words.py")))
LIST = Path(__file__).resolve().parent.parent / "HEXKeyboard" / "TypingModel" / "pl.validb"

# Typed everyday Polish that NKJP and ParlaMint never write: the internet verb "postować"
# (to post) and its present forms, both spellings of the first person (issue #3717).
WORDS = (
    "postować",
    "postuje",
    "postuję",
    "postujesz",
    "postują",
)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="report only, write nothing")
    args = parser.parse_args()

    words = PACK["unpack"](LIST.read_bytes())
    missing = sorted(word.encode() for word in WORDS if word.encode() not in set(words))
    print(f"{len(words):,} words; adding {len(missing):,}: {', '.join(w.decode() for w in missing) or 'none'}")
    if args.check or not missing:
        return
    data = PACK["pack"](sorted(set(words) | set(missing)))
    assert PACK["unpack"](data) == sorted(set(words) | set(missing)), "round-trip verification failed"
    LIST.write_bytes(data)
    print(f"{len(words) + len(missing):,} words: {LIST.name} is now {len(data):,} bytes")


if __name__ == "__main__":
    main()
