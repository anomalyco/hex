#!/usr/bin/env python3
"""Cuts the onboarding's Inter faces and their advance widths.

    uvx --with fonttools --with uharfbuzz python3 scripts/onboarding-fonts.py path/to/InterVariable.ttf

The first-run guide is set in Inter at exact optical sizes and weights, which the variable font
holds and a CoreText face slot does not, so each text style is cut to its own small static file:
optical size and weight pinned, tracking and tabular figures baked in, and every glyph the guide
never shows dropped. `src/onboarding/metrics.blood` carries the same faces' advances and kerning so
layout stays a pure function of the text.
"""
import io
import pathlib
import sys

import uharfbuzz
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.varLib import instancer

ROOT = pathlib.Path(__file__).resolve().parent.parent
FONT_DIR = ROOT / "resources" / "icons" / "onboarding"
METRICS = ROOT / "src" / "onboarding" / "metrics.blood"
EXTRA = "’“”…·—–•→←▲▼⌘⌥⌃⇧×é"
FIRST, LAST = 0x20, 0x7E
# Marks that never stand in a sentence keep no kerning.
UNKERNED = "#$%*+<=>@[]^_`{|}~•→←▲▼⌘⌥⌃⇧×é"
# Weights differ in kerning by less than a hundredth of an em, so one face speaks for all.
KERNED_LIKE = "ui"

# name, size, line height, weight, tracking in points, tabular figures, system fallback
STYLES = [
    ("title_dark", 26, 32, 550, -0.35, False, "SEMIBOLD"),
    ("title_light", 26, 32, 600, -0.35, False, "SEMIBOLD"),
    ("lead", 15, 22, 410, 0, False, "REGULAR"),
    ("body", 14, 21, 400, 0, False, "REGULAR"),
    ("ui", 13, 20, 440, -0.04, False, "REGULAR"),
    ("ui_medium", 13, 20, 530, -0.04, False, "MEDIUM"),
    ("name_dark", 13, 20, 560, -0.04, False, "SEMIBOLD"),
    ("name_light", 13, 20, 600, -0.04, False, "SEMIBOLD"),
    ("field", 13, 18, 440, 0, False, "REGULAR"),
    ("meta", 13, 18, 420, 0, True, "REGULAR"),
    ("percent", 13, 18, 520, 0, True, "MEDIUM"),
    ("small", 11, 12, 440, 0.05, False, "REGULAR"),
    ("small_tnum", 11, 12, 440, 0.05, True, "REGULAR"),
    ("small_medium", 11, 12, 530, 0.05, False, "MEDIUM"),
    ("sender", 11, 13, 650, 0, False, "SEMIBOLD"),
    ("clock", 12, 16, 450, 0, True, "REGULAR"),
    ("stamp", 12, 16, 650, 0, False, "SEMIBOLD"),
    ("tally", 14, 18, 640, 0, True, "SEMIBOLD"),
    ("sign", 22, 30, 520, 0, False, "MEDIUM"),
    ("mark", 19, 22, 750, 0, False, "BOLD"),
    ("tile", 17, 22, 620, 0, True, "SEMIBOLD"),
    ("call_small", 30, 34, 900, -0.5, False, "BOLD"),
    ("score", 76, 78, 720, -2.0, True, "BOLD"),
    ("fly", 32, 36, 640, 0, False, "SEMIBOLD"),
    ("fly_heavy", 32, 36, 700, 0, False, "BOLD"),
    ("key_word", 8.2, 10, 470, 0, False, "REGULAR"),
    ("key_letter", 12, 14, 490, 0, False, "MEDIUM"),
    ("key_letter_lit", 12, 14, 600, 0, False, "SEMIBOLD"),
    ("cap_small", 11, 14, 400, 0, False, "REGULAR"),
    ("note", 12, 16, 440, 0, False, "REGULAR"),
]


def tabular_digits(font):
    """Points the cmap's digits at the glyphs the `tnum` feature swaps in."""
    gsub = font["GSUB"].table
    swaps = {}
    for record in gsub.FeatureList.FeatureRecord:
        if record.FeatureTag != "tnum":
            continue
        for index in record.Feature.LookupListIndex:
            for table in gsub.LookupList.Lookup[index].SubTable:
                table = getattr(table, "ExtSubTable", table)
                swaps.update(getattr(table, "mapping", {}))
    for cmap in font["cmap"].tables:
        if cmap.isUnicode():
            for code in range(0x30, 0x3A):
                name = cmap.cmap.get(code)
                cmap.cmap[code] = swaps.get(name, name)


