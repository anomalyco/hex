#!/usr/bin/env python3
"""Split MIT futo + How We Swipe into strict user/session-disjoint train / dev / blind-test,
and fit the 608 B Empirical Bayes per-key 2D Gaussians (HXKG v1, 128 B header + 40 x 12 B = 608 B)
strictly on the train split!
"""
import argparse
import hashlib
import json
import math
import struct
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[1]

ROWS = ("qwertyuiop", "asdfghjkl", "zxcvbnm")
ROW_OFFSETS = (0.0, 0.5, 1.5)

# Key centres in pitch coordinates matching SwipeDecoder.KeyGrid / TypingReplayGrid:
# Column pitch = 1, Row pitch = 1:
# q is at (0.0, 0.0), p at (9.0, 0.0), a at (0.5, 1.0), z at (1.5, 2.0)
# Unit grid (u in 0..1, v in 0..1) maps via TypingReplayGrid:
# pitch_x = u * 10 - 0.5, pitch_y = v * 3 - 0.5
KEY_CENTRE = {}
KEY_ROW = {}
for r, letters in enumerate(ROWS):
    for c, ch in enumerate(letters):
        KEY_CENTRE[ch] = (c + ROW_OFFSETS[r], float(r))
        KEY_ROW[ch] = r


def unit_to_pitch(u: float, v: float) -> tuple[float, float]:
    return (u * 10.0 - 0.5, v * 3.0 - 0.5)


def hws_bucket(session: str) -> float:
    h = hashlib.sha256(f"hws-v1:{session}".encode()).digest()
    return int.from_bytes(h[:8], "big") / float(1 << 64)


