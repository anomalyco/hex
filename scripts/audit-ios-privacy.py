#!/usr/bin/env python3
"""Fail closed on research code, configuration, resources or symbols in the public app."""
import hashlib
import json
import pathlib
import plistlib
import re
import subprocess
import sys

# Include every research type, including future additions and Swift-mangled symbols.
# `research.` App Group keys keep Hex Research's switches apart from Hex's; Hex never reads them.
FORBIDDEN = r"HEX_RESEARCH|Research[A-Za-z0-9_]*|TypingLab|PromptDrill|KeyboardTouchPayload|hex[.]keyboard[.]research|hexresearch|hex-research-|[.]research(?:[.]keyboard)?|(?<![A-Za-z0-9_])research[.][A-Za-z_]|/v1/drops/|real_drop_features|prompt_drill"
# Research-only UI copy must not slip through the shared localization catalog.
RESEARCH_COPY = r"Typing lab|Drop last 60s session|Preview & drop|Configure Crucible|Crucible connection|Approve & send to Crucible|Internal research build|candidate words are omitted|Per-touch key codes|Two steps, then just type|Paste invite link|Connect uploads|Inspect full JSON|Approve & Send|Review & Send|Review last 60 seconds|Keep training"


def audit_source(text, name):
    stack = []
    active = False
    for line in text.splitlines():
        stripped = line.strip()
        if re.match(r"#if\b", stripped):
            stack.append(active)
            active = active or bool(re.fullmatch(r"#if\s+HEX_RESEARCH\s*(?://.*)?", stripped))
        elif re.match(r"#elseif\b", stripped):
            assert stack, ("Unmatched #elseif", name)
            active = stack[-1] or bool(re.fullmatch(r"#elseif\s+HEX_RESEARCH\s*(?://.*)?", stripped))
        elif re.match(r"#else\b", stripped):
            assert stack, ("Unmatched #else", name)
            active = stack[-1]
        elif re.match(r"#endif\b", stripped):
            assert stack, ("Unmatched #endif", name)
            active = stack.pop()
        elif not active:
            assert not re.search(FORBIDDEN, line), ("Unguarded research reference", name)
    assert not stack, ("Unclosed conditional", name)


def audit_resource(path):
    data = path.read_bytes()
    # Plists, compiled .strings and .loctable files may be binary or UTF-16.
    # Decode structure where possible, falling back to each text encoding.
    try:
        text = json.dumps(plistlib.loads(data), ensure_ascii=False)
    except (ValueError, plistlib.InvalidFileException):
        text = "\n".join(data.decode(encoding, errors="ignore") for encoding in ("utf-8", "utf-16-le", "utf-16-be"))
    assert not re.search(FORBIDDEN + "|" + RESEARCH_COPY, text), ("Research resource content", path.name)


def audit_public_url_schemes(info):
    schemes = [scheme for item in info.get("CFBundleURLTypes", [])
               for scheme in item.get("CFBundleURLSchemes", [])]
    assert not any(scheme.lower() == "hexresearch" for scheme in schemes), "Research setup scheme in public Info.plist"


def audit_binary(symbols, strings, name):
    # nm -a includes STABS source/object paths and absolute Swift module records.
    # Their checkout directory can be
    # named after this feature; inspect the filename, not the machine's path.
    # Real symbols and all executable strings are still checked verbatim.
    normalized = []
    for line in symbols.decode("utf-8").splitlines():
        record = re.fullmatch(r"\S+\s+-\s+\S+\s+\S+\s+(?:OSO|SO)\s+(.+)", line)
        if not record:
            record = re.fullmatch(r"\S+\s+a\s+(/.+\.swiftmodule)", line)
        normalized.append(record[1].rstrip("/").rsplit("/", 1)[-1] if record else line)
    assert not re.search(FORBIDDEN.encode(), "\n".join(normalized).encode() + strings), f"Research binary leakage in {name}"