def cut(source, name, size, weight, tracking, tnum):
    font = TTFont(io.BytesIO(source), recalcTimestamp=False)
    axes = {axis.axisTag: axis for axis in font["fvar"].axes}
    optical = min(max(size, axes["opsz"].minValue), axes["opsz"].maxValue)
    font = instancer.instantiateVariableFont(font, {"opsz": optical, "wght": weight})
    if tnum:
        tabular_digits(font)
    options = subset.Options()
    options.layout_features = ["kern", "calt", "ccmp", "liga"]
    options.hinting = False
    options.name_IDs = [1, 2, 4, 6]
    options.notdef_outline = True
    options.drop_tables += ["STAT", "MVAR", "HVAR", "avar", "DSIG", "meta"]
    cutter = subset.Subsetter(options)
    cutter.populate(text="".join(map(chr, range(FIRST, LAST + 1))) + EXTRA)
    cutter.subset(font)
    extra = round(tracking / size * font["head"].unitsPerEm)
    if extra:
        for glyph, (advance, bearing) in font["hmtx"].metrics.items():
            if advance > 0:
                font["hmtx"].metrics[glyph] = (advance + extra, bearing)
    title = "".join(part.capitalize() for part in name.split("_"))
    for record in font["name"].names:
        text = {1: f"Onboarding {title}", 2: "Regular", 4: f"Onboarding {title}", 6: f"Onboarding-{title}"}
        record.string = text[record.nameID]
    return font


def kerning(path, codes):
    """The pairs that stand closer or further apart than their advances say."""
    font = uharfbuzz.Font(uharfbuzz.Face(uharfbuzz.Blob.from_file_path(str(path))))

    def width(text):
        buffer = uharfbuzz.Buffer()
        buffer.add_str(text)
        buffer.guess_segment_properties()
        uharfbuzz.shape(font, buffer, {"kern": True})
        return sum(position.x_advance for position in buffer.glyph_positions)

    alone = {code: width(chr(code)) for code in codes}
    pairs = []
    for i, first in enumerate(codes):
        for j, second in enumerate(codes):
            if chr(first) in UNKERNED or chr(second) in UNKERNED:
                continue
            by = width(chr(first) + chr(second)) - alone[first] - alone[second]
            if abs(by) >= 20:
                pairs.append((i * len(codes) + j, by))
    return pairs


def rows(values, per_line):
    lines = [values[i : i + per_line] for i in range(0, len(values), per_line)]
    return "".join("    " + ", ".join(map(str, line)) + ",\n" for line in lines)


def main():
    source = pathlib.Path(sys.argv[1]).read_bytes()
    FONT_DIR.mkdir(parents=True, exist_ok=True)
    codes = list(range(FIRST, LAST + 1)) + [ord(c) for c in EXTRA]
    advances, styles, em = [], [], 0
    for index, (name, size, line, weight, tracking, tnum, fallback) in enumerate(STYLES):
        font = cut(source, name, size, weight, tracking, tnum)
        font.save(FONT_DIR / f"{name}.ttf")
        em = font["head"].unitsPerEm
        cmap, metrics = font.getBestCmap(), font["hmtx"].metrics
        advances += [metrics[cmap[code]][0] for code in codes]
        styles.append(
            f"const ONB_{name.upper()}: OnbFont = OnbFont {{ ix: {index}, size: {float(size)}, "
            f"line: {float(line)}, fallback: ui.FACE_{fallback} }}\n"
        )
    pairs = kerning(FONT_DIR / f"{KERNED_LIKE}.ttf", codes)
    METRICS.write_text(
        "/// The onboarding's text styles and their glyph advances.\n"
        "/// Generated by `scripts/onboarding-fonts.py`; edit the table there, not this file.\n"
        "namespace hex\n\n"
        "/// One text style of the first-run guide: its face file, point size and line height.\n"
        "@derive(Copy)\nstruct OnbFont {\n    ix: u64\n    size: f32\n    line: f32\n"
        "    /// The system face drawn when the guide's own fonts are missing.\n    fallback: u8\n}\n\n"
        + "".join(styles)
        + f"\nconst ONB_FONT_COUNT: u64 = {len(STYLES)}\n"
        f"const ONB_FONT_FILES: [str; {len(STYLES)}] = [\n"
        + "".join(f'    "{style[0]}",\n' for style in STYLES)
        + "]\n\n"
        f"const ONB_EM: f32 = {float(em)}\n"
        f"const ONB_GLYPHS: u64 = {len(codes)}\n"
        f"/// The code points past ASCII that every face holds, in table order.\n"
        f"const ONB_EXTRA_GLYPHS: [u32; {len(EXTRA)}] = [\n"
        + rows([ord(c) for c in EXTRA], 12)
        + "]\n"
        f"/// `ONB_GLYPHS` advances for each style in turn, in font units, tracking included.\n"
        f"const ONB_ADVANCES: [u16; {len(advances)}] = [\n" + rows(advances, 19) + "]\n"
        f"/// Pairs of glyphs that kern, as first * `ONB_GLYPHS` + second, in order.\n"
        f"const ONB_KERNED: [u16; {len(pairs)}] = [\n" + rows([pair for pair, _ in pairs], 16) + "]\n"
        f"/// What each of those pairs' second glyph moves by, in font units.\n"
        f"const ONB_KERNS: [i16; {len(pairs)}] = [\n" + rows([by for _, by in pairs], 19) + "]\n"
    )
    total = sum(f.stat().st_size for f in FONT_DIR.glob("*.ttf"))
    print(f"{len(STYLES)} faces, {total // 1024} KB, {len(codes)} glyphs each")


main()