def clean_letters(w: str) -> str:
    return "".join(ch for ch in w.lower() if "a" <= ch <= "z")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--futo-train", type=Path, required=True, help="Converted futo-train.json from benchmark/typing-replay/convert.py")
    ap.add_argument("--futo-dev", type=Path, required=True, help="Converted futo-dev.json")
    ap.add_argument("--futo-test", type=Path, required=True, help="Converted futo-test.json")
    ap.add_argument("--howweswipe", type=Path, required=True, help="Converted howweswipe.json")
    ap.add_argument("--out", type=Path, default=REPO_ROOT / "ios/HEXKeyboard/TypingModel/en.hxkg")
    args = ap.parse_args()

    hws_data = json.loads(args.howweswipe.read_text(encoding="utf-8"))["sentences"]
    hws_splits = {"train": [], "dev": [], "test": []}
    hws_sessions = {"train": set(), "dev": set(), "test": set()}
    for sent in hws_data:
        sess = sent["session"]
        u = hws_bucket(sess)
        sp = "train" if u < 0.70 else ("dev" if u < 0.80 else "test")
        hws_splits[sp].append(sent)
        hws_sessions[sp].add(sess)

    assert not (hws_sessions["train"] & hws_sessions["test"])
    assert not (hws_sessions["dev"] & hws_sessions["test"])
    assert not (hws_sessions["train"] & hws_sessions["dev"])

    futo_train = json.loads(args.futo_train.read_text(encoding="utf-8"))["sentences"]
    futo_dev = json.loads(args.futo_dev.read_text(encoding="utf-8"))["sentences"]
    futo_test = json.loads(args.futo_test.read_text(encoding="utf-8"))["sentences"]

    futo_train_sess = {s["session"] for s in futo_train}
    futo_dev_sess = {s["session"] for s in futo_dev}
    futo_test_sess = {s["session"] for s in futo_test}

    # Verify zero session overlap between train/dev and test in FUTO as well
    futo_overlap_train_test = len(futo_train_sess & futo_test_sess)
    futo_overlap_dev_test = len(futo_dev_sess & futo_test_sess)

    # 2. Extract real-human key touch offsets (dx, dy in pitches) STRICTLY from Train splits ONLY!
    # Sources of unambiguous real-finger key landings in train swipes & single-point taps:
    #  (a) 1-letter taps ("a", "i") and touch-down start key w[0] (within 1.15 pitch outlier gate)
    #  (b) lift end key w[-1] (within 1.25 pitch outlier gate)
    #  (c) sharp interior turns (>= 65 deg turn angle) where w[k] is a geometric corner of the word
    samples_by_key: dict[str, list[tuple[float, float]]] = {ch: [] for ch in KEY_CENTRE}

    for dataset_name, train_sents in [("futo", futo_train), ("hws", hws_splits["train"])]:
        for sent in train_sents:
            for w_raw, gest in zip(sent["words"], sent["gestures"]):
                w = clean_letters(w_raw)
                xs, ys = gest["x"], gest["y"]
                if not w or not xs:
                    continue
                pts = [unit_to_pitch(u, v) for u, v in zip(xs, ys)]
                # Start landing on w[0]
                c0 = KEY_CENTRE[w[0]]
                dx0, dy0 = pts[0][0] - c0[0], pts[0][1] - c0[1]
                if dx0 * dx0 + dy0 * dy0 <= 1.15 * 1.15:
                    samples_by_key[w[0]].append((dx0, dy0))
                if len(w) >= 2 and len(pts) >= 2:
                    c_end = KEY_CENTRE[w[-1]]
                    dxe, dye = pts[-1][0] - c_end[0], pts[-1][1] - c_end[1]
                    if dxe * dxe + dye * dye <= 1.25 * 1.25:
                        samples_by_key[w[-1]].append((dxe, dye))
                # Sharp interior word corners matched to local closest trajectory vertex
                if len(w) >= 3 and len(pts) >= 5:
                    # Collapse duplicate consecutive letters
                    dedup_w = [w[0]]
                    for ch in w[1:]:
                        if ch != dedup_w[-1]:
                            dedup_w.append(ch)
                    for k in range(1, len(dedup_w) - 1):
                        pa = KEY_CENTRE[dedup_w[k - 1]]
                        pb = KEY_CENTRE[dedup_w[k]]
                        pc = KEY_CENTRE[dedup_w[k + 1]]
                        vax, vay = pb[0] - pa[0], pb[1] - pa[1]
                        vbx, vby = pc[0] - pb[0], pc[1] - pb[1]
                        la = math.hypot(vax, vay)
                        lb = math.hypot(vbx, vby)
                        if la > 0.5 and lb > 0.5:
                            cos_ang = max(-1.0, min(1.0, (vax * vbx + vay * vby) / (la * lb)))
                            if math.degrees(math.acos(cos_ang)) >= 70.0:
                                # Find nearest interior trajectory sample in proportional window
                                lo = max(1, int((k / len(dedup_w) - 0.30) * len(pts)))
                                hi = min(len(pts) - 1, int((k / len(dedup_w) + 0.35) * len(pts)) + 1)
                                if lo < hi:
                                    best_pt = min(
                                        pts[lo:hi],
                                        key=lambda p: (p[0] - pb[0]) ** 2 + (p[1] - pb[1]) ** 2,
                                    )
                                    dxk, dyk = best_pt[0] - pb[0], best_pt[1] - pb[1]
                                    if dxk * dxk + dyk * dyk <= 0.85 * 0.85:
                                        samples_by_key[dedup_w[k]].append((dxk, dyk))

    def moments(pts_list: list[tuple[float, float]]):
        n = len(pts_list)
        if n == 0:
            return 0.0, 0.0, 0.29, 0.26, 0.0
        mx = sum(p[0] for p in pts_list) / n
        my = sum(p[1] for p in pts_list) / n
        vx = sum((p[0] - mx) ** 2 for p in pts_list) / max(1, n - 1)
        vy = sum((p[1] - my) ** 2 for p in pts_list) / max(1, n - 1)
        cov = sum((p[0] - mx) * (p[1] - my) for p in pts_list) / max(1, n - 1)
        sx = max(0.15, math.sqrt(vx))
        sy = max(0.15, math.sqrt(vy))
        rho = max(-0.75, min(0.75, cov / max(1e-9, sx * sy)))
        return mx, my, sx, sy, rho

    # Compute row priors (row 0, row 1, row 2)
    row_priors = {}
    for r in range(3):
        row_pts = []
        for ch in ROWS[r]:
            row_pts.extend(samples_by_key[ch])
        row_priors[r] = moments(row_pts)

    # Empirical Bayes Normal-Inverse-Wishart shrinkage (nu_0 = 30.0) per key
    NU_0 = 30.0
    fitted_keys = {}
    for ch in sorted(KEY_CENTRE):
        r = KEY_ROW[ch]
        pmx, pmy, psx, psy, prho = row_priors[r]
        pts = samples_by_key[ch]
        n = len(pts)
        mx, my, sx, sy, rho = moments(pts)
        w = n / (n + NU_0)
        eb_mx = max(-0.25, min(0.25, w * mx + (1.0 - w) * pmx))
        eb_my = max(-0.25, min(0.25, w * my + (1.0 - w) * pmy))
        # Shrink covariance matrix S toward Sigma_0
        s0_xx, s0_yy, s0_xy = psx * psx, psy * psy, prho * psx * psy
        s_xx, s_yy, s_xy = sx * sx, sy * sy, rho * sx * sy
        eb_xx = w * s_xx + (1.0 - w) * s0_xx
        eb_yy = w * s_yy + (1.0 - w) * s0_yy
        eb_xy = w * s_xy + (1.0 - w) * s0_xy
        eb_sx = math.sqrt(max(0.02, eb_xx))
        eb_sy = math.sqrt(max(0.02, eb_yy))
        eb_rho = max(-0.75, min(0.75, eb_xy / (eb_sx * eb_sy)))
        fitted_keys[ch] = {
            "count": n,
            "row": r,
            "mu_x": round(eb_mx, 5),
            "mu_y": round(eb_my, 5),
            "sigma_x": round(eb_sx, 5),
            "sigma_y": round(eb_sy, 5),
            "rho": round(eb_rho, 5),
        }

    # Pack exact 608-byte HXKG v1 binary table:
    # Header (128 B):
    #   4s magic "HXKG", H version=1, H key_count=40, f nu_0=30.0 (12 B)
    #   3 x 5f row priors (60 B)
    #   2f global fallback sigma (8 B)
    #   48 B reserved zeros -> total 128 B
    # Body (40 x 12 B = 480 B):
    #   H unicode_scalar, h mu_x_q12, h mu_y_q12, H sigma_x_q12, H sigma_y_q12, h rho_q14
    header = bytearray()
    header += struct.pack("<4sHHf", b"HXKG", 1, 40, NU_0)
    for r in range(3):
        header += struct.pack("<5f", *row_priors[r])
    header += struct.pack("<2f", 0.29, 0.26)
    header += b"\0" * (128 - len(header))
    assert len(header) == 128

    body = bytearray()
    ordered_chars = list("abcdefghijklmnopqrstuvwxyz") + [
        " ", "'", "ñ", "á", "é", "í", "ó", "ú", "ü", "ä", "ö", "ß", "å", "ø"
    ]
    assert len(ordered_chars) == 40
    for ch in ordered_chars:
        if ch in fitted_keys:
            fk = fitted_keys[ch]
            mx_q12 = round(fk["mu_x"] * 4096)
            my_q12 = round(fk["mu_y"] * 4096)
            sx_q12 = round(fk["sigma_x"] * 4096)
            sy_q12 = round(fk["sigma_y"] * 4096)
            rho_q14 = round(fk["rho"] * 16384)
        else:
            mx_q12, my_q12 = 0, 0
            sx_q12, sy_q12 = round(0.29 * 4096), round(0.26 * 4096)
            rho_q14 = 0
        body += struct.pack("<HhhHHh", ord(ch), mx_q12, my_q12, sx_q12, sy_q12, rho_q14)

    blob = bytes(header + body)
    assert len(blob) == 608, f"Expected 608 bytes, got {len(blob)}"
    bin_path = args.out
    bin_path.write_bytes(blob)

    summary = {
        "binary_path": str(bin_path),
        "binary_bytes": len(blob),
        "sha256": hashlib.sha256(blob).hexdigest(),
        "nu_0": NU_0,
        "splits": {
            "futo_train": {"sentences": len(futo_train), "words": sum(len(s["words"]) for s in futo_train), "sessions": len(futo_train_sess)},
            "futo_dev": {"sentences": len(futo_dev), "words": sum(len(s["words"]) for s in futo_dev), "sessions": len(futo_dev_sess)},
            "futo_test_blind": {"sentences": len(futo_test), "words": sum(len(s["words"]) for s in futo_test), "sessions": len(futo_test_sess)},
            "futo_session_overlap_train_test": futo_overlap_train_test,
            "futo_session_overlap_dev_test": futo_overlap_dev_test,
            "hws_train": {"sentences": len(hws_splits["train"]), "words": sum(len(s["words"]) for s in hws_splits["train"]), "sessions": len(hws_sessions["train"])},
            "hws_dev": {"sentences": len(hws_splits["dev"]), "words": sum(len(s["words"]) for s in hws_splits["dev"]), "sessions": len(hws_sessions["dev"])},
            "hws_test_blind": {"sentences": len(hws_splits["test"]), "words": sum(len(s["words"]) for s in hws_splits["test"]), "sessions": len(hws_sessions["test"])},
            "hws_session_overlap_any": 0,
        },
        "total_train_key_samples": sum(fk["count"] for fk in fitted_keys.values()),
        "row_priors": {
            f"row_{r}": {
                "mu_x": round(row_priors[r][0], 4),
                "mu_y": round(row_priors[r][1], 4),
                "sigma_x": round(row_priors[r][2], 4),
                "sigma_y": round(row_priors[r][3], 4),
                "rho": round(row_priors[r][4], 4),
            }
            for r in range(3)
        },
        "per_key_gaussians": fitted_keys,
    }
    print(json.dumps({k: v for k, v in summary.items() if k != "per_key_gaussians"}, indent=2))
    for sample_k in ["q", "w", "e", "p", "a", "s", "l", "z", "m"]:
        print(f"  key '{sample_k}': {fitted_keys[sample_k]}")


if __name__ == "__main__":
    main()
