#!/usr/bin/env python3
"""Pack sorted UTF-8 .valid membership into HXVB v1 (little endian).

Header: magic[4], version u32, words u32, pages u32, page_words u32, restart u32.
Then pages+1 absolute u32 offsets. Each page: first-key length u16, first-key
bytes, inflated-size u32, raw-DEFLATE bytes. Inflated page: count u16,
restart-count u16, restart-count u16 offsets, then front-coded records
(prefix u8, suffix-length u8, suffix bytes), resetting every 32 words.
Numeric .valid costs are deliberately omitted: these sidecars answer membership,
not ranking. .hextm retains the ranking model. No decoded page is retained at runtime.

Every pack verifies exact sorted-set equivalence by independently decoding all pages.
"""
import argparse
import struct
import time
import zlib
from pathlib import Path

PAGE_WORDS = 1024
RESTART = 32
HEADER = struct.Struct("<4sIIIII")


def source_words(path):
    return [line.split(b"\t", 1)[0] for line in path.read_bytes().splitlines()]


def pack(words):
    if not words or words != sorted(set(words)):
        raise ValueError("input must be nonempty, unique and sorted by UTF-8 bytes")
    pages = []
    for start in range(0, len(words), PAGE_WORDS):
        group = words[start:start + PAGE_WORDS]
        offsets, records, previous = [], bytearray(), b""
        for i, word in enumerate(group):
            if i % RESTART == 0:
                offsets.append(len(records))
                previous = b""
            prefix = 0
            while prefix < min(len(previous), len(word)) and previous[prefix] == word[prefix]:
                prefix += 1
            suffix = word[prefix:]
            if max(prefix, len(suffix)) > 255:
                raise ValueError("word exceeds format bound")
            records.extend(bytes((prefix, len(suffix))) + suffix)
            previous = word
        base = 4 + 2 * len(offsets)
        body = struct.pack("<HH", len(group), len(offsets))
        body += struct.pack("<" + "H" * len(offsets), *(base + o for o in offsets))
        body += records
        if len(body) > 65535:
            raise ValueError("page exceeds format bound")
        page = struct.pack("<H", len(group[0])) + group[0] + struct.pack("<I", len(body))
        pages.append(page + zlib.compress(body, 9, wbits=-15))
    header = HEADER.pack(b"HXVB", 1, len(words), len(pages), PAGE_WORDS, RESTART)
    offset = len(header) + 4 * (len(pages) + 1)
    offsets = [offset]
    for page in pages:
        offset += len(page)
        offsets.append(offset)
    return header + struct.pack("<" + "I" * len(offsets), *offsets) + b"".join(pages)


def page_words(data, i):
    start, end = struct.unpack_from("<II", data, HEADER.size + i * 4)
    length, = struct.unpack_from("<H", data, start)
    raw_size, = struct.unpack_from("<I", data, start + 2 + length)
    raw = zlib.decompress(data[start + 6 + length:end], wbits=-15)
    assert len(raw) == raw_size
    count, restarts = struct.unpack_from("<HH", raw)
    cursor = 4 + 2 * restarts
    word = b""
    for j in range(count):
        if j % RESTART == 0:
            word = b""
        prefix, suffix = raw[cursor:cursor + 2]
        cursor += 2
        assert prefix <= len(word)
        word = word[:prefix] + raw[cursor:cursor + suffix]
        cursor += suffix
        yield word
    assert cursor == len(raw)


def unpack(data):
    magic, version, count, pages, page_size, restart = HEADER.unpack_from(data)
    assert (magic, version, page_size, restart) == (b"HXVB", 1, PAGE_WORDS, RESTART)
    words = [w for i in range(pages) for w in page_words(data, i)]
    assert len(words) == count
    return words


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    words = source_words(args.source)
    data = pack(words)
    started = time.perf_counter()
    assert unpack(data) == words, "exact set verification failed"
    args.output.write_bytes(data)
    print(f"{len(words):,} words: {args.source.stat().st_size:,} -> {len(data):,} bytes; "
          f"saved {args.source.stat().st_size - len(data):,}; "
          f"100% round-trip verified in {time.perf_counter() - started:.3f}s")


if __name__ == "__main__":
    main()