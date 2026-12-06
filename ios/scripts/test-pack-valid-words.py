#!/usr/bin/env python3
"""Format tests independent of UIKit; run with python3 ios/scripts/test-pack-valid-words.py."""
import runpy
import unittest
from pathlib import Path

FORMAT = runpy.run_path(str(Path(__file__).with_name("pack-valid-words.py")))


class ValidWordsFormatTests(unittest.TestCase):
    def test_unicode_restart_and_page_boundaries(self):
        words = sorted({f"{stem}{n:05}".encode() for stem in ("ąę", "alpha", "żółw", "zeta") for n in range(600)})
        encoded = FORMAT["pack"](words)
        self.assertEqual(FORMAT["unpack"](encoded), words)
        self.assertEqual(encoded, FORMAT["pack"](words), "reproducible bytes")

    def test_single_word_and_exact_page(self):
        for count in (1, 31, 32, 33, 1023, 1024, 1025):
            words = [f"word{n:05}".encode() for n in range(count)]
            self.assertEqual(FORMAT["unpack"](FORMAT["pack"](words)), words)

    def test_rejects_unsorted_duplicates_and_oversized_words(self):
        for words in ([], [b"b", b"a"], [b"a", b"a"], [b"a" * 256]):
            with self.assertRaises(ValueError):
                FORMAT["pack"](words)


if __name__ == "__main__":
    unittest.main()