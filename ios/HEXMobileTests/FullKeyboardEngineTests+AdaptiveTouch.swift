import UIKit
import XCTest
@testable import HEX

extension FullKeyboardEngineTests {
    private func adaptive(on keys: FullKeyboardEngine? = nil) -> AdaptiveTouch {
        let touch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: defaults))
        (keys ?? engine).adaptiveTouch = touch
        return touch
    }

    private func learned(_ touch: AdaptiveTouch) -> (weak: Int, picked: Int, strong: Int) {
        touch.model.contexts.reduce((0, 0, 0)) { ($0.0 + Int($1.weak), $0.1 + Int($1.picked), $0.2 + Int($1.strong)) }
    }

    /// Admits `taps` labelled taps landing `dx` key pitches right of each key's stock centre,
    /// over `sessions` keyboard sessions.
    private func teach(_ touch: AdaptiveTouch, dx: CGFloat, dy: CGFloat = 0, taps: Int = 240, sessions: Int = 3) throws {
        let geometry = try XCTUnwrap(touch.geometry)
        for n in 0..<taps {
            if n % max(1, taps / sessions) == 0 { touch.beginSession() }
            let s = n % geometry.letters.count
            let f = geometry.frames[s]
            let p = CGPoint(
                x: f.midX + dx * geometry.pitch.width,
                y: f.midY + dy * geometry.pitch.height
            )
            touch.admit(slot: s, point: p, quality: AdaptiveTouch.weakQuality)
        }
    }

    func testAdaptiveTouchLearnsFromAWordOnlyOnceTheNextOneShowsItStood() {
        let touch = adaptive()
        type("hello ")
        XCTAssertEqual(learned(touch).weak, 0, "a word waits for the next one")
        type("world ")
        XCTAssertEqual(learned(touch).weak, 5)
        target.insertText("x")
        engine.textDidChange()
        type(" again ")
        XCTAssertEqual(learned(touch).weak, 5, "the host changed the text: \"world\" teaches nothing")
    }

    func testAdaptiveTouchStagingRollbackDropsEditedPreviousWordWithZeroContamination() {
        let touch = adaptive()
        type("car ")
        XCTAssertEqual(learned(touch).weak, 0)
        // Backspace withdraws "car" from pending; second Backspace removes "r".
        engine.deleteBackward()
        engine.deleteBackward()
        type("t ")
        XCTAssertEqual(target.text, "cat ")
        XCTAssertEqual(learned(touch).weak, 0, "still staged until the following word completes")
        type("is ")
        XCTAssertEqual(target.text, "cat is ")
        XCTAssertEqual(learned(touch).weak, 3, "only cat's three clean taps commit")
        XCTAssertEqual(learned(touch).strong, 0, "dead-center cognitive typo on r (1.0 pitch) causes zero contamination")
    }

    func testAdaptiveTouchNeverLearnsFromAutocorrectedRevertedOrOOVWords() {
        let touch = adaptive()
        type("teh ")
        XCTAssertEqual(target.text, "the ")
        type("cat ")
        XCTAssertEqual(learned(touch).weak, 0, "an autocorrection left in place never confirms itself")

        // Reverting an autocorrected typo via Backspace + .revert never contaminates the bias store.
        type("teh ")
        engine.deleteBackward()
        XCTAssertEqual(engine.suggestions.first?.kind, .revert)
        engine.acceptSuggestion(engine.suggestions[0])
        type(" dog ")
        XCTAssertEqual(target.text, "the cat teh dog ")
        XCTAssertEqual(learned(touch).strong, 0, "reverted typo teaches nothing")

        // An OOV key-mash that autocorrect could not replace also teaches nothing.
        type("qxjkl ")
        type("it ")
        XCTAssertEqual(learned(touch).weak, 3 + 3, "only \"cat\" and \"dog\" taught; reverted \"teh\" and OOV \"qxjkl\" taught 0")
    }

    func testAdaptiveTouchAdmitsBorderSlipEraseRetypeWithinGateAndRejectsFarMisses() throws {
        let touch = adaptive()
        let geometry = try XCTUnwrap(touch.geometry)
        let tKey = try XCTUnwrap(engine.layout.key(.character("t")))
        type("ca")
        // Border slip inside 'r' just left of 't' (0.62 pitch from 't' <= 0.85 gate).
        let borderSlip = CGPoint(x: tKey.frame.midX - 0.62 * geometry.pitch.width, y: tKey.frame.midY)
        tapAt(borderSlip)
        XCTAssertEqual(target.text, "car")
        engine.deleteBackward()
        type("t is it ")
        XCTAssertEqual(target.text, "cat is it ")
        XCTAssertEqual(learned(touch).strong, 1, "border slip on r within 0.85 pitch teaches t")
        XCTAssertEqual(learned(touch).weak, 3 + 2)

        // Far cognitive slip ('p' is ~5 pitches from 't'): rejected by the 0.85-pitch gate.
        type("cat")
        engine.deleteBackward()
        type("p it is ")
        XCTAssertEqual(learned(touch).strong, 1)
    }

    func testAdaptiveTouchLearnsFromAPickedSuggestionWithinGate() throws {
        let touch = adaptive()
        let geometry = try XCTUnwrap(touch.geometry)
        let eKey = try XCTUnwrap(engine.layout.key(.character("e")))
        type("th")
        let borderW = CGPoint(x: eKey.frame.midX - 0.62 * geometry.pitch.width, y: eKey.frame.midY)
        tapAt(borderW)
        XCTAssertEqual(target.text, "thw")
        engine.acceptSuggestion(KeyboardSuggestion(displayText: "the", replacement: "the", kind: .secondary))
        type("hel")
        engine.acceptSuggestion(KeyboardSuggestion(displayText: "hello", replacement: "hello", kind: .secondary))
        type("is it ")
        XCTAssertEqual(target.text, "the hello is it ")
        XCTAssertEqual(learned(touch).picked, 3, "t, h, and border-slipped w->e all within 0.85 pitch")
        XCTAssertEqual(learned(touch).weak, 2, "prefix completion teaches nothing; \"is\" as typed")
    }

    func testAdaptiveTouchKeepsClaimedAndStripTouchesOutOfItsLabels() throws {
        engine.letterOdds = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let touch = adaptive()
        let e = engine.layout.key(.character("e"))!
        let d = engine.layout.key(.character("d"))!
        type("th")
        tapAt(CGPoint(x: max(e.frame.minX, d.frame.minX) + 4, y: e.hitFrame.maxY + 2))
        XCTAssertEqual(target.text, "the", "the next-letter odds claimed a d tap for e")
        type(" w")
        let i = engine.layout.key(.character("i"))!.frame
        tapAt(CGPoint(x: i.midX, y: engine.layout.touchAreaFrame.minY - 4))
        type("n it ")
        XCTAssertEqual(target.text, "the win it ")
        XCTAssertEqual(learned(touch).weak, 2 + 2, "neither the claimed e nor the i from the strip")
    }

    func testAdaptiveTouchNeverLearnsFromSwipesOrSensitiveFields() throws {
        func learnedTyping(_ configure: (TraitField) -> Void) -> Int {
            let field = TraitField()
            configure(field)
            let keys = FullKeyboardEngine(suggestionExecution: .immediate, target: field, autocorrect: AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults)))
            keys.width = 393
            keys.configureForField()
            let touch = adaptive(on: keys)
            for ch in "hello world again " {
                let key = keys.layout.key(ch == " " ? .space : .character(String(ch)))!
                keys.touchBegan(id: 1, at: CGPoint(x: key.frame.midX, y: key.frame.midY))
                keys.touchEnded(id: 1, at: CGPoint(x: key.frame.midX, y: key.frame.midY))
            }
            return learned(touch).weak
        }
        XCTAssertEqual(learnedTyping { _ in }, 10, "a plain field")
        XCTAssertEqual(learnedTyping { $0.textContentType = .password }, 0)
        XCTAssertEqual(learnedTyping { $0.textContentType = .oneTimeCode }, 0)
        XCTAssertEqual(learnedTyping { $0.textContentType = .emailAddress }, 0)
        XCTAssertEqual(learnedTyping { $0.isSecureTextEntry = true }, 0)
        XCTAssertEqual(learnedTyping { $0.keyboardType = .URL }, 0)
        XCTAssertEqual(learnedTyping { $0.keyboardType = .emailAddress }, 0)
        XCTAssertEqual(learnedTyping { $0.keyboardType = .webSearch }, 10, "web search learns as a plain field")
        XCTAssertEqual(learnedTyping { $0.autocorrectionType = .no }, 0)

        let (field, plane) = try swipeKeyboard()
        let touch = adaptive(on: plane.engine)
        for word in ["hello", "world", "again"] {
            swipe(word, on: plane)
        }
        tap(.character("s"), on: plane)
        tap(.space, on: plane)
        swipe("it", on: plane)
        XCTAssertEqual(field.text, "hello world again s it")
        XCTAssertEqual(learned(touch).weak, 0, "never from a swipe")
    }

    func testAdaptiveTouchMovesTheDecodersCentresNeverTheKeys() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        engine.letterOdds = model
        engine.autocorrect.decoder = TypingDecoder(model: model)
        let keys = engine.layout.keys
        let area = engine.layout.touchAreaFrame
        let points = stride(from: area.minX + 1, to: area.maxX, by: 7).flatMap { x in
            stride(from: area.minY + 1, to: area.maxY, by: 5).map { CGPoint(x: x, y: $0) }
        }
        let pressed = points.map { engine.key(at: $0)?.kind }
        let stockCentres = try XCTUnwrap(engine.autocorrect.decoderKeys)

        let touch = adaptive()
        let pitch = try XCTUnwrap(touch.geometry?.pitch)
        XCTAssertEqual(engine.autocorrect.decoderKeys, stockCentres, "nothing learned yet: the stock centres")
        XCTAssertNil(engine.autocorrect.decoderBaselineKeys)
        try teach(touch, dx: 0.2)
        XCTAssertTrue(touch.isActive)
        XCTAssertEqual(engine.layout.keys, keys, "keycaps and hit rectangles stay where they are")
        XCTAssertEqual(points.map { engine.key(at: $0)?.kind }, pressed)
        let e = engine.layout.key(.character("e"))!.frame
        let personal = try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"])
        XCTAssertEqual(personal.y, e.midY, accuracy: 0.01)
        XCTAssertGreaterThan(personal.x - e.midX, 0.14 * pitch.width)
        XCTAssertLessThanOrEqual(personal.x - e.midX, CGFloat(AdaptiveTouchModel.boundX) * pitch.width + 0.01)
        XCTAssertEqual(engine.autocorrect.decoderBaselineKeys, stockCentres, "beside them, the stock centres")
        XCTAssertEqual(engine.swipeKeys.centres["e"]?.x, e.midX, "Swipe typing reads the drawn keys")
    }

    func testAdaptiveTouchSeparatesLeftAndRightThumbZonesAndGuardsSeamCompression() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        engine.autocorrect.decoder = TypingDecoder(model: model)
        let touch = adaptive()
        let geometry = try XCTUnwrap(touch.geometry)
        // Opposing inward pinch: left thumb +0.22 pitch right, right thumb -0.22 pitch left.
        for n in 0..<300 {
            if n % 100 == 0 { touch.beginSession() }
            let s = n % geometry.letters.count
            let f = geometry.frames[s]
            let dx: CGFloat = geometry.isRightZone[s] ? -0.22 : 0.22
            touch.admit(
                slot: s,
                point: CGPoint(x: f.midX + dx * geometry.pitch.width, y: f.midY),
                quality: AdaptiveTouch.weakQuality
            )
        }
        XCTAssertTrue(touch.isActive)
        let eFrame = engine.layout.key(.character("e"))!.frame
        let iFrame = engine.layout.key(.character("i"))!.frame
        let personal = try XCTUnwrap(engine.autocorrect.decoderKeys)
        XCTAssertGreaterThan(personal.centres["e"]!.x - eFrame.midX, 0.12 * geometry.pitch.width)
        XCTAssertLessThan(personal.centres["i"]!.x - iFrame.midX, -0.12 * geometry.pitch.width)

        // Neighbor anti-compression across T/Y, G/H, V/B seams: o_right - o_left >= -0.25 pitch.
        for (leftCh, rightCh) in [("t", "y"), ("g", "h"), ("v", "b")] as [(Character, Character)] {
            let lf = engine.layout.key(.character(String(leftCh)))!.frame
            let rf = engine.layout.key(.character(String(rightCh)))!.frame
            let oxL = (personal.centres[leftCh]!.x - lf.midX) / geometry.pitch.width
            let oxR = (personal.centres[rightCh]!.x - rf.midX) / geometry.pitch.width
            XCTAssertGreaterThanOrEqual(oxR - oxL, -0.2501, "\(leftCh)/\(rightCh) seam anti-compression")
        }
    }

    func testAdaptiveTouchUnifiesElevenColumnPitchWithTypingDecoder() throws {
        engine.width = 402
        engine.language = .german
        engine.configureForField()
        let geo = try XCTUnwrap(AdaptiveTouchGeometry(layout: engine.layout))
        let keys = try XCTUnwrap(TypingDecoder.Keys(layout: engine.layout))
        XCTAssertEqual(geo.pitch.width, keys.pitch.width, accuracy: 0.0001)
        XCTAssertEqual(geo.pitch.height, keys.pitch.height, accuracy: 0.0001)
    }

    func testAdaptiveTouchReplacesLearnHowITypesOffsetsButKeepsThemAsTheBaseline() throws {
        let e = engine.layout.key(.character("e"))!.frame
        engine.tapOffsets = ["e": CGVector(dx: -4, dy: 2)]
        let journal = try XCTUnwrap(TypingDecoder.Keys(layout: engine.layout, offsets: engine.tapOffsets))
        let touch = adaptive()
        XCTAssertEqual(engine.autocorrect.decoderKeys, journal, "too little evidence: Learn how I type's offsets, as with it off")
        XCTAssertNil(engine.autocorrect.decoderBaselineKeys)
        try teach(touch, dx: 0.2)
        XCTAssertGreaterThan(try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"]).x, e.midX)
        XCTAssertEqual(engine.autocorrect.decoderBaselineKeys, journal)
        engine.adaptiveTouch = nil
        XCTAssertEqual(engine.autocorrect.decoderKeys, journal, "off: Learn how I type's offsets, as before")
        XCTAssertNil(engine.autocorrect.decoderBaselineKeys)
    }

    func testAdaptiveTouchKeepsEachKeyboardSizeOrientationInsetAndHexKeySideApart() throws {
        let touch = adaptive()
        let initialPitch = try XCTUnwrap(touch.geometry?.pitch)
        try teach(touch, dx: 0.2)
        let e = engine.layout.key(.character("e"))!.frame
        let shift = try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"]).x - e.midX
        engine.orientation = .landscape
        XCTAssertFalse(touch.isActive, "landscape starts from the stock centres")
        XCTAssertEqual(engine.autocorrect.decoderKeys, TypingDecoder.Keys(layout: engine.layout))
        engine.orientation = .portrait
        XCTAssertTrue(touch.isActive)
        engine.horizontalInset = 32
        XCTAssertFalse(touch.isActive, "one-handed / inset plane keeps its own bucket")
        engine.horizontalInset = 0
        XCTAssertTrue(touch.isActive)
        engine.hexPlacement = .stripLeading
        XCTAssertFalse(touch.isActive, "the Hex key on the other side is another grip")
        engine.hexPlacement = .stripTrailing
        engine.width = 440
        XCTAssertFalse(touch.isActive, "another iPhone's width")
        engine.width = 390
        XCTAssertTrue(touch.isActive, "the same size bucket, scaled by pitch")
        let narrower = engine.layout.key(.character("e"))!.frame
        let narrowerPitch = try XCTUnwrap(touch.geometry?.pitch)
        let moved = try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"]).x - narrower.midX
        XCTAssertEqual(moved / narrowerPitch.width, shift / initialPitch.width, accuracy: 0.001, "offsets scale in key pitches")
    }

    func testAdaptiveTouchKeepsEachLetterLayoutApart() throws {
        let touch = adaptive()
        try teach(touch, dx: 0.2)
        XCTAssertTrue(touch.isActive)
        let qwerty = try XCTUnwrap(AdaptiveTouchGeometry(layout: engine.layout)).key
        engine.letterLayout = .qwertz
        XCTAssertNotEqual(try XCTUnwrap(AdaptiveTouchGeometry(layout: engine.layout)).key, qwerty)
        XCTAssertFalse(touch.isActive, "QWERTZ starts from the stock centres")
        XCTAssertEqual(engine.autocorrect.decoderKeys, TypingDecoder.Keys(layout: engine.layout))
        engine.letterLayout = .azerty
        XCTAssertFalse(touch.isActive)
        engine.letterLayout = .qwerty
        XCTAssertTrue(touch.isActive, "QWERTY's profile is still there")
    }

    func testAdaptiveTouchFallsBackToStockWhenTheGripChangesAndKeepsBothGrips() throws {
        let touch = adaptive()
        try teach(touch, dx: 0.2)
        XCTAssertTrue(touch.isActive)
        let e = engine.layout.key(.character("e"))!.frame
        try teach(touch, dx: -0.2, taps: 24, sessions: 1)
        XCTAssertFalse(touch.isActive, "the profile fits worse than the stock centres: stock at once")
        XCTAssertEqual(engine.autocorrect.decoderKeys, TypingDecoder.Keys(layout: engine.layout))
        XCTAssertNil(engine.autocorrect.decoderBaselineKeys)
        try teach(touch, dx: -0.2, taps: 240, sessions: 3)
        XCTAssertTrue(touch.isActive, "the new grip learned its own profile")
        XCTAssertLessThan(try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"]).x, e.midX)
        try teach(touch, dx: 0.2, taps: 40, sessions: 1)
        XCTAssertTrue(touch.isActive, "back to the first grip, whose profile was kept")
        XCTAssertGreaterThan(try XCTUnwrap(engine.autocorrect.decoderKeys?.centres["e"]).x, e.midX)
        XCTAssertEqual(touch.model.contexts.filter { $0.geometry != 0 }.count, 2)
    }

    func testAdaptiveTouchNeedsEvidenceFromSeveralSessionsBeforeTheDecoderUsesIt() throws {
        let touch = adaptive()
        try teach(touch, dx: 0.2, taps: AdaptiveTouchModel.activeTaps - 1, sessions: 3)
        XCTAssertFalse(touch.isActive, "below activeTaps")
        let other = adaptive()
        try teach(other, dx: 0.2, taps: 400, sessions: 1)
        XCTAssertFalse(other.isActive, "one session")
        let accurate = adaptive()
        try teach(accurate, dx: 0, taps: 400, sessions: 3)
        XCTAssertFalse(accurate.isActive, "taps on the centres: the stock centres already fit")
    }

    func testAdaptiveTouchUntrainedTypesExactlyAsWithItOff() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        func typing(adaptive: Bool) -> [String] {
            let field = FixtureTextTarget()
            field.autocapitalizationType = UITextAutocapitalizationType.none
            let keys = FullKeyboardEngine(suggestionExecution: .immediate, target: field, autocorrect: AutocorrectEngine(learnedWords: LearnedWordsStore(defaults: defaults)))
            keys.width = 402
            keys.letterOdds = model
            keys.autocorrect.decoder = TypingDecoder(model: model)
            keys.configureForField()
            if adaptive { keys.adaptiveTouch = AdaptiveTouch(storage: .memory, settings: AdaptiveTouchSettings(defaults: defaults)) }
            var seed: UInt64 = 7
            func jitter() -> CGFloat {
                seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
                return CGFloat(Int(seed >> 33) % 1000) / 1000 - 0.5
            }
            var out: [String] = []
            for ch in "teh quick bronw fox jumsp ovr the lazt dog and keeos running " {
                let key = keys.layout.key(ch == " " ? .space : .character(String(ch)))!
                let p = CGPoint(x: key.frame.midX + jitter() * key.frame.width * 0.7, y: key.frame.midY + jitter() * key.frame.height * 0.6)
                keys.touchBegan(id: 1, at: p)
                keys.touchEnded(id: 1, at: p)
                if ch == "x" { keys.deleteBackward() }
                XCTAssertEqual(keys.autocorrect.decoderKeys, TypingDecoder.Keys(layout: keys.layout))
                XCTAssertNil(keys.autocorrect.decoderBaselineKeys)
                out.append(field.text)
            }
            return out
        }
        XCTAssertEqual(typing(adaptive: true), typing(adaptive: false))
    }

    func testAdaptiveTouchFileIsFixed1728BytesProtectedFromBackupAndReset() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("AdaptiveTouchTests-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: dir) }
        let url = dir.appendingPathComponent(AdaptiveTouch.fileName)
        let settings = AdaptiveTouchSettings(defaults: defaults)
        let touch = AdaptiveTouch(storage: .file(url), settings: settings)
        engine.adaptiveTouch = touch
        try teach(touch, dx: 0.2)
        touch.save()
        AdaptiveTouch.waitForWrites()
        let data = try Data(contentsOf: url)
        XCTAssertEqual(AdaptiveTouchModel.byteCount, 1_728)
        XCTAssertEqual(data.count, 1_728)
        XCTAssertLessThanOrEqual(data.count, 2_048, "strict <= 2 KB Jetsam/disk budget")
        XCTAssertEqual(try url.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
        XCTAssertEqual(settings.summary?.active, true)
        XCTAssertEqual(AdaptiveTouchStatus.current(settings: settings, fullAccessConfirmed: true), .active)
        XCTAssertEqual(AdaptiveTouchStatus.current(settings: settings, fullAccessConfirmed: false), .sessionOnly)

        let reloaded = AdaptiveTouch(storage: .file(url), settings: settings)
        XCTAssertEqual(reloaded.model.serialized(), data, "idempotent fixed-point round-trip")
        let liveOffsets = touch.offsets(for: engine.layout)
        let diskOffsets = reloaded.offsets(for: engine.layout)
        XCTAssertEqual(diskOffsets.keys.sorted(), liveOffsets.keys.sorted())
        for (ch, vec) in liveOffsets {
            XCTAssertEqual(diskOffsets[ch]?.dx ?? 0, vec.dx, accuracy: 0.15)
            XCTAssertEqual(diskOffsets[ch]?.dy ?? 0, vec.dy, accuracy: 0.15)
        }

        var damaged = data
        damaged[200] ^= 0xFF
        try damaged.write(to: url)
        XCTAssertTrue(AdaptiveTouch(storage: .file(url), settings: settings).model.contexts.allSatisfy { $0.geometry == 0 })
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path), "a damaged file is dropped")

        try data.write(to: url)
        settings.requestReset()
        XCTAssertNil(settings.summary)
        XCTAssertEqual(AdaptiveTouchStatus.current(settings: settings, fullAccessConfirmed: true), .learning(taps: 0))
        touch.applyResetIfNeeded()
        XCTAssertFalse(touch.isActive)
        XCTAssertEqual(engine.autocorrect.decoderKeys, TypingDecoder.Keys(layout: engine.layout))
        XCTAssertTrue(touch.model.contexts.allSatisfy { $0.geometry == 0 })
        XCTAssertFalse(FileManager.default.fileExists(atPath: url.path))
        try data.write(to: url)
        XCTAssertTrue(AdaptiveTouch(storage: .file(url), settings: settings).model.contexts.allSatisfy { $0.geometry == 0 })
    }

    /// Every geometry's pairs rise by one in `columns` (side by side) and `rows` (stacked), which
    /// `AdaptiveTouchModel.separate` relies on; and whatever offsets it is handed inside the
    /// bounds, what comes back is inside them and keeps every neighbour apart.
    func testAdaptiveTouchKeepsEveryNeighbourApartWhateverItLearned() throws {
        var seed: UInt64 = 0x5EED_CAFE
        func next(_ bound: Int) -> Int {
            seed = seed &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int(seed >> 33) % (2 * bound + 1) - bound
        }
        let slackX = 64, slackY = 76
        XCTAssertEqual(Int((-AdaptiveTouchModel.minNeighborDeltaX * AdaptiveTouchModel.snapScale).rounded(.down)), slackX)
        XCTAssertEqual(Int((-AdaptiveTouchModel.minStackedDeltaY * AdaptiveTouchModel.snapScale).rounded(.down)), slackY)
        XCTAssertLessThan(AdaptiveTouchModel.boundX, 0.5, "a centre stays inside its own key's cell")
        XCTAssertLessThan(AdaptiveTouchModel.boundY, 0.5)
        let (maxX, maxY) = (AdaptiveTouchModel.snapMaxX, AdaptiveTouchModel.snapMaxY)
        var planes = 0
        for language in KeyboardLanguage.allCases {
            for (width, orientation) in [(320, KeyboardOrientation.portrait), (402, .portrait), (440, .portrait), (874, .landscape)] {
                let layout = KeyboardLayout(width: CGFloat(width), orientation: orientation, language: language)
                guard let geometry = AdaptiveTouchGeometry(layout: layout) else { continue }
                planes += 1
                let n = geometry.letters.count
                XCTAssertFalse(geometry.adjacentPairs.isEmpty)
                XCTAssertFalse(geometry.stackedPairs.isEmpty, "\(language) \(width)")
                for pair in geometry.adjacentPairs {
                    XCTAssertEqual(geometry.columns[pair.right], geometry.columns[pair.left] + 1)
                    XCTAssertEqual(geometry.rows[pair.right], geometry.rows[pair.left])
                }
                for pair in geometry.stackedPairs {
                    XCTAssertEqual(geometry.rows[pair.lower], geometry.rows[pair.upper] + 1)
                    XCTAssertGreaterThan(geometry.frames[pair.lower].midY, geometry.frames[pair.upper].midY)
                }
                if language == .english {
                    // QWERTY: a to l each sit under two keys, z to m each under one.
                    XCTAssertEqual(geometry.stackedPairs.count, 9 * 2 + 7, "\(width)")
                }
                func check(_ x: [Int], _ y: [Int], _ note: String) {
                    for s in 0..<n {
                        XCTAssertLessThanOrEqual(abs(x[s]), maxX, note)
                        XCTAssertLessThanOrEqual(abs(y[s]), maxY, note)
                    }
                    for pair in geometry.adjacentPairs {
                        XCTAssertGreaterThanOrEqual(x[pair.right] - x[pair.left], -slackX, note)
                    }
                    for pair in geometry.stackedPairs {
                        XCTAssertGreaterThanOrEqual(y[pair.lower] - y[pair.upper], -slackY, note)
                    }
                }
                for round in 0..<40 {
                    var x = (0..<n).map { _ in next(maxX) }
                    var y = (0..<n).map { _ in next(maxY) }
                    if round == 0 {
                        // The worst there is: every key hard against the next, every row against the next.
                        x = (0..<n).map { geometry.columns[$0] % 2 == 0 ? maxX : -maxX }
                        y = (0..<n).map { geometry.rows[$0] % 2 == 0 ? maxY : -maxY }
                    }
                    AdaptiveTouchModel.separate(x: &x, y: &y, geometry: geometry)
                    check(x, y, "\(language) \(width) round \(round)")
                    var (againX, againY) = (x, y)
                    AdaptiveTouchModel.separate(x: &againX, y: &againY, geometry: geometry)
                    XCTAssertEqual(againX, x, "offsets that keep apart come back as they are")
                    XCTAssertEqual(againY, y)
                }
                // One shift for the whole plane, as far as the bounds go, squeezes nothing: untouched.
                var x = [Int](repeating: maxX, count: n), y = [Int](repeating: -maxY, count: n)
                AdaptiveTouchModel.separate(x: &x, y: &y, geometry: geometry)
                XCTAssertEqual(x, [Int](repeating: maxX, count: n))
                XCTAssertEqual(y, [Int](repeating: -maxY, count: n))
            }
        }
        XCTAssertGreaterThan(planes, 40)
    }

    /// A thumb that lands low on its top row and high on its bottom row averages out over its
    /// zone, yet the keys' own offsets are real: the profile forms, fits, and is used, and a
    /// pull that would close a row gap past 0.30 pitch stops there.
    func testAdaptiveTouchLearnsAThumbsTiltAndKeepsTheRowsApart() throws {
        let touch = adaptive()
        let geometry = try XCTUnwrap(touch.geometry)
        for n in 0..<5_200 {
            if n % 1_300 == 0 { touch.beginSession() }
            let s = n % geometry.letters.count
            let f = geometry.frames[s]
            // Top row 0.45 pitch low, bottom row 0.45 high, the middle row on its centres.
            let dy = CGFloat(1 - geometry.rows[s]) * 0.45
            touch.admit(slot: s, point: CGPoint(x: f.midX, y: f.midY + dy * geometry.pitch.height), quality: AdaptiveTouch.weakQuality)
        }
        XCTAssertTrue(touch.isActive)
        let personal = try XCTUnwrap(engine.autocorrect.decoderKeys)
        func offset(_ letter: Character) -> CGFloat {
            (personal.centres[letter]!.y - engine.layout.key(.character(String(letter)))!.frame.midY) / geometry.pitch.height
        }
        XCTAssertGreaterThan(offset("e"), 0.15)
        XCTAssertLessThan(offset("c"), -0.15)
        XCTAssertEqual(offset("d"), 0, accuracy: 0.05)
        let c = try XCTUnwrap(touch.model.contexts.firstIndex(where: \.inUse))
        for pair in geometry.stackedPairs {
            let upper = touch.model.offset(context: c, slot: pair.upper).y
            let lower = touch.model.offset(context: c, slot: pair.lower).y
            XCTAssertGreaterThanOrEqual(lower - upper, AdaptiveTouchModel.minStackedDeltaY - 1e-5)
            XCTAssertLessThanOrEqual(abs(upper), AdaptiveTouchModel.boundY)
        }
    }

    /// A file an earlier build wrote (version 2: snapshots in 1/512ths, inside 0.22 and 0.24)
    /// still loads, at half scale; one whose snapshot is outside its own version's bounds doesn't.
    func testAdaptiveTouchReadsAVersion2FileAtHalfScale() throws {
        let touch = adaptive()
        try teach(touch, dx: 0.2, dy: -0.1)
        var bytes = [UInt8](touch.model.serialized())
        func checksum(_ bytes: [UInt8]) -> UInt32 {
            var h: UInt32 = 0x811C_9DC5
            for i in Array(0..<24) + Array(32..<bytes.count) { h = (h ^ UInt32(bytes[i])) &* 0x0100_0193 }
            return h
        }
        func sealed(_ bytes: [UInt8]) -> Data {
            var out = bytes
            let sum = checksum(out)
            for k in 0..<4 { out[24 + k] = UInt8(truncatingIfNeeded: sum >> (8 * k)) }
            return Data(out)
        }
        XCTAssertEqual(bytes[4], 3, "this build writes version 3")
        XCTAssertNotNil(AdaptiveTouchModel(data: sealed(bytes)))
        let slotsAt = AdaptiveTouchModel.headerBytes + AdaptiveTouchModel.contextLimit * AdaptiveTouchModel.contextBytes
        let slot = slotsAt + 2 * AdaptiveTouchModel.slotBytes
        let current = try XCTUnwrap(AdaptiveTouchModel(data: sealed(bytes)))
        XCTAssertGreaterThan(current.offset(context: 0, slot: 2).x, 0.1)

        // The same record as version 2 wrote it: twice the numbers, half the unit.
        bytes[4] = 2
        bytes[slot + 6] = UInt8(bitPattern: 101)
        bytes[slot + 7] = UInt8(bitPattern: -51)
        let legacy = try XCTUnwrap(AdaptiveTouchModel(data: sealed(bytes)))
        XCTAssertEqual(legacy.offset(context: 0, slot: 2).x, 50.0 / 256, accuracy: 1e-6)
        XCTAssertEqual(legacy.offset(context: 0, slot: 2).y, -25.0 / 256, accuracy: 1e-6)
        XCTAssertEqual([UInt8](legacy.serialized())[4], 3, "and is saved as version 3 from then on")

        bytes[slot + 6] = UInt8(bitPattern: 113)
        XCTAssertNil(AdaptiveTouchModel(data: sealed(bytes)), "past version 2's own bound")
        bytes[4] = 3
        bytes[slot + 6] = UInt8(bitPattern: Int8(AdaptiveTouchModel.snapMaxX + 1))
        XCTAssertNil(AdaptiveTouchModel(data: sealed(bytes)), "past this version's bound")
        bytes[4] = 4
        bytes[slot + 6] = 0
        XCTAssertNil(AdaptiveTouchModel(data: sealed(bytes)), "a version this build doesn't know")
    }

    func testAdaptiveTouchIsOnUntilTurnedOffAndOnlyInMemoryWithoutFullAccess() {
        let settings = AdaptiveTouchSettings(defaults: defaults)
        XCTAssertNil(defaults.object(forKey: "experiments.adaptiveTouch"))
        XCTAssertTrue(settings.isEnabled, "never touched: on")
        XCTAssertTrue(settings.isEnabled(fullAccess: true))
        XCTAssertFalse(settings.isEnabled(fullAccess: false), "without Full Access only a switch turned on by hand")
        XCTAssertNil(AdaptiveTouch.sharedIfEnabled(settings: settings, persistent: false))
        XCTAssertNil(defaults.object(forKey: "experiments.adaptiveTouch"), "reading the default saves nothing")

        // Never touched, it follows Learn how I type, Privacy's switch for learning from taps.
        TypingJournalSettings(defaults: defaults).isEnabled = false
        XCTAssertFalse(settings.isEnabled)
        XCTAssertFalse(settings.isEnabled(fullAccess: true))
        TypingJournalSettings(defaults: defaults).isEnabled = true
        XCTAssertTrue(settings.isEnabled)

        // A switch someone set stays as they set it, whatever the default or Learn how I type say.
        defaults.set(false, forKey: "experiments.adaptiveTouch")
        XCTAssertFalse(settings.isEnabled, "turned off before the default changed: still off")
        XCTAssertFalse(settings.isEnabled(fullAccess: true))
        XCTAssertNil(AdaptiveTouch.sharedIfEnabled(settings: settings, persistent: true))
        XCTAssertNil(AdaptiveTouch.sharedIfEnabled(settings: settings, persistent: false))
        settings.isEnabled = true
        TypingJournalSettings(defaults: defaults).isEnabled = false
        XCTAssertTrue(settings.isEnabled, "turned on by hand: on, with Learn how I type off too")
        XCTAssertEqual(AdaptiveTouch.sharedIfEnabled(settings: settings, persistent: false)?.storage, .memory)
        settings.isEnabled = false
        XCTAssertNil(AdaptiveTouch.sharedIfEnabled(settings: settings, persistent: false))
        settings.summary = (90, false)
        XCTAssertEqual(AdaptiveTouchStatus.current(settings: settings, fullAccessConfirmed: true), .learning(taps: 90))
        settings.summary = (900, false)
        XCTAssertEqual(AdaptiveTouchStatus.current(settings: settings, fullAccessConfirmed: true), .learning(taps: AdaptiveTouchModel.activeTaps))
    }

    /// Labs › Shift key targets: with it on, a touch in the band along a border is read with
    /// your own centres. The middle of a key, a keyboard with no profile in use and the
    /// switch off all read as the keys are drawn.
    func testShiftKeyTargetsMovesOnlyTouchesNearABorderOnceAProfileIsInUse() throws {
        let touch = adaptive()
        let geometry = try XCTUnwrap(touch.geometry)
        let f = try XCTUnwrap(engine.layout.key(.character("f")))
        // Just inside f at the d border: where a thumb that lands a quarter key right puts d.
        let nearBorder = CGPoint(x: f.hitFrame.minX + 1, y: f.frame.midY)
        let middle = CGPoint(x: f.frame.midX, y: f.frame.midY)
        engine.adaptiveHitTest = true
        XCTAssertEqual(engine.key(at: nearBorder)?.character, "f", "no profile in use: as drawn")
        try teach(touch, dx: 0.25)
        XCTAssertGreaterThan(try XCTUnwrap(engine.hitOffsets["d"]).dx, 0.12 * geometry.pitch.width)
        XCTAssertEqual(engine.key(at: nearBorder)?.character, "d", "your d lands there")
        XCTAssertEqual(engine.key(at: middle)?.character, "f", "the middle of a key is always that key")
        for key in engine.layout.keys where key.character?.first?.isLetter == true {
            XCTAssertEqual(engine.key(at: CGPoint(x: key.frame.midX, y: key.frame.midY))?.kind, key.kind)
        }
        // Typed through the keys it is a claimed touch: it types d and teaches nothing.
        let before = learned(touch).weak
        tapAt(nearBorder)
        XCTAssertEqual(target.text, "d")
        type("o is it ok ")
        XCTAssertEqual(target.text, "do is it ok ")
        XCTAssertEqual(learned(touch).weak - before, 1 + 2 + 2, "the o of \"do\", \"is\" and \"it\"; never the claimed d")
        engine.adaptiveHitTest = false
        XCTAssertTrue(engine.hitOffsets.isEmpty)
        XCTAssertEqual(engine.key(at: nearBorder)?.character, "f", "off: as drawn")
        // Adaptive touch itself turned off: nothing to read with, whatever the switch says.
        engine.adaptiveHitTest = true
        XCTAssertEqual(engine.key(at: nearBorder)?.character, "d")
        engine.adaptiveTouch = nil
        XCTAssertTrue(engine.hitOffsets.isEmpty)
        XCTAssertEqual(engine.key(at: nearBorder)?.character, "f", "Adaptive touch off: as drawn")
    }

    func testShiftKeyTargetsIsOnUntilTurnedOff() {
        let settings = FullKeyboardSettings(defaults: defaults)
        XCTAssertTrue(settings.adaptiveTouchHitTest, "on by default for new/unset users")
        XCTAssertTrue(FullKeyboardSettings(defaults: nil).adaptiveTouchHitTest, "unset without the App Group")
        XCTAssertFalse(engine.adaptiveHitTest, "the keys read touches as drawn until synced")
        settings.adaptiveTouchHitTest = false
        XCTAssertFalse(FullKeyboardSettings(defaults: defaults).adaptiveTouchHitTest, "explicit false preserved")
        XCTAssertEqual(defaults.object(forKey: "experiments.adaptiveTouchHitTest") as? Bool, false)
        settings.adaptiveTouchHitTest = true
        XCTAssertTrue(FullKeyboardSettings(defaults: defaults).adaptiveTouchHitTest)
        XCTAssertEqual(defaults.object(forKey: "experiments.adaptiveTouchHitTest") as? Bool, true)
    }

    func testPersonalKeyDoesNotStealStaggeredCornersWithoutRelevantOffsets() throws {
        engine.width = 402
        engine.configureForField()
        engine.adaptiveHitTest = true
        let iKey = try XCTUnwrap(engine.layout.key(.character("i")))
        let jKey = try XCTUnwrap(engine.layout.key(.character("j")))
        // Active profile with an unrelated offset on 'e', zero on both 'i' and 'j'.
        engine.hitOffsets = ["e": CGVector(dx: 8, dy: 0)]
        // Sweep i's lower-left corner where unshifted distance to j is ~1.27 nats smaller than to i.
        for dx in stride(from: CGFloat(0.25), through: 6.0, by: 0.75) {
            for dy in stride(from: CGFloat(0.25), through: 6.0, by: 0.75) {
                let pt = CGPoint(x: iKey.hitFrame.minX + dx, y: iKey.hitFrame.maxY - dy)
                XCTAssertNil(engine.personalKey(at: pt, stock: iKey), "zero offset on i/j must keep i at \(pt)")
            }
        }
        // With a real downward offset learned on i, a touch inside j's upper border below i moves to i.
        engine.hitOffsets = ["i": CGVector(dx: 0, dy: 14)]
        let topOfJ = CGPoint(x: jKey.hitFrame.maxX - 3, y: jKey.hitFrame.minY + 1.5)
        XCTAssertEqual(engine.personalKey(at: topOfJ, stock: jKey)?.character, "i")
    }

    func testAdaptiveTouchNeverAdmitsLoneOneLetterWords() {
        let touch = adaptive()
        touch.wordValidator = { _ in true }
        type("j ")
        type("a ")
        type("i ")
        type("is ")
        type("hello ")
        XCTAssertEqual(learned(touch).weak, 2, "only the two-letter word \"is\" is admitted; lone j/a/i teach nothing")
    }

    func testBaselineGateAllowsSingleNeighborSubstitutionClearedByPersonalCentres() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        engine.width = 402
        engine.configureForField()
        let ac = engine.autocorrect
        ac.contextModel = model
        ac.decoder = TypingDecoder(model: model)
        let stock = try XCTUnwrap(TypingDecoder.Keys(layout: engine.layout))
        var personal = stock
        // Right thumb lands 14 pt low on 'i'.
        let iStock = try XCTUnwrap(stock.centres["i"])
        personal.centres["i"] = CGPoint(x: iStock.x, y: iStock.y + 14)
        let jHit = try XCTUnwrap(engine.layout.key(.character("j"))).hitFrame
        let deepLowI = CGPoint(x: jHit.minX + 0.4 * jHit.width, y: jHit.minY + 24)
        let sCenter = try XCTUnwrap(stock.centres["s"])

        // Stock centres alone do not read this deep tap as "is" (i cost > 9.0 maxTapCost).
        ac.decoderKeys = stock
        ac.decoderBaselineKeys = nil
        ac.decoderTaps = [deepLowI, sCenter]
        XCTAssertNotEqual(ac.replacementOnSpace(beforeInput: "coffee js", field: .text, autocorrectionType: .default)?.replacement, "is")

        // Personal centres read it as "is" and pass the baseline gate as a single neighbour substitution.
        // Nudge by 0.01 pt so `decoderCache` (which keys on taps, not `decoderKeys`) recomputes.
        ac.decoderKeys = personal
        ac.decoderBaselineKeys = stock
        ac.decoderTaps = [CGPoint(x: deepLowI.x + 0.01, y: deepLowI.y), sCenter]
        XCTAssertEqual(ac.replacementOnSpace(beforeInput: "coffee js", field: .text, autocorrectionType: .default)?.replacement, "is")
    }
}

// MARK: - Adaptive touch (Settings › Labs)

/// A text field with the traits Adaptive touch must not learn in.
@MainActor
private final class TraitField: KeyboardTextTarget {
    private(set) var text = ""
    var autocapitalizationType: UITextAutocapitalizationType? = UITextAutocapitalizationType.none
    var autocorrectionType: UITextAutocorrectionType? = .default
    var keyboardType: UIKeyboardType? = .default
    var returnKeyType: UIReturnKeyType? = .default
    var keyboardAppearance: UIKeyboardAppearance? { nil }
    var textContentType: UITextContentType?
    var isSecureTextEntry: Bool?
    var documentContextBeforeInput: String? { text }
    var hasText: Bool { !text.isEmpty }
    func insertText(_ inserted: String) { text += inserted }
    func deleteBackward() { if !text.isEmpty { text.removeLast() } }
}
