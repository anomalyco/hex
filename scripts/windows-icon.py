#!/usr/bin/env python3
"""Regenerates the small sizes in resources/windows/hex.ico from its 256 px master.

Windows draws the title-bar, taskbar, and Explorer icons from these bitmap
entries, so each one must stay as left-right symmetric as the master. Every
small size is an exact area average of the master (premultiplied alpha), which
keeps the hexagon centred instead of shifting it half a pixel.

  python3 scripts/windows-icon.py           # rewrite the small entries
  python3 scripts/windows-icon.py --check   # fail if any entry is lopsided
"""

import struct
import sys
import zlib
from pathlib import Path

ICON = Path(__file__).resolve().parent.parent / "resources/windows/hex.ico"
SIZES = (64, 48, 40, 32, 24, 20, 16)
# Mean left-right mirror difference (0-255 luminance) any entry may have.
MAX_MIRROR_DIFFERENCE = 3.0


def decode_png(data):
    """Returns (width, height, rows of RGBA bytes) for an 8-bit RGBA PNG."""
    position, idat = 8, b""
    while position < len(data):
        length, kind = struct.unpack(">I4s", data[position : position + 8])
        chunk = data[position + 8 : position + 8 + length]
        if kind == b"IHDR":
            width, height, depth, color = struct.unpack(">IIBB", chunk[:10])
            if (depth, color, chunk[12]) != (8, 6, 0):
                sys.exit("the 256 px master must be a non-interlaced 8-bit RGBA PNG")
        elif kind == b"IDAT":
            idat += chunk
        position += 12 + length
    raw, stride, rows = zlib.decompress(idat), width * 4, []
    previous, offset = bytearray(stride), 0
    for _ in range(height):
        kind, line = raw[offset], bytearray(raw[offset + 1 : offset + 1 + stride])
        offset += 1 + stride
        for x in range(stride):
            left = line[x - 4] if x >= 4 else 0
            up = previous[x]
            corner = previous[x - 4] if x >= 4 else 0
            if kind == 1:
                predictor = left
            elif kind == 2:
                predictor = up
            elif kind == 3:
                predictor = (left + up) // 2
            elif kind == 4:
                guess = left + up - corner
                distances = (abs(guess - left), abs(guess - up), abs(guess - corner))
                predictor = (left, up, corner)[distances.index(min(distances))]
            else:
                predictor = 0
            line[x] = (line[x] + predictor) & 255
        rows.append(line)
        previous = line
    return width, height, rows


def coverage(source, target):
    """For each target pixel, the (source index, weight) pairs it averages."""
    scale = source / target
    spans = []
    for index in range(target):
        start, end = index * scale, (index + 1) * scale
        span, column = [], int(start)
        while column < end and column < source:
            weight = min(end, column + 1) - max(start, column)
            if weight > 1e-9:
                span.append((column, weight / scale))
            column += 1
        spans.append(span)
    return spans


def downscale(width, height, rows, size):
    """Area-averages RGBA rows to size x size, returned as top-down RGBA rows."""
    columns, lines = coverage(width, size), coverage(height, size)
    premultiplied = [
        [
            (
                row[x * 4] * row[x * 4 + 3],
                row[x * 4 + 1] * row[x * 4 + 3],
                row[x * 4 + 2] * row[x * 4 + 3],
                row[x * 4 + 3] * 255,
            )
            for x in range(width)
        ]
        for row in rows
    ]
    output = []
    for line in lines:
        out = bytearray()
        for column in columns:
            total = [0.0, 0.0, 0.0, 0.0]
            for y, wy in line:
                source = premultiplied[y]
                for x, wx in column:
                    weight = wy * wx
                    pixel = source[x]
                    for channel in range(4):
                        total[channel] += pixel[channel] * weight
            alpha = total[3] / 255
            if alpha < 0.5:
                out += bytes(4)
                continue
            out += bytes(min(255, round(total[c] / alpha)) for c in range(3))
            out.append(min(255, round(alpha)))
        output.append(out)
    return output


def bitmap_entry(rows):
    """Encodes top-down RGBA rows as an ICO 32-bit BMP entry with its AND mask."""
    size = len(rows)
    header = struct.pack("<IiiHHIIiiII", 40, size, size * 2, 1, 32, 0, size * size * 4, 0, 0, 0, 0)
    pixels = bytearray()
    for row in reversed(rows):
        for x in range(size):
            red, green, blue, alpha = row[x * 4 : x * 4 + 4]
            pixels += bytes((blue, green, red, alpha))
    mask_stride = ((size + 31) // 32) * 4
    mask = bytearray()
    for row in reversed(rows):
        bits = bytearray(mask_stride)
        for x in range(size):
            if row[x * 4 + 3] == 0:
                bits[x // 8] |= 0x80 >> (x % 8)
        mask += bits
    return header + pixels + mask


def read_icon(data):
    count = struct.unpack("<HHH", data[:6])[2]
    entries = []
    for index in range(count):
        width, height, colors, _, planes, bits, length, offset = struct.unpack(
            "<BBBBHHII", data[6 + 16 * index : 22 + 16 * index]
        )
        entries.append((width or 256, colors, planes, bits, data[offset : offset + length]))
    return entries


def entry_rows(size, payload):
    """Top-down RGBA rows of a 32-bit BMP icon entry."""
    header_size = struct.unpack("<I", payload[:4])[0]
    pixels = payload[header_size : header_size + size * size * 4]
    rows = []
    for y in range(size - 1, -1, -1):
        row = bytearray()
        for x in range(size):
            blue, green, red, alpha = pixels[(y * size + x) * 4 : (y * size + x) * 4 + 4]
            row += bytes((red, green, blue, alpha))
        rows.append(row)
    return rows


def mirror_difference(rows):
    size = len(rows)

    def luminance(row, x):
        return sum(row[x * 4 : x * 4 + 3]) / 3 * row[x * 4 + 3] / 255

    return sum(abs(luminance(row, x) - luminance(row, size - 1 - x)) for row in rows for x in range(size)) / (
        size * size
    )


def write_icon(entries):
    header = struct.pack("<HHH", 0, 1, len(entries))
    directory, payloads, offset = b"", b"", 6 + 16 * len(entries)
    for size, colors, planes, bits, payload in entries:
        side = 0 if size >= 256 else size
        directory += struct.pack("<BBBBHHII", side, side, colors, 0, planes, bits, len(payload), offset)
        payloads += payload
        offset += len(payload)
    return header + directory + payloads


def main():
    entries = read_icon(ICON.read_bytes())
    master = next(entry for entry in entries if entry[0] == 256)
    if "--check" in sys.argv[1:]:
        failed = False
        for size, _, _, _, payload in entries:
            if size == 256:
                continue
            difference = mirror_difference(entry_rows(size, payload))
            print(f"{size:>3} px: mirror difference {difference:.1f}")
            failed |= difference > MAX_MIRROR_DIFFERENCE
        sys.exit(1 if failed else 0)
    width, height, rows = decode_png(master[4])
    regenerated = [master]
    for size in SIZES:
        regenerated.append((size, 0, 1, 32, bitmap_entry(downscale(width, height, rows, size))))
    ICON.write_bytes(write_icon(regenerated))
    print(f"wrote {ICON.name} with {', '.join(str(s) for s in SIZES)} px from the 256 px master")


if __name__ == "__main__":
    main()
