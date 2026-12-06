"""Regression checks for the public iOS privacy gate."""
import importlib.util
import pathlib
import plistlib
import tempfile
import unittest

spec = importlib.util.spec_from_file_location(
    "audit_ios_privacy", pathlib.Path(__file__).with_name("audit-ios-privacy.py")
)
audit = importlib.util.module_from_spec(spec)
spec.loader.exec_module(audit)


class PrivacyGateTests(unittest.TestCase):
    def test_debug_object_checkout_path_is_not_a_research_symbol(self):
        audit.audit_binary(
            b"0000000000000000 - 00 0001 OSO /build/hex-research-feature/Objects/ContentView.o\n"
            b"0000000000000000 a /build/hex-research-feature/Objects/HEX.swiftmodule\n",
            b"Keyboard settings", "HEX.app",
        )
        for symbols, strings in (
            (b"0000000000000000 - 00 0001 OSO /build/Objects/ResearchDrop.o", b""),
            (b"0000000000000000 - 00 0000 SO /build/HEXResearch/", b""),
            (b"0000000000000000 t _$s3HEX12ResearchDrop", b""),
            (b"0000000000000000 a /build/Objects/HEXResearch.swiftmodule", b""),
            (b"", b"hexresearch://configure"),
            (b"", b"/build/hex-research-feature/file"),
        ):
            with self.subTest(symbols=symbols, strings=strings), self.assertRaises(AssertionError):
                audit.audit_binary(symbols, strings, "HEX.app")

    def test_setup_scheme_is_rejected_in_public_plist(self):
        audit.audit_public_url_schemes({})
        audit.audit_public_url_schemes({"CFBundleURLTypes": [{"CFBundleURLSchemes": ["hex-dictation"]}]})
        for scheme in ("hexresearch", "HexResearch", "HEXRESEARCH"):
            with self.subTest(scheme=scheme), self.assertRaises(AssertionError):
                audit.audit_public_url_schemes({"CFBundleURLTypes": [
                    {"CFBundleURLSchemes": ["hex-dictation"]},
                    {"CFBundleURLSchemes": [scheme]},
                ]})

    def test_setup_scheme_is_rejected_in_binary_resource(self):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "Info.plist"
            path.write_bytes(plistlib.dumps({"CFBundleURLTypes": [
                {"CFBundleURLSchemes": ["hexresearch"]},
            ]}, fmt=plistlib.FMT_BINARY))
            with self.assertRaises(AssertionError):
                audit.audit_resource(path)

    def test_commented_endif_does_not_hide_public_code(self):
        with self.assertRaises(AssertionError):
            audit.audit_source(
                "#if HEX_RESEARCH\nResearchDrop()\n#endif // HEX_RESEARCH\nResearchKeychain()",
                "Fixture.swift",
            )

    def test_commented_else_does_not_hide_public_code(self):
        with self.assertRaises(AssertionError):
            audit.audit_source(
                "#if HEX_RESEARCH\nResearchDrop()\n#else // public\nPromptDrill()\n#endif",
                "Fixture.swift",
            )

    def test_nested_and_elseif_guards(self):
        audit.audit_source(
            "#if DEBUG\nlet x = 1\n#elseif HEX_RESEARCH // internal\n"
            "#if canImport(UIKit)\nResearchFutureType()\n#else // fallback\n"
            "KeyboardTouchPayload()\n#endif // nested\n#endif // outer",
            "Fixture.swift",
        )
        with self.assertRaises(AssertionError):
            audit.audit_source(
                "#if DEBUG\nlet x = 1\n#elseif HEX_RESEARCH\nResearchDrop()\n"
                "#else // public\nResearchFutureType()\n#endif",
                "Fixture.swift",
            )

    def test_research_app_group_keys_stay_out_of_public_code(self):
        for key in (
            "research.typingLogs",
            "research.keyboard.fullAccessOn",
            "research.keyboard.fullAccessOff",
            "anomaly.hex.mobile.research.keyboard.fullAccess",
        ):
            with self.subTest(key=key), self.assertRaises(AssertionError):
                audit.audit_binary(b"", key.encode(), "HEX.app")
            with self.subTest(source=key), self.assertRaises(AssertionError):
                audit.audit_source(f'static let key = "{key}"', "Fixture.swift")
        audit.audit_binary(b"", b"experiments.typingLogs\nkeyboard.fullAccessOn\nkeyboard.fullAccessOff", "HEX.app")
        audit.audit_source(
            '#if HEX_RESEARCH\nstatic let key = "research.typingLogs"\n'
            '#else\nstatic let key = "experiments.typingLogs"\n#endif',
            "Fixture.swift",
        )

    def test_unclosed_condition_fails_closed(self):
        with self.assertRaises(AssertionError):
            audit.audit_source("#if HEX_RESEARCH\nResearchDrop()", "Fixture.swift")

    def test_research_identifiers_are_not_a_fixed_catalog(self):
        for name in ("ResearchKeychain", "ResearchFutureType", "PromptDrill", "KeyboardTouchPayload"):
            with self.subTest(name=name), self.assertRaises(AssertionError):
                audit.audit_source(name + "()", "Fixture.swift")

    def test_binary_plists_and_localizations_are_inspected(self):
        with tempfile.TemporaryDirectory() as directory:
            for name, value in (
                ("Info.plist", {"CFBundleURLTypes": [{"CFBundleURLSchemes": ["hex-research-dictation"]}]}),
                ("PrivacyInfo.xcprivacy", {"ResearchFutureType": True}),
                ("Localizable.strings", {"title": "Drop last 60s session"}),
                ("Localizable.loctable", {"en": {"title": "Typing lab"}}),
            ):
                with self.subTest(name=name):
                    path = pathlib.Path(directory) / name
                    path.write_bytes(plistlib.dumps(value, fmt=plistlib.FMT_BINARY))
                    with self.assertRaises(AssertionError):
                        audit.audit_resource(path)
                    path.write_bytes(plistlib.dumps({"title": "Keyboard settings"}))
                    audit.audit_resource(path)

    def test_utf16_strings_are_inspected(self):
        with tempfile.TemporaryDirectory() as directory:
            path = pathlib.Path(directory) / "Localizable.strings"
            path.write_bytes('"title" = "Approve & send to Crucible";'.encode("utf-16"))
            with self.assertRaises(AssertionError):
                audit.audit_resource(path)


if __name__ == "__main__":
    unittest.main()
