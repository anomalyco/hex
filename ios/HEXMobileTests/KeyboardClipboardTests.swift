import UIKit
import UniformTypeIdentifiers
import XCTest
@testable import HEX

/// The strip's Paste chip: one read per paste, and where to stop iOS's Allow Paste.
@MainActor
final class KeyboardClipboardTests: XCTestCase {
    private var suiteName = ""
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suiteName = "hex.tests.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    func testTheChipReadsTextOrALinkOnce() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        XCTAssertNil(KeyboardClipboardTracker.read(pasteboard))
        pasteboard.url = URL(string: "https://hex.example/a")
        XCTAssertEqual(KeyboardClipboardTracker.read(pasteboard), "https://hex.example/a")
        pasteboard.string = "See you at 7"
        XCTAssertEqual(KeyboardClipboardTracker.read(pasteboard), "See you at 7")
    }

    /// A copied file (an image file included) carries the file's URL too, which `hasStrings`
    /// counts: Paste would type the path. Only text and links paste.
    func testACopiedImageOrFileOffersNoPaste() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer() -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: nil, keyboardType: .default, autocorrectionType: .default, fieldIsEmpty: true,
                hasFullAccess: true, appleKeyboardRoute: { _ in .next }, pasteboard: pasteboard
            )
        }
        let png = UIGraphicsImageRenderer(size: CGSize(width: 2, height: 2)).pngData { context in
            UIColor.red.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 2, height: 2))
        }
        let file = URL(fileURLWithPath: "/private/var/mobile/IMG_0001.png")

        pasteboard.image = UIImage(data: png)
        XCTAssertNil(offer())
        XCTAssertNil(KeyboardClipboardTracker.read(pasteboard))

        pasteboard.items = [[UTType.fileURL.identifier: file]]
        XCTAssertNil(offer(), "a copied file is not text to paste")
        XCTAssertNil(KeyboardClipboardTracker.read(pasteboard))

        pasteboard.items = [[UTType.png.identifier: png, UTType.fileURL.identifier: file.absoluteString]]
        XCTAssertNil(offer(), "a copied image with its file's URL")
        XCTAssertNil(KeyboardClipboardTracker.read(pasteboard))
    }

    func testAPasteThatAskedPointsToTheSettingAFewTimes() {
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        XCTAssertFalse(tracker.needsAllowPasteSetting)
        XCTAssertFalse(tracker.shouldPointToAllowPaste(readDuration: 0.01, refused: false), "Allow: iOS didn't ask")
        XCTAssertFalse(tracker.needsAllowPasteSetting)
        for _ in 0..<KeyboardClipboardTracker.allowPasteHintLimit {
            XCTAssertTrue(tracker.shouldPointToAllowPaste(readDuration: 1.2, refused: false))
            XCTAssertTrue(tracker.needsAllowPasteSetting)
        }
        XCTAssertFalse(
            KeyboardClipboardTracker(defaults: defaults).shouldPointToAllowPaste(readDuration: 1.2, refused: false),
            "after a few, Ask is left alone: someone may want it"
        )
        XCTAssertTrue(tracker.needsAllowPasteSetting, "Hex's app page still remembers iOS prompted")
        XCTAssertTrue(tracker.shouldPointToAllowPaste(readDuration: 0.01, refused: true), "refused: the chip did nothing, always say why")
    }

    func testSilentCrossAppPasteClearsAllowPasteSettingButOwnCopyDoesNot() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)

        XCTAssertTrue(tracker.shouldPointToAllowPaste(readDuration: 1.1, refused: false))
        XCTAssertTrue(tracker.needsAllowPasteSetting)

        // Hex's own copy never prompts iOS, so pasting it fast doesn't prove Allow is on.
        pasteboard.string = "from hex"
        tracker.markOwnedCopy(pasteboard: pasteboard)
        tracker.recordSilentPaste(pasteboard: pasteboard)
        XCTAssertTrue(tracker.needsAllowPasteSetting)

        // A copy from another app pasted without prompting proves Paste from Other Apps is Allow.
        pasteboard.string = "from opencode"
        tracker.recordSilentPaste(pasteboard: pasteboard)
        XCTAssertFalse(tracker.needsAllowPasteSetting)

        // Dismissing hides the app banner until iOS prompts again.
        XCTAssertTrue(tracker.shouldPointToAllowPaste(readDuration: 0.01, refused: true))
        XCTAssertTrue(tracker.needsAllowPasteSetting)
        tracker.dismissAllowPasteSetting()
        XCTAssertFalse(tracker.needsAllowPasteSetting)
    }

    @MainActor
    func testAllowPasteStripNoticeOpensPasteSettings() {
        let model = KeyboardViewModel()
        var opened: [URL] = []
        model.onOpenURL = { opened.append($0) }
        let view = FullKeyboardView(model: model, target: FixtureTextTarget())

        XCTAssertNil(view.allowPasteNotice)
        view.showAllowPasteHint()
        XCTAssertEqual(view.allowPasteNotice, KeyboardClipboardTracker.allowPasteNotice)

        view.stripView.onOpenNotice?()
        XCTAssertNil(view.allowPasteNotice, "tapping Settings clears the strip notice")
        XCTAssertEqual(opened, [KeyboardLaunchRequest.pasteSettings.url])
    }

    func testCodeFromMessagesNeedsApplesKeyboard() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer(appleKeyboard: Bool) -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: .oneTimeCode, keyboardType: .numberPad, autocorrectionType: .default, fieldIsEmpty: true,
                hasFullAccess: true, appleKeyboardRoute: { _ in appleKeyboard ? .next : nil }, pasteboard: pasteboard
            )
        }
        XCTAssertEqual(offer(appleKeyboard: true), .code(canPaste: false))
        XCTAssertNil(offer(appleKeyboard: false), "Hex and Emoji only: the next keyboard gets no code (TestFlight build 56)")
        pasteboard.string = "482913"
        XCTAssertEqual(offer(appleKeyboard: true), .code(canPaste: true))
        XCTAssertEqual(offer(appleKeyboard: false), .paste, "a copied code still pastes")
        XCTAssertEqual(
            tracker.offer(
                textContentType: nil, keyboardType: .default, autocorrectionType: .default, fieldIsEmpty: true,
                hasFullAccess: true, appleKeyboardRoute: { _ in XCTFail("asked outside a code field"); return .next }, pasteboard: pasteboard
            ),
            .paste
        )
    }

    /// Where Apple's keyboard is split (the Duo unfolded and upright) Code from Messages opens
    /// iOS's keyboard list instead of switching: the switch to the next keyboard can end the host
    /// app there (TestFlight build 121), and the list's pick doesn't.
    func testCodeFromMessagesOpensTheListWhereApplesKeyboardSplits() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer(canSwitch: Bool) -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: .oneTimeCode, keyboardType: .numberPad, autocorrectionType: .default, fieldIsEmpty: true,
                hasFullAccess: true, canSwitchKeyboard: canSwitch, appleKeyboardRoute: { _ in .next }, pasteboard: pasteboard
            )
        }
        XCTAssertEqual(offer(canSwitch: true), .code(canPaste: false))
        XCTAssertEqual(offer(canSwitch: false), .code(canPaste: false, opensList: true))
        pasteboard.string = "482913"
        XCTAssertEqual(offer(canSwitch: true), .code(canPaste: true))
        XCTAssertEqual(offer(canSwitch: false), .code(canPaste: true, opensList: true), "a copied code still pastes")
        XCTAssertEqual(FullKeyboardView(model: KeyboardViewModel(), target: FixtureTextTarget()).currentPosture, .phone, "an iPhone knows at once")
    }

    /// TestFlight build 56: ChatGPT's and Capy's message boxes kept Paste and Code from Messages
    /// in place of suggestions. A `.oneTimeCode` box with letters and default autocorrection is
    /// a chat box; Paste shows only while the field is empty, as Apple's keyboard offers a copy.
    func testChipsGiveWayToSuggestionsInAChatBox() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer(
            _ keyboardType: UIKeyboardType, _ autocorrection: UITextAutocorrectionType, empty: Bool = true
        ) -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: .oneTimeCode, keyboardType: keyboardType, autocorrectionType: autocorrection, fieldIsEmpty: empty,
                hasFullAccess: true, appleKeyboardRoute: { _ in .next }, pasteboard: pasteboard
            )
        }
        XCTAssertNil(offer(.default, .default), "a chat box with nothing copied: suggestions")
        XCTAssertEqual(offer(.default, .yes), .code(canPaste: false), "Safari's autocomplete=one-time-code")
        XCTAssertEqual(offer(.default, .no), .code(canPaste: false))
        XCTAssertEqual(offer(.asciiCapableNumberPad, .default), .code(canPaste: false))
        XCTAssertNil(offer(.numberPad, .default, empty: false), "typing a code by hand")
        pasteboard.string = "See you at 7"
        XCTAssertEqual(offer(.default, .default), .paste)
        XCTAssertNil(offer(.default, .default, empty: false), "after a word the strip suggests")
        XCTAssertEqual(offer(.numberPad, .default), .code(canPaste: true))
    }

    /// TestFlight build 147: a username field kept Hex, where nothing offers a saved login (iOS
    /// offers them only in Apple's keyboard's bar). An empty username or password field shows
    /// Passwords, which reaches Apple's keyboard by Code from Messages' route; never with only
    /// Hex and Emoji, never once something is typed, and never in an email field, which a
    /// keyboard can't tell from one outside a login form. Deciding reads only whether the field
    /// is empty, as Paste always did.
    func testPasswordsChipLeadsLoginFieldsToApplesKeyboard() {
        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer(
            _ type: UITextContentType?, empty: Bool = true, route: KeyboardInputModes.Route? = .next, canSwitch: Bool = true
        ) -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: type, keyboardType: .default, autocorrectionType: .no, fieldIsEmpty: empty,
                hasFullAccess: true, canSwitchKeyboard: canSwitch,
                appleKeyboardRoute: { numberPad in XCTAssertFalse(numberPad); return route }, pasteboard: pasteboard
            )
        }
        XCTAssertEqual(offer(.username), .passwords(canPaste: false))
        XCTAssertEqual(offer(.password), .passwords(canPaste: false))
        XCTAssertEqual(offer(.newPassword), .passwords(canPaste: false))
        XCTAssertEqual(offer(.username, route: .list), .passwords(canPaste: false, opensList: true), "Emoji or another keyboard on")
        XCTAssertEqual(offer(.username, canSwitch: false), .passwords(canPaste: false, opensList: true), "the Duo split")
        XCTAssertNil(offer(.username, route: nil), "only Hex: nothing to switch to")
        XCTAssertNil(offer(.username, empty: false))
        XCTAssertNil(offer(.emailAddress))
        XCTAssertNil(offer(nil))
        pasteboard.string = "ryan@example.com"
        XCTAssertEqual(offer(.username), .passwords(canPaste: true))
        XCTAssertEqual(offer(.username, route: nil), .paste)

        let strip = KeyboardStripView()
        strip.update(suggestions: [], showsUndo: false, statusText: nil, clipboard: .passwords(canPaste: false))
        let chip = strip.words.subviews.compactMap { $0 as? UIButton }.first { $0.configuration?.title == "Passwords" }
        XCTAssertEqual(chip?.isHidden, false)
        XCTAssertEqual(chip?.accessibilityHint, "Switches to the next keyboard, where iOS offers your saved passwords")
    }

    func testApplesKeyboardIsNotEmojiOrAnExtension() {
        typealias Mode = KeyboardInputModes.Mode
        let english = Mode(primaryLanguage: "en-US", className: "UIKeyboardInputMode")
        let hex = Mode(primaryLanguage: "en-US", className: "UIKeyboardExtensionInputMode")
        let emoji = Mode(primaryLanguage: "emoji", className: "UIKeyboardInputMode")
        XCTAssertTrue(KeyboardInputModes.hasAppleKeyboard([hex, emoji, english]))
        XCTAssertFalse(KeyboardInputModes.hasAppleKeyboard([hex, emoji]))
        XCTAssertFalse(KeyboardInputModes.hasAppleKeyboard([hex]))
        XCTAssertFalse(KeyboardInputModes.hasAppleKeyboard([hex, hex, emoji]), "another third-party keyboard gets no code either")
    }

    /// TestFlight build 126: in Safari's one-time-code field the switch landed on Emoji or another
    /// third-party keyboard about half the time; on a number pad it always reached Apple's. Where
    /// it could miss, the chip opens iOS's keyboard list instead.
    func testCodeFromMessagesOpensTheListWhereTheSwitchCouldMissApplesKeyboard() {
        typealias Mode = KeyboardInputModes.Mode
        let english = Mode(primaryLanguage: "en-US", className: "UIKeyboardInputMode")
        let french = Mode(primaryLanguage: "fr-FR", className: "UIKeyboardInputMode")
        let hex = Mode(primaryLanguage: "en-US", className: "UIKeyboardExtensionInputMode")
        let other = Mode(primaryLanguage: "en-US", className: "UIKeyboardExtensionInputMode")
        let emoji = Mode(primaryLanguage: "emoji", className: "UIKeyboardInputMode")
        for modes in [[english, hex], [hex, english], [english, french, hex]] {
            XCTAssertEqual(KeyboardInputModes.route(modes, numberPad: false), .next)
            XCTAssertEqual(KeyboardInputModes.route(modes, numberPad: true), .next)
        }
        for modes in [[english, emoji, hex], [hex, emoji, english], [hex, other, english], [english, hex, other]] {
            XCTAssertEqual(KeyboardInputModes.route(modes, numberPad: false), .list)
            XCTAssertEqual(KeyboardInputModes.route(modes, numberPad: true), .next)
        }
        XCTAssertNil(KeyboardInputModes.route([hex, emoji], numberPad: true))

        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        func offer(_ keyboardType: UIKeyboardType, fullAccess: Bool = true) -> KeyboardClipboardOffer? {
            tracker.offer(
                textContentType: .oneTimeCode, keyboardType: keyboardType, autocorrectionType: .yes, fieldIsEmpty: true,
                hasFullAccess: fullAccess, appleKeyboardRoute: { numberPad in
                    KeyboardInputModes.route([english, emoji, hex], numberPad: numberPad)
                }, pasteboard: pasteboard
            )
        }
        XCTAssertEqual(offer(.default), .code(canPaste: false, opensList: true), "Safari's field with Emoji on")
        XCTAssertEqual(offer(.numberPad), .code(canPaste: false))
        XCTAssertEqual(offer(.default, fullAccess: false), .code(canPaste: false, opensList: true), "needs no Full Access")
        pasteboard.string = "482913"
        XCTAssertEqual(offer(.default), .code(canPaste: true, opensList: true))
        XCTAssertEqual(offer(.numberPad, fullAccess: false), .code(canPaste: false), "no Paste without Full Access")
    }

    // MARK: - Settings › Labs › Keyboard › Clipboard history

    private func makeTempStoreURL() -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-clip-tests-\(UUID().uuidString)", isDirectory: true)
        addTeardownBlock {
            try? FileManager.default.removeItem(at: dir)
        }
        return dir.appendingPathComponent("clips.json")
    }

    func testClipboardHistoryDefaultsOffAndToggleOffWipesClipsWhileKeepingDictations() throws {
        let settings = ClipboardHistorySettings(defaults: defaults)
        XCTAssertFalse(settings.isEnabled, "Clipboard history Lab must default to OFF")
        XCTAssertFalse(ClipboardHistorySettings(defaults: nil).isEnabled)
        XCTAssertEqual(settings.retention, .oneDay)

        let url = makeTempStoreURL()
        let store = ClipboardHistoryStore(fileURL: url, settings: settings, writesSynchronously: true)
        settings.setEnabled(true, store: store)
        settings.lastSeenChangeCount = 42
        settings.pasteAccessNeedsAllow = true

        let clip = try XCTUnwrap(store.addClip("Unpinned copy"))
        let pinned = try XCTUnwrap(store.addClip("Pinned copy"))
        store.setPinned(true, id: pinned.id)
        let dictation = try XCTUnwrap(store.addDictation("Spoken note"))
        XCTAssertEqual(store.entries.count, 3)
        XCTAssertTrue(FileManager.default.fileExists(atPath: url.path))

        // Verify backup exclusion and owner-only 0o600 permissions.
        let values = try url.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertEqual(values.isExcludedFromBackup, true)
        let attrs = try FileManager.default.attributesOfItem(atPath: url.path)
        let mode = (attrs[.posixPermissions] as? NSNumber)?.intValue
        XCTAssertEqual(mode, 0o600)

        // Turning OFF wipes all clips (pinned and unpinned) and tracking state, keeping dictations.
        settings.setEnabled(false, store: store)
        XCTAssertFalse(settings.isEnabled)
        XCTAssertNil(settings.lastSeenChangeCount)
        XCTAssertFalse(settings.pasteAccessNeedsAllow)
        XCTAssertEqual(store.entries.map(\.id), [dictation.id])
        XCTAssertFalse(store.entries.contains(where: { $0.id == clip.id || $0.id == pinned.id }))

        // Fresh reload confirms deletion persisted to disk.
        let reloaded = ClipboardHistoryStore(fileURL: url, settings: settings, writesSynchronously: true)
        XCTAssertEqual(reloaded.reload().map(\.text), ["Spoken note"])

        // Clearing last dictation removes clips.json completely.
        reloaded.delete(id: dictation.id)
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
    }

    func testClipboardHistoryDedupBumpsTimestampAndPreservesPin() throws {
        let settings = ClipboardHistorySettings(defaults: defaults)
        let store = ClipboardHistoryStore(fileURL: makeTempStoreURL(), settings: settings, writesSynchronously: true)
        let t0 = Date(timeIntervalSince1970: 1_700_000_000)
        let t1 = t0.addingTimeInterval(30)
        let t2 = t0.addingTimeInterval(90)

        let first = try XCTUnwrap(store.addClip("Alpha", now: t0))
        store.setPinned(true, id: first.id, now: t0)
        let second = try XCTUnwrap(store.addClip("Beta", now: t1))
        store.setPinned(true, id: second.id, now: t1)
        XCTAssertEqual(store.entries.map(\.text), ["Beta", "Alpha"])

        let bumped = try XCTUnwrap(store.addClip("Alpha", fromUniversalClipboard: true, now: t2))
        XCTAssertEqual(bumped.id, first.id)
        XCTAssertTrue(bumped.pinned, "dedup must preserve pinned state")
        XCTAssertTrue(bumped.fromUniversalClipboard)
        XCTAssertEqual(bumped.createdAt, t2)
        XCTAssertEqual(store.entries.count, 2)
        XCTAssertEqual(store.entries.map(\.text), ["Alpha", "Beta"])

        // Unpinned clip dedup also bumps without creating a duplicate.
        _ = store.addClip("Gamma", now: t0)
        _ = store.addClip("Delta", now: t1)
        _ = store.addClip("Gamma", now: t2)
        let unpinned = store.entries.filter { !$0.pinned }
        XCTAssertEqual(unpinned.map(\.text), ["Gamma", "Delta"])
    }

    func testClipboardHistoryRetentionPruningNeverDeletesPinnedClipsOrDictations() throws {
        let settings = ClipboardHistorySettings(defaults: defaults)
        let url = makeTempStoreURL()
        let now = Date(timeIntervalSince1970: 1_765_000_000)

        settings.retention = .forever
        let store = ClipboardHistoryStore(fileURL: url, settings: settings, writesSynchronously: true)
        let pinnedOld = try XCTUnwrap(store.addClip("Pinned 30d", now: now.addingTimeInterval(-30 * 86_400)))
        store.setPinned(true, id: pinnedOld.id, now: now)
        _ = store.addDictation("Dictation 30d", now: now.addingTimeInterval(-30 * 86_400))
        _ = store.addClip("Clip 30m", now: now.addingTimeInterval(-30 * 60))
        _ = store.addClip("Clip 2h", now: now.addingTimeInterval(-2 * 3600))
        _ = store.addClip("Clip 3d", now: now.addingTimeInterval(-3 * 86_400))
        _ = store.addClip("Clip 10d", now: now.addingTimeInterval(-10 * 86_400))

        XCTAssertEqual(store.filtered(.all, now: now).count, 6)

        settings.retention = .sevenDays
        XCTAssertEqual(
            Set(store.filtered(.all, now: now).map(\.text)),
            ["Pinned 30d", "Dictation 30d", "Clip 30m", "Clip 2h", "Clip 3d"]
        )

        settings.retention = .oneDay
        XCTAssertEqual(
            Set(store.filtered(.all, now: now).map(\.text)),
            ["Pinned 30d", "Dictation 30d", "Clip 30m", "Clip 2h"]
        )

        settings.retention = .oneHour
        let reloaded = ClipboardHistoryStore(fileURL: url, settings: settings, writesSynchronously: true)
        XCTAssertEqual(
            Set(reloaded.reload(now: now).map(\.text)),
            ["Pinned 30d", "Dictation 30d", "Clip 30m"]
        )
    }

    func testClipboardHistoryCapsAndTruncation() throws {
        let settings = ClipboardHistorySettings(defaults: defaults)
        settings.retention = .forever
        let store = ClipboardHistoryStore(fileURL: makeTempStoreURL(), settings: settings, writesSynchronously: true)
        let base = Date(timeIntervalSince1970: 1_765_000_000)

        for i in 0..<35 {
            let entry = try XCTUnwrap(store.addClip("pin-\(i)", now: base.addingTimeInterval(Double(i))))
            store.setPinned(true, id: entry.id, now: base.addingTimeInterval(Double(i)))
        }
        for i in 0..<50 {
            _ = store.addClip("clip-\(i)", now: base.addingTimeInterval(Double(100 + i)))
        }
        for i in 0..<38 {
            _ = store.addDictation("dict-\(i)", now: base.addingTimeInterval(Double(200 + i)))
        }

        let counts = store.counts(now: base.addingTimeInterval(500))
        XCTAssertEqual(counts.unpinnedClips, ClipboardHistoryStore.maxRecentClips)
        XCTAssertEqual(counts.pinnedClips, ClipboardHistoryStore.maxPinnedClips)
        XCTAssertEqual(counts.dictations, ClipboardHistoryStore.maxDictations)
        XCTAssertEqual(counts.summaryText, "70 clips · 30 pinned")

        let huge = String(repeating: "x", count: ClipboardCleaner.maxCharacters + 500)
        let saved = try XCTUnwrap(store.addClip(huge, now: base.addingTimeInterval(600)))
        XCTAssertEqual(saved.text.count, ClipboardCleaner.maxCharacters)
    }

    func testClipboardHistoryPrivacySkips() {
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes([]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text", "org.nspasteboard.ConcealedType"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text", "org.nspasteboard.TransientType"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text", "org.nspasteboard.AutoGeneratedType"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text", "com.agilebits.onepassword"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text", "com.apple.password-manager.secret"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.file-url"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.png", "public.file-url"]))
        XCTAssertFalse(ClipboardPrivacy.isAllowedPasteboardTypes(["public.png"]))
        XCTAssertTrue(ClipboardPrivacy.isAllowedPasteboardTypes(["public.utf8-plain-text"]))
        XCTAssertTrue(ClipboardPrivacy.isAllowedPasteboardTypes(["public.plain-text"]))
        XCTAssertTrue(ClipboardPrivacy.isAllowedPasteboardTypes(["public.url"]))
        XCTAssertTrue(ClipboardPrivacy.isAllowedPasteboardTypes(["public.file-url", "public.utf8-plain-text"]))

        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: true, textContentType: nil))
        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .password))
        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .newPassword))
        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .oneTimeCode))
        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .username))
        XCTAssertTrue(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .creditCardNumber))
        XCTAssertFalse(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: .emailAddress))
        XCTAssertFalse(ClipboardPrivacy.isSensitiveField(isSecureTextEntry: false, textContentType: nil))

        let store = ClipboardHistoryStore(
            fileURL: makeTempStoreURL(),
            settings: ClipboardHistorySettings(defaults: defaults),
            writesSynchronously: true
        )
        XCTAssertNil(store.addClip(""))
        XCTAssertNil(store.addClip("   \n\t  "))
        XCTAssertNil(store.addDictation("  \n "))

        let pasteboard = UIPasteboard.withUniqueName()
        defer { UIPasteboard.remove(withName: pasteboard.name) }
        let tracker = KeyboardClipboardTracker(defaults: defaults)
        pasteboard.string = "owned"
        tracker.markOwnedCopy(pasteboard: pasteboard)
        XCTAssertTrue(tracker.isOwnedCopy(changeCount: pasteboard.changeCount))
        pasteboard.string = "external"
        XCTAssertFalse(tracker.isOwnedCopy(changeCount: pasteboard.changeCount))
    }

    func testClipboardCleanPasteStripsTrackingParamsAndNormalizesText() {
        let yt = "https://www.youtube.com/watch?v=abc123&si=track99&utm_source=share&t=42s"
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(yt), "https://www.youtube.com/watch?v=abc123&t=42s")
        XCTAssertEqual(ClipboardCleaner.hostDomain(for: yt), "youtube.com")

        let search = "https://example.com/search?q=hex&fbclid=fb1&gclid=gc2&mc_cid=m1&ref_src=twsrc"
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(search), "https://example.com/search?q=hex")

        let xPost = "https://x.com/anomaly/status/12345?s=20&t=xyz987&utm_campaign=launch"
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(xPost), "https://x.com/anomaly/status/12345")

        let twitterPost = "https://mobile.twitter.com/anomaly/status/99?s=46&t=abc&lang=en"
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(twitterPost), "https://mobile.twitter.com/anomaly/status/99?lang=en")

        let allTracking = "https://github.com/anomalyco/hex?utm_source=x&igshid=123"
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(allTracking), "https://github.com/anomalyco/hex")

        let messy = "  \nHello\u{00A0}world   \r\n\r\n\r\nSecond line\t \n\n  "
        XCTAssertEqual(ClipboardCleaner.cleanForPaste(messy), "Hello world\n\nSecond line")
        XCTAssertFalse(ClipboardCleaner.isHTTPURL("not a url at all"))
        XCTAssertFalse(ClipboardCleaner.isHTTPURL("file:///tmp/secret.txt"))
    }

    func testClipboardTimeBucketsAndFilterPills() throws {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(secondsFromGMT: 0)!
        let now = try XCTUnwrap(calendar.date(from: DateComponents(year: 2026, month: 12, day: 7, hour: 15, minute: 30)))

        let settings = ClipboardHistorySettings(defaults: defaults)
        settings.retention = .forever
        let store = ClipboardHistoryStore(fileURL: makeTempStoreURL(), settings: settings, writesSynchronously: true)

        let pinned = try XCTUnwrap(store.addClip("Pinned snippet", now: now.addingTimeInterval(-4 * 86_400)))
        store.setPinned(true, id: pinned.id, now: now)
        _ = store.addClip("Just copied", now: now.addingTimeInterval(-90))
        _ = store.addClip("https://github.com/anomalyco/hex", now: now.addingTimeInterval(-2 * 3600))
        _ = store.addDictation("Voice note from yesterday", now: now.addingTimeInterval(-24 * 3600))
        _ = store.addClip("Older note", now: now.addingTimeInterval(-3 * 86_400))

        let allSections = store.sections(for: .all, now: now, calendar: calendar)
        XCTAssertEqual(allSections.map(\.bucket), [.pinned, .justNow, .earlierToday, .yesterday, .older])
        XCTAssertEqual(allSections[0].entries.map(\.text), ["Pinned snippet"])
        XCTAssertEqual(allSections[1].entries.map(\.text), ["Just copied"])
        XCTAssertEqual(allSections[2].entries.map(\.text), ["https://github.com/anomalyco/hex"])
        XCTAssertEqual(allSections[3].entries.map(\.text), ["Voice note from yesterday"])
        XCTAssertEqual(allSections[4].entries.map(\.text), ["Older note"])

        XCTAssertEqual(store.filtered(.pinned, now: now).map(\.text), ["Pinned snippet"])
        XCTAssertEqual(store.filtered(.links, now: now).map(\.text), ["https://github.com/anomalyco/hex"])
        XCTAssertEqual(store.filtered(.dictations, now: now).map(\.text), ["Voice note from yesterday"])

        // Clear unpinned clips keeps pinned clips and dictations intact.
        store.clearUnpinnedClips(now: now)
        XCTAssertEqual(Set(store.entries.map(\.text)), ["Pinned snippet", "Voice note from yesterday"])
    }

    func testClipboardPanelPreservesKeyboardHeightAndHidesInPasswordFields() throws {
        let settings = ClipboardHistorySettings(defaults: defaults)
        settings.isEnabled = true
        let store = ClipboardHistoryStore(fileURL: makeTempStoreURL(), settings: settings, writesSynchronously: true)
        _ = store.addClip("Quick reply text")

        let target = FixtureTextTarget(text: "")
        let model = KeyboardViewModel()
        model.hasFullAccess = true
        let view = FullKeyboardView(model: model, target: target)
        view.clipboardStore = store
        view.clipboardHistoryOverride = true
        view.frame = CGRect(x: 0, y: 0, width: 402, height: view.preferredHeight)
        view.layoutIfNeeded()

        let heightBefore = view.preferredHeight
        view.openClipboardPanel()
        XCTAssertTrue(view.isShowingClipboard)
        XCTAssertEqual(view.preferredHeight, heightBefore, "opening Clipboard panel must never jump keyboard height")
        XCTAssertEqual(view.clipboardPanel?.frame, view.bounds)

        // Inserting closes the panel and types the clip.
        let entry = try XCTUnwrap(store.entries.first)
        view.clipboardPanel?.onInsert?(entry)
        XCTAssertFalse(view.isShowingClipboard)
        XCTAssertEqual(target.text, "Quick reply text")
        XCTAssertEqual(view.preferredHeight, heightBefore)

        // Password fields block opening the panel and hide the strip chip.
        let secureTarget = FixtureTextTarget(text: "")
        secureTarget.isSecureTextEntry = true
        let secureView = FullKeyboardView(model: model, target: secureTarget)
        secureView.clipboardStore = store
        secureView.clipboardHistoryOverride = true
        XCTAssertFalse(secureView.showsClipboardHistoryInStrip)
        secureView.openClipboardPanel()
        XCTAssertFalse(secureView.isShowingClipboard)
    }
}