def main():
    root = pathlib.Path(sys.argv[1])
    args = sys.argv[2:]
    if len(args) != 1:
        raise SystemExit("usage: scripts/audit-ios-privacy.sh --source-only | /path/to/HEX.app")
    source_only = args[0] == "--source-only"
    manifest = root / "ios/HEXMobile/PrivacyInfo.xcprivacy"
    expected = "f38609ad410e0dcbf284af041f439855d8b0cf09a200e5d5eef60f019d0c2451"
    assert hashlib.sha256(manifest.read_bytes()).hexdigest() == expected, "Public privacy manifest changed"
    audit_public_url_schemes(plistlib.loads((root / "ios/HEXMobile/Info.plist").read_bytes()))
    project = root / "ios/HEXMobile.xcodeproj/project.pbxproj"
    assert project.is_file(), "Generate ios/project.yml with xcodegen first"
    objects = json.loads(subprocess.check_output(["plutil", "-convert", "json", "-o", "-", str(project)]))["objects"]
    targets = {o["name"]: o for o in objects.values() if o.get("isa") == "PBXNativeTarget"}

    def configurations(target):
        config_list = objects[target["buildConfigurationList"]]
        return [objects[key] for key in config_list["buildConfigurations"]]

    for obj in objects.values():
        if obj.get("isa") == "PBXProject":
            for config in configurations(obj):
                assert "HEX_RESEARCH" not in json.dumps(config.get("buildSettings", {})), "Global research flag"

    for name in ("HEXMobile", "HEXKeyboard", "HEXActivity", "HEXWidgets"):
        if name == "HEXActivity" and name not in targets:
            continue
        target = targets[name]
        for config in configurations(target):
            settings = json.dumps(config.get("buildSettings", {}))
            assert not re.search(r"HEX_RESEARCH|HEXResearch|MobileResearch|KeyboardResearch", settings), (name, config["name"])
            ref = config.get("baseConfigurationReference")
            if ref:
                path = objects[ref]["path"]
                candidates = list((root / "ios").rglob(path))
                assert len(candidates) == 1, "Ambiguous base configuration"
                def audit_config(file, seen):
                    assert file.resolve() not in seen, "Circular xcconfig include"
                    seen = seen | {file.resolve()}
                    text = file.read_text()
                    assert "HEX_RESEARCH" not in text, "Research flag in public xcconfig"
                    for optional, include in re.findall(r'^#include(\??)\s+"([^"\n]+)"', text, re.MULTILINE):
                        child = file.parent / include
                        if optional and not child.exists():
                            continue
                        assert child.is_file(), "Missing xcconfig include"
                        audit_config(child, seen)
                audit_config(candidates[0], set())

        for dependency in target.get("dependencies", []):
            dest = objects[dependency].get("target")
            assert not dest or "Research" not in objects[dest]["name"], "Public dependency includes research"
        for phase in target["buildPhases"]:
            for item in objects[phase].get("files", []):
                build_file = objects[item]
                ref = objects.get(build_file.get("fileRef"), {})
                path = ref.get("path", "")
                assert not re.search(r"Research|TypingLab|PromptDrill|KeyboardTouchPayload", path), (name, path)

    research = targets["HEXMobileResearch"]
    assert all("HEX_RESEARCH" in json.dumps(c.get("buildSettings", {})) for c in configurations(research)), "Research Release flag missing"
    assert all(c["buildSettings"].get("SWIFT_EMIT_LOC_STRINGS") == "NO" for c in configurations(research)), "Research localization extraction enabled"
    assert all("HEX_RESEARCH" in json.dumps(c.get("buildSettings", {})) for c in configurations(targets["HEXKeyboardResearch"])), "Research keyboard log isolation missing"
    assert all(c["buildSettings"].get("SWIFT_EMIT_LOC_STRINGS") == "NO" for c in configurations(targets["HEXKeyboardResearch"])), "Research keyboard localization extraction enabled"
    for source in (root / "ios/HEXResearch").glob("*.swift"):
        text = source.read_text().strip()
        assert text.startswith("#if HEX_RESEARCH") and re.search(r"#endif\b(?:\s*//[^\n]*)?$", text), ("Missing compile guard", source.name)

    # Source gate complements the target graph: reject unguarded research call sites.
    for folder in ("HEXMobile", "HEXShared", "HEXKeyboard", "HEXActivity", "HEXWidgets"):
        for source in (root / "ios" / folder).rglob("*.swift"):
            audit_source(source.read_text(), source.name)

    for catalog in (root / "ios/HEXMobile").rglob("*.xcstrings"):
        audit_resource(catalog)

    if source_only:
        print("PASS: public target/configuration/source isolation; pinned privacy manifest")
        print("Binary gate NOT run (--source-only).")
        return

    app = pathlib.Path(args[0])
    assert app.is_dir() and app.suffix == ".app", "Pass the built public HEX.app"
    info = plistlib.loads((app / "Info.plist").read_bytes())
    assert info["CFBundleIdentifier"] == "anomaly.hex.mobile", "Not the public app"
    audit_public_url_schemes(info)
    assert plistlib.loads((app / "PrivacyInfo.xcprivacy").read_bytes()) == plistlib.loads(manifest.read_bytes()), "Bundled manifest differs"
    extensions = list((app / "PlugIns").glob("*.appex"))
    assert any(plistlib.loads((x / "Info.plist").read_bytes())["CFBundleIdentifier"] == "anomaly.hex.mobile.keyboard" for x in extensions), "Public keyboard missing"
    for bundle in [app] + extensions:
        plist = plistlib.loads((bundle / "Info.plist").read_bytes())
        executable = bundle / plist["CFBundleExecutable"]
        assert executable.is_file(), "Missing executable"
        symbols = subprocess.run(["nm", "-a", str(executable)], capture_output=True, check=True).stdout
        strings = subprocess.check_output(["strings", "-a", str(executable)])
        audit_binary(symbols, strings, bundle.name)
        for path in bundle.rglob("*"):
            assert not re.search(r"Research[A-Za-z0-9_]*|PromptDrill|vocabulary(?:-(?:train|holdout))?\.json", path.name), "Research resource leakage"
            if path.name in ("Info.plist", "PrivacyInfo.xcprivacy") or path.suffix in (".strings", ".loctable"):
                audit_resource(path)
        if plist["CFBundleIdentifier"] == "anomaly.hex.mobile.keyboard":
            expected_keyboard = plistlib.loads((root / "ios/HEXKeyboard/PrivacyInfo.xcprivacy").read_bytes())
            assert plistlib.loads((bundle / "PrivacyInfo.xcprivacy").read_bytes()) == expected_keyboard, "Keyboard manifest differs"
    print("PASS: public app + extensions binary symbols/strings/plists/localizations/resources; target/configuration isolation; pinned privacy manifest")


if __name__ == "__main__":
    main()
