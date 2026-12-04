#!/usr/bin/env python3
"""Fail closed on research code, configuration, resources or symbols in the public app."""
import hashlib
import json
import pathlib
import plistlib
import re
import subprocess
import sys

root = pathlib.Path(sys.argv[1])
args = sys.argv[2:]
if len(args) != 1:
    raise SystemExit("usage: scripts/audit-ios-privacy.sh --source-only | /path/to/HEX.app")
source_only = args[0] == "--source-only"
manifest = root / "ios/HEXMobile/PrivacyInfo.xcprivacy"
expected = "f38609ad410e0dcbf284af041f439855d8b0cf09a200e5d5eef60f019d0c2451"
assert hashlib.sha256(manifest.read_bytes()).hexdigest() == expected, "Public privacy manifest changed"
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

for name in ("HEXMobile", "HEXKeyboard", "HEXWidgets"):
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
for source in (root / "ios/HEXResearch").glob("*.swift"):
    text = source.read_text().strip()
    assert text.startswith("#if HEX_RESEARCH") and text.endswith("#endif"), ("Missing compile guard", source.name)

# Source gate complements the target graph: reject unguarded research call sites.
for folder in ("HEXMobile", "HEXShared", "HEXKeyboard"):
    for source in (root / "ios" / folder).rglob("*.swift"):
        stack = []
        active = False
        for line in source.read_text().splitlines():
            stripped = line.strip()
            if stripped.startswith("#if "):
                research = stripped == "#if HEX_RESEARCH"
                stack.append((active, research))
                active = active or research
            elif stripped.startswith("#elseif ") and stack:
                parent, _ = stack[-1]
                active = parent or stripped == "#elseif HEX_RESEARCH"
            elif stripped == "#else" and stack:
                parent, research = stack[-1]
                active = parent if research else active
            elif stripped == "#endif" and stack:
                active, _ = stack.pop()
            elif not active:
                assert not re.search(r"ResearchSieve|ResearchPreview|ResearchSession|TypingLabView|/v1/drops/|ResearchTransport", line), source.name

if source_only:
    print("PASS: public target/configuration/source isolation; pinned privacy manifest")
    print("Binary gate NOT run (--source-only).")
    raise SystemExit(0)

app = pathlib.Path(args[0])
assert app.is_dir() and app.suffix == ".app", "Pass the built public HEX.app"
info = plistlib.loads((app / "Info.plist").read_bytes())
assert info["CFBundleIdentifier"] == "anomaly.hex.mobile", "Not the public app"
assert plistlib.loads((app / "PrivacyInfo.xcprivacy").read_bytes()) == plistlib.loads(manifest.read_bytes()), "Bundled manifest differs"
extensions = list((app / "PlugIns").glob("*.appex"))
assert any(plistlib.loads((x / "Info.plist").read_bytes())["CFBundleIdentifier"] == "anomaly.hex.mobile.keyboard" for x in extensions), "Public keyboard missing"
for bundle in [app] + extensions:
    plist = plistlib.loads((bundle / "Info.plist").read_bytes())
    executable = bundle / plist["CFBundleExecutable"]
    assert executable.is_file(), "Missing executable"
    symbols = subprocess.run(["nm", "-a", str(executable)], capture_output=True, check=True).stdout
    strings = subprocess.check_output(["strings", "-a", str(executable)])
    forbidden = rb"HEX_RESEARCH|ResearchSieve|ResearchTransport|ResearchDrop|ResearchPreview|TypingLabView|PromptDrill|KeyboardTouchPayload|hex\.keyboard\.research|/v1/drops/|real_drop_features|prompt_drill"
    assert not re.search(forbidden, symbols + strings), f"Research binary leakage in {bundle.name}"
    for path in bundle.rglob("*"):
        assert not re.search(r"HEXResearch|ResearchSieve|PromptDrill|vocabulary-(train|holdout)", path.name), "Research resource leakage"
print("PASS: public app + keyboard binary symbols/strings/resources; target/configuration isolation; pinned privacy manifest")
