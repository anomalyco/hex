import UIKit
import XCTest
@testable import HEX

extension FullKeyboardEngineTests {
    /// Hex's vocabulary list reaches Swipe typing: a word no dictionary or model has
    /// ("zephyrterm") is swiped once it's in the list.
    func testSwipeTypesYourVocabularyWords() throws {
        let (before, beforePlane) = try swipeKeyboard()
        swipe("zephyrterm", on: beforePlane)
        XCTAssertNotEqual(before.text, "zephyrterm", "not a word Swipe typing knows")
        let (field, plane) = try swipeKeyboard()
        plane.engine.autocorrect.setVocabulary(["zephyrterm"])
        swipe("zephyrterm", on: plane)
        XCTAssertEqual(field.text, "zephyrterm")
    }

    /// Record typing logs: a word of someone's own in capitals took a swiped word's place.
    /// "HELO" from Contacts outranks the model's "hello" (rarer in its books than your own words
    /// cost), and "THE" takes the place of "the"; the swipe types "hello" and "the", the strip
    /// offers "HELO", and caps lock still swipes it.
    func testASwipeTypesTheOrdinaryWordAndOffersYourWordInCapitals() throws {
        let (field, plane) = try swipeKeyboard()
        plane.engine.autocorrect.loadLexiconEntries([("HELO", "HELO"), ("THE", "THE")])
        swipe("hello", on: plane)
        XCTAssertEqual(field.text, "hello")
        XCTAssertTrue(plane.engine.suggestions.contains { $0.replacement == "HELO" }, "offered in the strip")
        swipe("the", on: plane)
        XCTAssertEqual(field.text, "hello the")
        let (locked, capsKeys) = try swipeKeyboard()
        capsKeys.engine.autocorrect.loadLexiconEntries([("HELO", "HELO")])
        tap(.shift, on: capsKeys)
        tap(.shift, on: capsKeys)
        swipe("hello", on: capsKeys)
        XCTAssertEqual(locked.text, "HELO", "caps lock")
    }

    func testKeyFeedbackFiresOnceOnTouchDownBeforeTheKeyTypes() {
        engine.autocorrect.isEnabled = false
        let plane = KeyboardKeyPlaneView(engine: engine)
        var downs: [(kind: KeyKind, text: String)] = []
        plane.onKeyDown = { [unowned self] kind in downs.append((kind, self.target.text)) }

        // Rollover: the second letter ticks as it goes down, before either letter is typed.
        plane.began(id: 1, sample: sample(point(.character("t"))))
        plane.began(id: 2, sample: sample(point(.character("h"))))
        XCTAssertEqual(downs.map(\.kind), [.character("t"), .character("h")])
        XCTAssertEqual(downs.map(\.text), ["", ""], "the tick comes before the rollover types t")
        plane.ended(id: 1, sample: sample(point(.character("t"))))
        plane.ended(id: 2, sample: sample(point(.character("h"))))
        XCTAssertEqual(target.text, "th")
        XCTAssertEqual(downs.count, 2, "lifting a key never ticks")

        // Every other key ticks once on the way down, before it acts.
        downs.removeAll()
        let kinds: [KeyKind] = [.space, .delete, .shift, .returnKey, .layerSwitch(.numbers)]
        for kind in kinds { tap(kind, on: plane) }
        XCTAssertEqual(downs.map(\.kind), kinds)
        XCTAssertEqual(downs.map(\.text), ["th", "th ", "th", "th", "th\n"])
    }

    func testASwipeTypesItsWordAndTheNextOneASpaceLater() throws {
        let (field, plane) = try swipeKeyboard()
        swipe("hello", on: plane)
        XCTAssertEqual(field.text, "hello", "no space before the first word, none after it")
        XCTAssertFalse(plane.engine.isSwiping)
        swipe("world", on: plane)
        XCTAssertEqual(field.text, "hello world")
        tap(.space, on: plane)
        swipe("keyboard", on: plane)
        XCTAssertEqual(field.text, "hello world keyboard", "no second space after one typed")
    }

    // MARK: - Number row (Settings › Keyboard › Number row)

    /// With the number row on, digits type straight from the letters page beside letters, and
    /// nothing corrects a word holding them: "12b", "9pm," and "0199" stay as typed, with
    /// Spatial autocorrect reading the letters around them. On the 123 page the band types its
    /// symbols ("+1").
    func testNumberRowTypesDigitsBesideLettersAndNothingCorrectsThem() throws {
        engine.showsNumberRow = true
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        engine.letterOdds = model
        engine.autocorrect.decoder = TypingDecoder(model: model)
        XCTAssertTrue(engine.layout.hasNumberRow)
        XCTAssertEqual(engine.layout.layer, .letters)
        tap(.shift)
        type("flat 12b at 9pm")
        XCTAssertEqual(engine.layout.layer, .letters, "the digits never leave the letters page")
        tap(.layerSwitch(.numbers))
        XCTAssertEqual(engine.layout.keys.filter(\.isNumberRow).map(\.label), ["[", "]", "{", "}", "#", "%", "^", "*", "+", "="], "the 123 page's row 1 is the digits")
        tap(.character(","))
        type(" call ")
        tap(.layerSwitch(.numbers))
        tap(.character("+"))
        XCTAssertEqual(engine.layout.layer, .numbers, "a symbol from the band stays on the 123 page")
        type("1 555 0199")
        XCTAssertEqual(target.text, "Flat 12b at 9pm, call +1 555 0199")
        tap(.space)
        XCTAssertEqual(target.text, "Flat 12b at 9pm, call +1 555 0199 ")
        let keys = try XCTUnwrap(engine.autocorrect.decoderKeys)
        XCTAssertFalse(keys.centres.keys.contains { $0.isNumber }, "digits aren't in the decoder's letters")
    }

    /// Next-letter touch help never turns a digit into a letter or a letter into a digit: a tap
    /// on a digit's edge right by row 1 types the digit, and a tap on a row-1 letter's top edge
    /// right under the digits types a letter, however likely the letters around them are.
    func testNextLetterHelpLeavesTheNumberRowAlone() throws {
        engine.showsNumberRow = true
        engine.letterOdds = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        type("th")
        let layout = engine.layout
        for digit in layout.keys where digit.isNumberRow {
            let edge = CGPoint(x: digit.frame.midX, y: digit.hitFrame.maxY - 0.5)
            XCTAssertEqual(engine.key(at: edge)?.kind, digit.kind)
        }
        for letter in layout.keys where letter.row == 0 {
            let edge = CGPoint(x: letter.frame.midX, y: letter.hitFrame.minY + 0.5)
            XCTAssertEqual(engine.key(at: edge)?.character?.first?.isLetter, true, letter.label)
        }
    }

    /// A drag from a digit never becomes a swipe, and a swipe across row 1 under the digits
    /// still types its word.
    func testSwipesNeverStartOnTheNumberRowAndStillWorkUnderIt() throws {
        let (field, plane) = try swipeKeyboard()
        plane.engine.showsNumberRow = true
        let one = try XCTUnwrap(plane.engine.layout.key(.character("1")))
        let zero = try XCTUnwrap(plane.engine.layout.key(.character("0")))
        let points = (0...10).map { i in
            CGPoint(x: one.frame.midX + (zero.frame.midX - one.frame.midX) * CGFloat(i) / 10, y: one.frame.midY)
        }
        swipe(points: points, on: plane, lift: false)
        XCTAssertFalse(plane.engine.isSwiping)
        plane.ended(id: 50, sample: sample(points[points.count - 1]))
        XCTAssertFalse(field.text.contains { $0.isLetter }, field.text)

        let (rowOne, rowOnePlane) = try swipeKeyboard()
        rowOnePlane.engine.showsNumberRow = true
        swipe("power", on: rowOnePlane)
        XCTAssertEqual(rowOne.text, "power")
    }

    /// TestFlight build 147 (iPad): "flick for symbol is not working". On a docked iPad, pulling
    /// a key down past half its travel types the character over its letter, as Apple's key
    /// flicks do; a short pull, a pull taken back, or the switch off types the letter. The pull
    /// keeps its key (no slide onto the row below), a rollover types the flicked character, and
    /// a digit goes in as typed, with nothing corrected.
    func testDockedIPadKeyFlicks() throws {
        engine.pad = .docked(.mini)
        defer { KeyboardFlicks.isEnabled = true }
        let e = try XCTUnwrap(engine.layout.key(.character("e")))
        XCTAssertEqual(e.flick, "3")
        let start = CGPoint(x: e.frame.midX, y: e.frame.midY)
        func pull(_ dy: CGFloat, back: Bool = false, id: Int = 1, lift: Bool = true) {
            engine.touchBegan(id: id, at: start)
            for step in stride(from: CGFloat(3), through: dy, by: 3) {
                engine.touchMoved(id: id, to: CGPoint(x: start.x, y: start.y + step))
            }
            if back { engine.touchMoved(id: id, to: start) }
            if lift { engine.touchEnded(id: id, at: CGPoint(x: start.x, y: start.y + (back ? 0 : dy))) }
        }
        pull(30)
        XCTAssertEqual(target.text, "3")
        pull(12)
        XCTAssertEqual(target.text, "3e", "a short pull types the letter")
        pull(30, back: true)
        XCTAssertEqual(target.text, "3ee", "taken back, the letter")
        pull(60)
        XCTAssertEqual(target.text, "3ee3", "past the row below, still the flick")
        pull(30, lift: false)
        XCTAssertEqual(engine.touches[1]?.key.kind, .character("e"))
        tap(.character("r"))
        engine.touchEnded(id: 1, at: CGPoint(x: start.x, y: start.y + 30))
        XCTAssertEqual(target.text, "3ee33r", "rollover types the flicked character")
        KeyboardFlicks.isEnabled = false
        pull(30)
        XCTAssertEqual(target.text, "3ee33re", "Settings › Keyboard › Key flicks off")
        engine.pad = nil
        XCTAssertNil(engine.layout.key(.character("e"))?.flick, "an iPhone has none")
    }

    /// Settings › Labs › Numbers on row 1: an iPhone's top-row letters flick 1 to 0, and pull
    /// down types them as a docked iPad's key flicks do. Rows 2 and 3 keep their letters, a short
    /// pull types the letter, a pull that follows a long-press accent menu closes it and types the
    /// digit, and with the switch off nothing flicks.
    func testPhoneRowOneNumbers() throws {
        defer {
            KeyboardFlicks.onPhone = false
            engine.rebuildLayout()
        }
        XCTAssertNil(engine.layout.key(.character("e"))?.flick, "off by default")
        KeyboardFlicks.onPhone = true
        engine.rebuildLayout()
        let e = try XCTUnwrap(engine.layout.key(.character("e")))
        XCTAssertEqual(engine.layout.key(.character("q"))?.flick, "1")
        XCTAssertEqual(e.flick, "3")
        XCTAssertEqual(engine.layout.key(.character("p"))?.flick, "0")
        XCTAssertNil(engine.layout.key(.character("d"))?.flick, "rows 2 and 3 keep their letters")
        XCTAssertNil(engine.layout.key(.character("n"))?.flick)
        XCTAssertNil(engine.layout.key(.space)?.flick)
        XCTAssertNil(engine.layout.key(.delete)?.flick)
        let start = CGPoint(x: e.frame.midX, y: e.frame.midY)
        func pull(_ dy: CGFloat, id: Int = 1) {
            engine.touchBegan(id: id, at: start)
            for step in stride(from: CGFloat(3), through: dy, by: 3) {
                engine.touchMoved(id: id, to: CGPoint(x: start.x, y: start.y + step))
            }
            engine.touchEnded(id: id, at: CGPoint(x: start.x, y: start.y + dy))
        }
        pull(30)
        XCTAssertEqual(target.text, "3")
        pull(10)
        XCTAssertEqual(target.text, "3e", "a short pull types the letter")
        // A hold that opened the accents, then a pull straight down: the number, and the menu closes.
        engine.touchBegan(id: 2, at: start)
        XCTAssertTrue(engine.openAccentMenuIfEligible(forTouch: 2))
        XCTAssertNotNil(engine.activeAccentMenu)
        for step in stride(from: CGFloat(6), through: 30, by: 6) {
            engine.touchMoved(id: 2, to: CGPoint(x: start.x, y: start.y + step))
        }
        XCTAssertNil(engine.activeAccentMenu, "the pull closes the accents")
        engine.touchEnded(id: 2, at: CGPoint(x: start.x, y: start.y + 30))
        XCTAssertEqual(target.text, "3e3")
        KeyboardFlicks.onPhone = false
        engine.rebuildLayout()
        pull(30)
        XCTAssertEqual(target.text, "3e3e", "off, the letter")
    }

    /// Without the switch, or on an iPad, the keys have no number row.
    func testNumberRowNeedsItsSwitchAndAnIPhone() {
        XCTAssertFalse(engine.layout.hasNumberRow, "off by default")
        engine.showsNumberRow = true
        XCTAssertTrue(engine.layout.hasNumberRow)
        engine.pad = .docked(.mini)
        XCTAssertFalse(engine.hasNumberRow)
        XCTAssertFalse(engine.layout.hasNumberRow)
    }

    /// TestFlight (build 56): "Swipe keyboard doesn't handle next word capitalization
    /// correctly. Also forgets to add a space sometimes. For example try swiping 'this is a
    /// test'. Example: This Isa test." In a field that capitalises sentences, swiping "this"
    /// and "is", then tapping "a" (or sliding on it a little, or a little too far and back),
    /// then swiping "test" types "This is a test"; after a full stop the next swipe starts the
    /// sentence with a capital.
    func testThisIsATestSwipedWithASingleLetterBetween() throws {
        for step in ["tap", "small slide", "slide out and back"] {
            let (field, plane) = try swipeKeyboard()
            field.autocapitalizationType = .sentences
            plane.engine.refreshAutoCapitalization()
            swipe("this", on: plane)
            swipe("is", on: plane)
            let key = try XCTUnwrap(plane.engine.layout.key(.character("a")))
            let a = CGPoint(x: key.frame.midX, y: key.frame.midY)
            switch step {
            case "tap":
                tap(.character("a"), on: plane)
            case "small slide":
                swipe(points: [a, CGPoint(x: a.x + 4, y: a.y), CGPoint(x: a.x + 8, y: a.y + 2)], on: plane)
            default:
                // Past the swipe threshold (a key's pitch), so it is read as a swipe.
                let far = plane.engine.layout.swipePitch * 1.3
                let out = stride(from: 0, through: far, by: 3).map { CGPoint(x: a.x + $0, y: a.y) }
                swipe(points: out + out.reversed().dropFirst(), on: plane)
            }
            swipe("test", on: plane)
            XCTAssertEqual(field.text, "This is a test", step)
        }

        let (field, plane) = try swipeKeyboard()
        field.autocapitalizationType = .sentences
        plane.engine.refreshAutoCapitalization()
        for word in ["this", "is"] { swipe(word, on: plane) }
        tap(.character("a"), on: plane)
        swipe("test", on: plane)
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("."), on: plane)
        tap(.layerSwitch(.letters), on: plane)
        swipe("it", on: plane)
        swipe("works", on: plane)
        XCTAssertEqual(field.text, "This is a test. It works")

        // A word a swipe back to its first key can mean ("lol" on l) still reads as itself.
        XCTAssertTrue(SwipeTyping.word("lol", startsAndEndsWith: "l"))
        XCTAssertFalse(SwipeTyping.word("as", startsAndEndsWith: "a"))
    }

    // MARK: - The host's update after Hex's own insert

    /// A host reports `textDidChange` for the keys' own edits, on the next runloop in
    /// some apps: the echo leaves the swipe's pending space and its word alone.
    func testAHostEchoAfterASwipeKeepsItsPendingSpace() throws {
        let (field, plane) = try swipeKeyboard()
        field.autocapitalizationType = .sentences
        plane.engine.refreshAutoCapitalization()
        swipe("this", on: plane)
        plane.engine.textDidChange()
        swipe("is", on: plane)
        plane.engine.textDidChange()
        tap(.character("a"), on: plane)
        swipe("test", on: plane)
        XCTAssertEqual(field.text, "This is a test")
    }

    /// A host whose proxy lags `insertText` sends `textDidChange` while still
    /// reporting the text from before it, nothing, or an empty string: word boundaries and
    /// casing read what Hex typed, so the space and the lowercase stay right.
    func testALaggingHostKeepsThePendingSpaceAndAddsNoStrayCapital() throws {
        for lag in LaggingField.Lag.allCases {
            let field = LaggingField()
            field.lag = lag
            let (_, plane) = try swipeKeyboard(target: field)
            field.autocapitalizationType = .sentences
            plane.engine.refreshAutoCapitalization()
            swipe("this", on: plane)
            plane.engine.textDidChange()
            swipe("is", on: plane)
            plane.engine.textDidChange()
            tap(.character("a"), on: plane)
            swipe("test", on: plane)
            XCTAssertEqual(field.text, "This is a test", "\(lag)")
        }
    }

    /// A host that stays behind longer than the keys believe one (`typingContextLifetime`)
    /// is read as it reports, so the swipe's pending space is no longer trusted.
    func testAHostStillBehindAfterTheLifetimeIsNoLongerBelieved() throws {
        let field = LaggingField()
        field.lag = .nothing
        let (_, plane) = try swipeKeyboard(target: field)
        plane.engine.clock = { [unowned self] in self.now }
        swipe("hello", on: plane)
        now += FullKeyboardEngine.typingContextLifetime + 1
        plane.engine.textDidChange()
        tap(.character("w"), on: plane)
        XCTAssertEqual(field.text, "hellow", "read as the host reports")
    }

    /// Text changed elsewhere, or a cursor move, is not Hex's echo: it still takes the
    /// swipe's pending space, and casing reads where the cursor now is.
    func testAChangeFromElsewhereOrACursorMoveDropsThePendingSpace() throws {
        for change in ["host edit", "cursor move"] {
            let (field, plane) = try swipeKeyboard()
            field.autocapitalizationType = .sentences
            plane.engine.refreshAutoCapitalization()
            swipe("hello", on: plane)
            XCTAssertEqual(field.text, "Hello")
            if change == "host edit" {
                field.insertText("x")
            } else {
                field.adjustTextPosition(byCharacterOffset: -field.cursorIndex)
            }
            plane.engine.textDidChange()
            XCTAssertEqual(plane.engine.isUppercase, change == "cursor move", "a cursor at the field's start")
            tap(.character("w"), on: plane)
            XCTAssertEqual(field.text, change == "host edit" ? "Helloxw" : "WHello", change)
        }
    }

    /// A delete slide right after a swipe (inside the short window a lagging host is believed)
    /// takes the swiped word's pending space with it: the next tap starts a new word.
    func testADeleteSlideRightAfterASwipeTakesItsPendingSpace() throws {
        let (field, plane) = try swipeKeyboard()
        field.autocapitalizationType = .sentences
        plane.engine.refreshAutoCapitalization()
        swipe("this", on: plane)
        swipe("test", on: plane)
        XCTAssertEqual(field.text, "This test")

        let step = plane.engine.layout.letterWidth
        let slide = DeleteWordSwipe(engine: plane.engine, touchID: 1, startX: 0)
        slide.move(to: -step * 1.2)
        XCTAssertEqual(field.text, "This ")
        tap(.character("a"), on: plane)
        XCTAssertEqual(field.text, "This a", "one space, not two")
    }

    /// Safari's address bar (a `.webSearch` field) types words exactly as a text field does: the
    /// same swipe, autocorrection on space and next-word suggestions. Only its `.` key is new.
    func testAWebSearchFieldTypesWordsAsATextFieldDoes() throws {
        func typing(in keyboardType: UIKeyboardType) throws -> (swipes: Bool, text: String, suggestions: [String]) {
            let field = FixtureTextTarget()
            field.keyboardType = keyboardType
            let (_, plane) = try swipeKeyboard(target: field)
            plane.engine.letterOdds = try XCTUnwrap(TypingDecoderModel.bundled("en"))
            let swipes = plane.engine.allowsSwipes
            swipe("hello", on: plane)
            for letter in "teh" { tap(.character(String(letter)), on: plane) }
            tap(.space, on: plane)
            return (swipes, field.text, plane.engine.suggestions.map(\.replacement))
        }
        let text = try typing(in: .default)
        let search = try typing(in: .webSearch)
        XCTAssertTrue(search.swipes)
        XCTAssertEqual(search.text, "hello the ", "swiped, then autocorrected on space")
        XCTAssertEqual(search.text, text.text)
        XCTAssertFalse(search.suggestions.isEmpty)
        XCTAssertEqual(search.suggestions, text.suggestions)
    }

    /// An autocorrection on space, with a host that still reports the text from before it: the
    /// next swipe reads the corrected text, so it adds no second space.
    func testAnAutocorrectionOnSpaceBehindAHostThenASwipeAddsNoSecondSpace() throws {
        let field = StaleField()
        let (_, plane) = try swipeKeyboard(target: field)
        for letter in "teh" { tap(.character(String(letter)), on: plane) }
        tap(.space, on: plane)
        XCTAssertEqual(field.text, "the ", "autocorrected on space")
        field.stale = "teh"
        plane.engine.textDidChange()
        swipe("world", on: plane)
        XCTAssertEqual(field.text, "the world", "no second space")
    }

    /// A field cleared from somewhere else (a send) takes the swipe's pending space with it:
    /// the next tap starts an empty field, capital and all.
    func testAFieldClearedAfterASwipeTakesThePendingSpaceWithIt() throws {
        let (field, plane) = try swipeKeyboard()
        field.autocapitalizationType = .sentences
        plane.engine.refreshAutoCapitalization()
        swipe("hello", on: plane)
        XCTAssertEqual(field.text, "Hello")
        while !field.text.isEmpty { field.deleteBackward() }
        plane.engine.textDidChange()
        XCTAssertTrue(plane.engine.isUppercase, "an empty field starts a sentence")
        tap(.character("a"), on: plane)
        XCTAssertEqual(field.text, "A", "no space and a capital")
    }

    /// A swipe whose word carries an apostrophe goes in with a smart quote, while the keys read
    /// the host's straight one: the echo still matches, so the pending space stays.
    func testASmartQuoteSwipeKeepsItsPendingSpaceAcrossAnEcho() throws {
        let (field, plane) = try swipeKeyboard()
        field.smartQuotesType = .yes
        let key = try XCTUnwrap(plane.engine.layout.key(.character("t")))
        plane.engine.touchBegan(id: 90, at: CGPoint(x: key.frame.midX, y: key.frame.midY))
        plane.engine.beginSwipe(touchID: 90)
        plane.engine.endSwipe(typing: ["don't"], points: 12, decodeTime: 0.001)
        XCTAssertEqual(field.text, "don\u{2019}t", "smart quotes curled it")
        plane.engine.textDidChange()
        tap(.character("w"), on: plane)
        XCTAssertEqual(field.text, "don\u{2019}t w")
    }

    /// A delete right after a pick, with a host still reporting the word before it: the held
    /// space goes, not a letter.
    func testADeleteAfterAPickBehindAHostTakesTheHeldSpaceNotALetter() throws {
        let field = StaleField(text: "teh world")
        let (_, plane) = try swipeKeyboard(target: field)
        field.adjustTextPosition(byCharacterOffset: -6)
        plane.engine.textDidChange()
        let pick = try XCTUnwrap(plane.engine.suggestions.first { $0.replacement == "the" })
        plane.engine.acceptSuggestion(pick)
        XCTAssertEqual(field.text, "the world")
        field.stale = ""
        tap(.delete, on: plane)
        XCTAssertEqual(field.text, "the world", "the held space goes, not a letter")
    }

    /// Another of the swipe's readings picked from the strip, with a host still reporting the
    /// old word: the new word keeps its pending space.
    func testAPickedSwipeReadingBehindAHostKeepsItsPendingSpace() throws {
        let field = StaleField()
        let (_, plane) = try swipeKeyboard(target: field)
        let key = try XCTUnwrap(plane.engine.layout.key(.character("h")))
        plane.engine.touchBegan(id: 91, at: CGPoint(x: key.frame.midX, y: key.frame.midY))
        plane.engine.beginSwipe(touchID: 91)
        plane.engine.endSwipe(typing: ["hello", "hullo"], points: 12, decodeTime: 0.001)
        XCTAssertEqual(field.text, "hello")
        field.stale = "hello"
        let reading = try XCTUnwrap(plane.engine.suggestions.first { $0.replacement == "hullo" })
        plane.engine.acceptSuggestion(reading)
        XCTAssertEqual(field.text, "hullo")
        plane.engine.textDidChange()
        tap(.character("a"), on: plane)
        XCTAssertEqual(field.text, "hullo a")
    }

    /// The plane hands the decoder each touch's time, so a pause on a letter the stroke runs
    /// over counts: "tired" with the finger slowing on r, "tied" on the same path without.
    func testASwipeReadsWhereTheFingerPaused() throws {
        for (pauses, word) in [(Set([2]), "tired"), (Set<Int>(), "tied")] {
            let (field, plane) = try swipeKeyboard()
            let (points, times) = SwipePath.timed("tired", keys: plane.engine.swipeKeys, pausingOn: pauses)
            let start: TimeInterval = 100
            plane.began(id: 50, sample: TypingLogTouchSample(point: points[0], timestamp: start + times[0]))
            for (point, time) in zip(points, times).dropFirst() {
                plane.moved(id: 50, sample: TypingLogTouchSample(point: point, timestamp: start + time))
            }
            plane.ended(id: 50, sample: TypingLogTouchSample(point: points[points.count - 1], timestamp: start + times[times.count - 1]))
            XCTAssertEqual(field.text, word, "pauses \(pauses)")
        }
    }

    /// TestFlight (build 56): "Manual typing right after swipe typing a word should add a space
    /// after for the next word." Apple's keyboard (iOS 27.2, watched in Messages) keeps a space
    /// pending after a swiped word: a letter, digit, opening mark or symbol goes in after it,
    /// closing punctuation goes against the word, and delete takes the letters, then the space.
    func testATapAfterASwipeStartsTheNextWordAsOnApplesKeyboard() throws {
        let (field, plane) = try swipeKeyboard()
        swipe("hello", on: plane)
        for letter in "world" { tap(.character(String(letter)), on: plane) }
        XCTAssertEqual(field.text, "hello world")
        for _ in 0..<5 { tap(.delete, on: plane) }
        XCTAssertEqual(field.text, "hello ", "delete takes the letters, then the space")
        tap(.delete, on: plane)
        XCTAssertEqual(field.text, "hello")

        for (mark, typed) in [(",", "hello,"), (".", "hello."), ("?", "hello?"), ("'", "hello'"), ("-", "hello-"), ("(", "hello ("), ("2", "hello 2"), ("@", "hello @"), ("\"", "hello \"")] {
            let (field, plane) = try swipeKeyboard()
            swipe("hello", on: plane)
            tap(.layerSwitch(.numbers), on: plane)
            tap(.character(mark), on: plane)
            XCTAssertEqual(field.text, typed, mark)
        }

        let (comma, keys) = try swipeKeyboard()
        swipe("hello", on: keys)
        tap(.layerSwitch(.numbers), on: keys)
        tap(.character(","), on: keys)
        tap(.layerSwitch(.letters), on: keys)
        tap(.character("w"), on: keys)
        XCTAssertEqual(comma.text, "hello,w", "the mark took the pending space")
        swipe("world", on: keys)
        XCTAssertEqual(comma.text, "hello,w world")

        let (shifted, shiftKeys) = try swipeKeyboard("Hi")
        shifted.autocapitalizationType = .sentences
        shiftKeys.engine.refreshAutoCapitalization()
        swipe("there", on: shiftKeys)
        tap(.character("y"), on: shiftKeys)
        XCTAssertEqual(shifted.text, "Hi there y", "no capital mid-sentence")
        swipe("you", on: shiftKeys)
        tap(.shift, on: shiftKeys)
        tap(.character("w"), on: shiftKeys)
        XCTAssertEqual(shifted.text, "Hi there y you W", "shift you set stays on")
    }

    func testASwipedWordFollowsSpacingAndPunctuationAsApplesDoes() {
        for (before, after) in [("Hi.", "Hi. "), ("(", "("), ("¿", "¿"), ("say \"", "say \""), ("3", "3 "), ("x\n", "x\n"), ("Look \u{FFFC}", "Look \u{FFFC}")] {
            XCTAssertEqual(SwipeTyping.needsSpace(before: before), after != before, before)
        }
        XCTAssertFalse(SwipeTyping.needsSpace(before: ""))
        XCTAssertFalse(SwipeTyping.needsSpace(before: nil))
        XCTAssertTrue(SwipeTyping.needsSpace(before: "\"hi\""), "a closing quote")
    }

    func testShiftGivesASwipedWordItsCapital() throws {
        let (field, plane) = try swipeKeyboard()
        tap(.shift, on: plane)
        swipe("hello", on: plane)
        XCTAssertEqual(field.text, "Hello")
        swipe("world", on: plane)
        XCTAssertEqual(field.text, "Hello world", "one-shot shift turned off")

        let (sentence, keys) = try swipeKeyboard("Great.")
        sentence.autocapitalizationType = .sentences
        keys.engine.refreshAutoCapitalization()
        swipe("thanks", on: keys)
        XCTAssertEqual(sentence.text, "Great. Thanks", "the space the swipe adds starts a sentence")

        let (locked, capsKeys) = try swipeKeyboard()
        tap(.shift, on: capsKeys)
        tap(.shift, on: capsKeys)
        swipe("people", on: capsKeys)
        XCTAssertEqual(locked.text, "PEOPLE", "caps lock")
    }

    /// Auto-capitalization off: no sentence-start capital on a swiped word, as on Apple's
    /// keyboard with it off; shift still gives one.
    func testAutoCapitalizationOffLeavesASwipedWordLowercase() throws {
        let (sentence, keys) = try swipeKeyboard("Great.")
        sentence.autocapitalizationType = .sentences
        keys.engine.autoCapitalizes = false
        swipe("thanks", on: keys)
        XCTAssertEqual(sentence.text, "Great. thanks", "the space the swipe adds starts no sentence")
        tap(.shift, on: keys)
        swipe("hello", on: keys)
        XCTAssertEqual(sentence.text, "Great. thanks Hello", "shift still capitalises")
    }

    /// A swipe that began low on row 2 and slid down onto the space bar is a space, not the
    /// letters the path crossed.
    func testASwipeDownFromRowTwoOntoSpaceTypesASpace() throws {
        let (field, plane) = try swipeKeyboard()
        let n = plane.engine.layout.key(.character("n"))!
        let space = plane.engine.layout.key(.space)!
        let start = CGPoint(x: n.frame.midX, y: n.frame.midY + 5)
        let end = CGPoint(x: start.x, y: space.frame.maxY - 4)
        plane.began(id: 50, sample: sample(start))
        plane.moved(id: 50, sample: sample(end))
        XCTAssertFalse(plane.swipe?.isSwiping == true, "retargets directly to space without flashing a swipe trail")
        XCTAssertEqual(plane.engine.touches[50]?.key.kind, .space)
        plane.ended(id: 50, sample: sample(end))
        XCTAssertEqual(field.text, " ")
    }

    /// Settings › Labs › Dvorak punctuation: p's left neighbour on row 1 is `.`, so a swipe
    /// to "past" crosses that key's hit frame before it has gone a key's pitch. A punctuation
    /// mark under the finger is still a character key: the swipe keeps its stroke and promotes,
    /// rather than being forgotten as a slide onto the space bar is.
    func testASwipeAcrossDvorakPunctuationStillPromotes() throws {
        engine.width = 402
        engine.letterLayout = .dvorak
        engine.dvorakPunctuation = true
        XCTAssertTrue(engine.layout.hasDvorakPunctuationRow)
        let plane = KeyboardKeyPlaneView(engine: engine)
        plane.swipe = SwipeTyping(engine: engine, model: try XCTUnwrap(TypingDecoderModel.bundled("en")))

        let p = try XCTUnwrap(engine.layout.key(.character("p")))
        let period = try XCTUnwrap(engine.layout.key(.character(".")))
        let cushion = FullKeyboardEngine.characterBorderCushion
        let start = CGPoint(x: p.frame.midX, y: p.frame.midY)
        let overPeriod = CGPoint(x: p.hitFrame.minX - cushion - 0.5, y: p.frame.midY)
        XCTAssertTrue(period.hitFrame.contains(overPeriod))
        XCTAssertLessThan(hypot(overPeriod.x - start.x, overPeriod.y - start.y), engine.layout.swipePitch,
                          "the period crossing sits inside the first pitch")

        plane.began(id: 50, sample: sample(start))
        plane.moved(id: 50, sample: sample(overPeriod))
        XCTAssertEqual(engine.touches[50]?.key.kind, .character("."), "the finger is over the period")
        XCTAssertFalse(plane.swipe?.isSwiping == true, "not yet a key's pitch from p")

        let tail = SwipePath.through("ast", keys: engine.swipeKeys)
        for point in tail {
            plane.moved(id: 50, sample: sample(point))
        }
        XCTAssertTrue(plane.swipe?.isSwiping == true, "the period did not forget the stroke")
        plane.ended(id: 50, sample: sample(tail[tail.count - 1]))
        XCTAssertEqual(target.text, "past")
    }

    /// A quick two-key roll over adjacent letters is not a swipe: it types the letter it began
    /// on rather than a rare reading, while a common two-key word still swipes.
    func testAShortMicroRollTypesItsStartingLetter() throws {
        for (from, to) in [("j", "k"), ("r", "e")] {
            let (field, plane) = try swipeKeyboard()
            let first = plane.engine.layout.key(.character(from))!
            let second = plane.engine.layout.key(.character(to))!
            let start = CGPoint(x: first.frame.midX, y: first.frame.midY)
            let direction: CGFloat = second.frame.midX >= first.frame.midX ? 1 : -1
            let end = CGPoint(x: second.frame.midX + direction * 2, y: second.frame.midY)
            let steps = 12
            let points = (0...steps).map { index -> CGPoint in
                let t = CGFloat(index) / CGFloat(steps)
                return CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t)
            }
            swipe(points: points, on: plane)
            XCTAssertEqual(field.text, from, "a micro-roll is the key it landed on")
        }
    }

    /// Common two-key words still swipe: their readings are prose, not a roll's junk.
    func testCommonTwoKeyWordsStillSwipe() throws {
        for word in ["we", "as", "ok"] {
            let (field, plane) = try swipeKeyboard()
            let first = plane.engine.layout.key(.character(String(word.first!)))!
            let last = plane.engine.layout.key(.character(String(word.last!)))!
            let start = CGPoint(x: first.frame.midX, y: first.frame.midY)
            let end = CGPoint(x: last.frame.midX + 2, y: last.frame.midY)
            let steps = 12
            let points = (0...steps).map { index -> CGPoint in
                let t = CGFloat(index) / CGFloat(steps)
                return CGPoint(x: start.x + (end.x - start.x) * t, y: start.y + (end.y - start.y) * t)
            }
            swipe(points: points, on: plane)
            XCTAssertEqual(field.text, word, word)
        }
    }

    func testMidWordMicroRollRescuesCommonTwoKeyWordsWithoutDoubleLoggingTapOffsets() throws {
        let (field, plane) = try swipeKeyboard()
        let journalDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("hex-journal-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: journalDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: journalDir) }
        let journalSettings = TypingJournalSettings(defaults: defaults)
        journalSettings.isEnabled = true
        let journal = TypingJournal(directory: journalDir, settings: journalSettings)
        plane.engine.journal = journal

        tap(.character("w"), on: plane, id: 1)
        tap(.character("h"), on: plane, id: 2)
        XCTAssertEqual(field.text, "wh")

        let a = try XCTUnwrap(plane.engine.layout.key(.character("a")))
        let s = try XCTUnwrap(plane.engine.layout.key(.character("s")))
        let start = CGPoint(x: a.frame.midX, y: a.frame.midY)
        // Roll 1.45 pitches across "a" -> "s" in 80 ms so even past the raised 1.35x mid-word
        // promotion threshold, "as" (unigram cost ~5.0) is rescued back to a tap on "a".
        let end = CGPoint(x: start.x + plane.engine.layout.swipePitch * 1.45, y: s.frame.midY)
        let steps = 8
        for i in 0...steps {
            let frac = CGFloat(i) / CGFloat(steps)
            let pt = CGPoint(x: start.x + (end.x - start.x) * frac, y: start.y + (end.y - start.y) * frac)
            let t = 10.0 + 0.08 * Double(frac)
            let s = TypingLogTouchSample(point: pt, timestamp: t)
            if i == 0 {
                plane.began(id: 3, sample: s)
            } else if i < steps {
                plane.moved(id: 3, sample: s)
            } else {
                plane.ended(id: 3, sample: s)
            }
        }
        tap(.character("t"), on: plane, id: 4)
        XCTAssertEqual(field.text, "what", "mid-word thumb roll across a->s must not inject ' as'")
        XCTAssertEqual(journal.current.keys["a"]?.count, 1, "rescued swipe must not double-log tap offset")
    }

    func testClosingQuoteAfterSwipedWordAttachesWithoutInsertingSpace() throws {
        let (field, plane) = try swipeKeyboard()
        field.smartQuotesType = .yes
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("\""), on: plane)
        tap(.layerSwitch(.letters), on: plane)
        swipe("hello", on: plane)
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("\""), on: plane)
        XCTAssertEqual(field.text, "\u{201C}hello\u{201D}", "closing quote attaches without space and curls closed")
    }

    /// A word of your own typed with taps has stood when the words after it are swiped
    /// (`FullKeyboardEngine.ownWordEnded`): a swipe ends the word before it as a space does.
    func testATappedOwnWordStandsWhenTheNextWordsAreSwiped() throws {
        let directory = FileManager.default.temporaryDirectory.appendingPathComponent("own-words-swipe-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: directory) }
        let (field, plane) = try swipeKeyboard()
        plane.engine.journal = TypingJournal(directory: directory, settings: TypingJournalSettings(defaults: defaults))
        plane.engine.autocorrect.decoder = TypingDecoder(model: try XCTUnwrap(TypingDecoderModel.bundled("en")))
        for letter in "zorblatix" { tap(.character(String(letter)), on: plane) }
        swipe("hello", on: plane)
        XCTAssertEqual(field.text, "zorblatix hello")
        XCTAssertEqual(plane.engine.stagedOwnWord?.word, "zorblatix", "ended by the swipe, as by a space")
        XCTAssertNil(LearnedWordsStore(defaults: defaults).pendingCounts(for: "zorblatix"), "nothing was finished after it yet")
        swipe("the", on: plane)
        XCTAssertEqual(field.text, "zorblatix hello the")
        XCTAssertEqual(LearnedWordsStore(defaults: defaults).pendingCounts(for: "zorblatix")?.sessions, 1)
    }

    func testSwipeBoundaryPrefetchSwitchOffParityAndSecureFieldGate() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let lm = SwipeTestLM()
        let (offField, offPlane) = try swipeKeyboard()
        offPlane.engine.letterOdds = model
        let (onField, onPlane) = try swipeKeyboard()
        onPlane.engine.letterOdds = model
        onPlane.engine.autocorrect.typingLM = lm
        onPlane.engine.configureForField()

        // Word 0 and unloaded LM stay byte-identical to Smart context OFF.
        for word in ["hello", "world", "the", "keyboard"] {
            swipe(word, on: offPlane)
            swipe(word, on: onPlane)
        }
        XCTAssertEqual(onField.text, offField.text, "unready LM matches OFF byte-identically")
        XCTAssertEqual(lm.prefetchedKeys.suffix(4), ["hello", "hello world", "hello world the", "hello world the keyboard"])

        // Picking a strip alternative re-prefetches the updated boundary right away.
        let alt = try XCTUnwrap(onPlane.engine.suggestions.first { $0.kind == .swiped })
        onPlane.engine.acceptSuggestion(alt)
        XCTAssertEqual(lm.prefetchedKeys.last, "hello world the \(alt.replacement)")

        // Deleting a swiped word then beginning a new swipe re-prefetches during the stroke.
        tap(.delete, on: onPlane)
        lm.prefetchedKeys.removeAll()
        swipe("keyboard", on: onPlane, lift: false)
        XCTAssertEqual(lm.prefetchedKeys.last, "hello world the")
        onPlane.cancelled(id: 50, sample: sample(.zero))

        // Word-0 empty context never uses a neural snapshot even if one exists.
        let (w0Field, w0Plane) = try swipeKeyboard()
        w0Plane.engine.letterOdds = model
        lm.oddsByKey[""] = ["marry": -0.5]
        w0Plane.engine.autocorrect.typingLM = lm
        w0Plane.engine.configureForField()
        XCTAssertNil(w0Plane.engine.swipeNeuralSnapshot(leftContext: ""))
        swipe("hello", on: w0Plane)
        XCTAssertEqual(w0Field.text, "hello")

        // Secure fields clear prefetch and never hand text to the neural model.
        let secureField = FixtureTextTarget()
        secureField.isSecureTextEntry = true
        let (_, securePlane) = try swipeKeyboard(target: secureField)
        securePlane.engine.letterOdds = model
        lm.prefetchedKeys.removeAll()
        lm.clearedCount = 0
        securePlane.engine.autocorrect.typingLM = lm
        securePlane.engine.configureForField()
        swipe("secret", on: securePlane)
        XCTAssertTrue(lm.prefetchedKeys.isEmpty, "secure field never prefetches")
        XCTAssertNil(securePlane.engine.swipeNeuralSnapshot(leftContext: "secret "))
    }

    func testSwipeNeuralRankingCaseSensitiveProperNounsAndPreviewMatch() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let lm = SwipeTestLM()
        // Case-sensitive proper noun "Mary" wins after "talk to", while "marry" stays after "want to".
        lm.oddsByKey["talk to"] = ["Mary": -2.5]
        lm.oddsByKey["want to"] = ["Mary": -15.0, "may": -15.0]
        let (field, plane) = try swipeKeyboard("talk to")
        field.autocapitalizationType = .sentences
        plane.engine.letterOdds = model
        plane.engine.autocorrect.typingLM = lm
        plane.engine.configureForField()
        plane.engine.refreshAutoCapitalization()
        lm.prefetchBoundary(leftContext: "talk to ")
        swipe("mary", on: plane)
        XCTAssertEqual(field.text, "talk to Mary", "case-sensitive neural odds flip 'marry' -> 'Mary'")

        let (field2, plane2) = try swipeKeyboard("want to")
        field2.autocapitalizationType = .sentences
        plane2.engine.letterOdds = model
        plane2.engine.autocorrect.typingLM = lm
        plane2.engine.configureForField()
        plane2.engine.refreshAutoCapitalization()
        lm.prefetchBoundary(leftContext: "want to ")
        swipe("marry", on: plane2)
        XCTAssertEqual(field2.text, "want to marry", "low P(Mary | want to) keeps 'marry'")

        // Preview uses the same snapshot lookup.
        let cands = try XCTUnwrap(plane.swipe?.decoder.decode(SwipePath.through("mary", keys: plane.engine.swipeKeys), keys: plane.engine.swipeKeys, previous: "to", limit: 8))
        let snap = try XCTUnwrap(plane.engine.swipeNeuralSnapshot(leftContext: "talk to "))
        XCTAssertEqual(plane.swipe?.ranked(cands, snapshot: snap).first, "mary")
    }

    func testSwipeRetroactiveNeuralRepairUndoSuppressionStripPickAndRetries() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let lm = SwipeTestLM()
        let (field, plane) = try swipeKeyboard("want to")
        field.autocapitalizationType = .sentences
        field.documentIdentifier = UUID()
        plane.engine.letterOdds = model
        plane.engine.autocorrect.decoder = TypingDecoder(model: model)
        plane.engine.autocorrect.typingLM = lm
        plane.engine.configureForField()
        plane.engine.refreshAutoCapitalization()

        // Swipe t-1 as "Mary" (auto-cap proper noun, NOT shifted), then swipe "you" -> repairs to "marry".
        lm.oddsByKey["want to"] = ["Mary": -1.5]
        lm.clauseScores = ["Mary": -14.0, "marry": -5.0]
        swipe("mary", on: plane)
        XCTAssertEqual(field.text, "want to Mary")
        swipe("you", on: plane)
        XCTAssertEqual(field.text, "want to marry you", "retroactive repair fixes unshifted auto-cap swipe t-1")
        XCTAssertNotNil(plane.engine.activeRetroactiveUndo, "undo unit is intact for strip & Backspace")

        // 1-tap Backspace undoes retroactive repair and suppresses ("Mary", "marry") in session.
        tap(.delete, on: plane)
        XCTAssertEqual(field.text, "want to Mary you")
        XCTAssertTrue(plane.engine.retroactiveRepair.isSuppressed(wrong: "Mary", right: "marry"))
        // Tapping a letter next still inserts the swipe's pending space after "you".
        tap(.character("r"), on: plane)
        XCTAssertEqual(field.text, "want to Mary you r")

        // Explicit strip pick is never retroactively overwritten.
        let (f2, p2) = try swipeKeyboard("want to")
        f2.documentIdentifier = UUID()
        p2.engine.letterOdds = model
        p2.engine.autocorrect.decoder = TypingDecoder(model: model)
        p2.engine.autocorrect.typingLM = lm
        p2.engine.configureForField()
        swipe("mary", on: p2)
        if let pick = p2.engine.suggestions.first(where: { $0.kind == .swiped }) {
            let chosen = pick.replacement
            p2.engine.acceptSuggestion(pick)
            XCTAssertTrue(p2.engine.swipedWord?.repairCandidates.isEmpty == true, "strip pick clears repair candidates")
            var scores = ["mary": -1.0, "marry": -1.0, "may": -1.0]; scores[chosen] = -20.0; lm.clauseScores = scores
            swipe("now", on: p2)
            XCTAssertEqual(f2.text, "want to \(chosen) now")
        }

        // Swipe t-1 ("were") -> tap t ("going") + Space repairs "were" -> "we're".
        let (f3, p3) = try swipeKeyboard("know")
        f3.documentIdentifier = UUID()
        let lm3 = SwipeTestLM()
        lm3.oddsByKey["know"] = ["were": -1.5]
        lm3.clauseScores = ["were": -13.0, "we're": -5.0]
        p3.engine.letterOdds = model
        p3.engine.autocorrect.decoder = TypingDecoder(model: model)
        p3.engine.autocorrect.typingLM = lm3
        p3.engine.configureForField()
        swipe("were", on: p3)
        XCTAssertEqual(f3.text, "know were")
        for ch in "going" { tap(.character(String(ch)), on: p3) }
        tap(.space, on: p3)
        XCTAssertEqual(f3.text, "know we're going ")

        // SwipeRetries still demotes deleted readings and excludes them from repair candidates.
        let (f4, p4) = try swipeKeyboard("so")
        f4.documentIdentifier = UUID()
        let lm4 = SwipeTestLM()
        p4.engine.letterOdds = model
        p4.engine.autocorrect.typingLM = lm4
        p4.engine.configureForField()
        let firstSwipeKey = try XCTUnwrap(p4.engine.layout.key(.character("t")))
        func fakeSwipe(_ readings: [String]) {
            p4.engine.touchBegan(id: 94, at: CGPoint(x: firstSwipeKey.frame.midX, y: firstSwipeKey.frame.midY))
            p4.engine.beginSwipe(touchID: 94)
            let cands = readings.enumerated().map { SwipeDecoder.Candidate(text: $1, cost: Double($0), geo: Double($0), lm: 5, lmWeight: 1.45) }
            p4.engine.endSwipe(typing: readings, points: 10, decodeTime: 0.001, scoredCandidates: cands)
        }
        fakeSwipe(["two", "yep", "tip"])
        XCTAssertEqual(f4.text, "so two")
        tap(.delete, on: p4)
        fakeSwipe(["two", "yep", "tip"])
        XCTAssertEqual(f4.text, "so yep")
        XCTAssertFalse(p4.engine.swipedWord?.repairCandidates.contains { $0.word.lowercased() == "two" } == true)
    }

    func testSwipeProperNounsCapitalizeWithAutoCapAndLondon() throws {
        let model = try XCTUnwrap(TypingDecoderModel.bundled("en"))
        let (field, plane) = try swipeKeyboard("see you on")
        field.autocapitalizationType = .sentences
        plane.engine.letterOdds = model
        plane.engine.autocorrect.decoder = TypingDecoder(model: model)
        plane.engine.refreshAutoCapitalization()
        swipe("monday", on: plane)
        XCTAssertEqual(field.text, "see you on Monday")

        let checks: [(prefix: String, word: String, expected: String)] = [
            ("meeting on", "tuesday", "Tuesday"),
            ("in", "january", "January"),
            ("in", "february", "February"),
            ("in", "december", "December"),
            ("flying to", "thailand", "Thailand"),
            ("trip to", "london", "London"),
            ("trip to", "paris", "Paris"),
            ("trip to", "toronto", "Toronto"),
            ("trip to", "tokyo", "Tokyo"),
            ("my", "iphone", "iPhone"),
            ("open", "chatgpt", "ChatGPT"),
        ]
        for check in checks {
            let (f, p) = try swipeKeyboard(check.prefix)
            f.autocapitalizationType = .sentences
            p.engine.letterOdds = model
            p.engine.autocorrect.decoder = TypingDecoder(model: model)
            p.engine.refreshAutoCapitalization()
            swipe(check.word, on: p)
            XCTAssertEqual(f.text, "\(check.prefix) \(check.expected)", check.word)
        }

        // B646 check: typed "london" capitalises with both Spatial ON and OFF on space and period.
        for spatial in [true, false] {
            let (f, p) = try swipeKeyboard("such as: ")
            f.autocapitalizationType = .sentences
            p.engine.letterOdds = model
            p.engine.autocorrect.decoder = spatial ? TypingDecoder(model: model) : nil
            for ch in "london" { tap(.character(String(ch)), on: p) }
            tap(.layerSwitch(.numbers), on: p)
            tap(.character("."), on: p)
            XCTAssertEqual(f.text, "such as: London.", "spatial=\(spatial)")
        }
    }

    /// Bellhop B286: closing quotes and punctuation right after a swiped word attach without an
    /// extra space, including after an earlier inch mark (`5"`) and accent-picked curly quotes.
    func testClosingQuotesAndMarksAfterSwipedWordAttachWithoutSpace() throws {
        let (field, plane) = try swipeKeyboard("When swiping after opening a quote like this, ")
        field.smartQuotesType = .yes
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("\""), on: plane)
        tap(.layerSwitch(.letters), on: plane)
        for w in ["an", "extra", "space", "quote"] { swipe(w, on: plane) }
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("\""), on: plane)
        XCTAssertEqual(field.text, "When swiping after opening a quote like this, \u{201C}an extra space quote\u{201D}")

        // After closing the quote, another swipe adds a space, and a new quote opens with a space.
        tap(.layerSwitch(.letters), on: plane)
        swipe("next", on: plane)
        tap(.layerSwitch(.numbers), on: plane)
        tap(.character("\""), on: plane)
        XCTAssertTrue(field.text.hasSuffix("\u{201D} next \u{201C}"), "got: \(field.text)")

        // Inch mark before an opening quote must not flip quote parity.
        let (inchField, inchPlane) = try swipeKeyboard("5\" tall, \u{201C}")
        inchField.smartQuotesType = .yes
        swipe("hello", on: inchPlane)
        tap(.layerSwitch(.numbers), on: inchPlane)
        tap(.character("\""), on: inchPlane)
        XCTAssertEqual(inchField.text, "5\" tall, \u{201C}hello\u{201D}")

        // Direct attachment check for closing curly quote, guillemets, brackets, and clause marks.
        for mark: Character in ["\u{201D}", "\u{2019}", "»", "›", ")", "]", ".", ",", "!", "?", ";", ":"] {
            XCTAssertTrue(FullKeyboardEngine.attachesAfterWord(mark, before: "hello"), "mark \(mark) must attach")
        }
    }

    /// Mid-word, a tiny downward thumb wobble (10 pt) off row 2 into the space-bar gap stays the
    /// letter tapped; a deliberate slide (20+ pt) onto the space bar still retargets to space.
    func testMidWordRowTwoShortSlideStaysLetterWhileDeliberateSlideTypesSpace() throws {
        let (field, plane) = try swipeKeyboard()
        tap(.character("c"), on: plane, id: 1)
        tap(.character("a"), on: plane, id: 2)
        XCTAssertTrue(plane.engine.isMidTappedWord)

        let b = try XCTUnwrap(plane.engine.layout.key(.character("b")))
        let start = CGPoint(x: b.frame.midX, y: b.frame.maxY - 3)
        let wobble = CGPoint(x: start.x, y: start.y + 10)
        XCTAssertEqual(plane.engine.layout.hitTest(wobble)?.kind, .space)
        plane.began(id: 3, sample: sample(start))
        plane.moved(id: 3, sample: sample(wobble))
        XCTAssertEqual(plane.engine.touches[3]?.key.kind, .character("b"), "10 pt mid-word wobble must stay 'b'")
        plane.ended(id: 3, sample: sample(wobble))
        XCTAssertEqual(field.text, "cab")

        let space = try XCTUnwrap(plane.engine.layout.key(.space))
        let deliberate = CGPoint(x: start.x, y: space.frame.minY + 10)
        plane.began(id: 4, sample: sample(start))
        plane.moved(id: 4, sample: sample(deliberate))
        XCTAssertEqual(plane.engine.touches[4]?.key.kind, .space, "deliberate downward slide still types space")
        plane.ended(id: 4, sample: sample(deliberate))
        XCTAssertEqual(field.text, "cab ")
    }

    /// Mid-word, a 1.5x-pitch drag does not promote into a swipe at all, and a quick 1.75x-pitch
    /// two-key rollover still rescues back to its starting letter instead of injecting a word.
    func testMidWordSwipeRolloverThresholdAndMicroRollRescue() throws {
        let (field, plane) = try swipeKeyboard()
        tap(.character("r"), on: plane, id: 1)
        tap(.character("e"), on: plane, id: 2)

        let a = try XCTUnwrap(plane.engine.layout.key(.character("a")))
        let pitch = plane.engine.layout.swipePitch
        let start = CGPoint(x: a.frame.midX, y: a.frame.midY)
        let midRoll = CGPoint(x: start.x + pitch * 1.5, y: start.y)
        plane.began(id: 3, sample: TypingLogTouchSample(point: start, timestamp: 1.0))
        plane.moved(id: 3, sample: TypingLogTouchSample(point: midRoll, timestamp: 1.04))
        XCTAssertFalse(plane.swipe?.isSwiping == true, "1.5x pitch mid-word must stay below 1.65x promotion threshold")
        plane.ended(id: 3, sample: TypingLogTouchSample(point: midRoll, timestamp: 1.06))
        XCTAssertEqual(field.text, "rea")

        // Push just past 1.65x (1.75x) across two keys in 90 ms: micro-roll rescues back to 'i'.
        let iKey = try XCTUnwrap(plane.engine.layout.key(.character("i")))
        let oKey = try XCTUnwrap(plane.engine.layout.key(.character("o")))
        let iStart = CGPoint(x: iKey.hitFrame.minX + 2, y: iKey.frame.midY)
        let iEnd = CGPoint(x: iStart.x + pitch * 1.75, y: oKey.frame.midY)
        XCTAssertEqual(plane.engine.layout.hitTest(iEnd)?.kind, .character("o"))
        plane.began(id: 4, sample: TypingLogTouchSample(point: iStart, timestamp: 2.0))
        plane.moved(id: 4, sample: TypingLogTouchSample(point: CGPoint(x: iStart.x + pitch * 0.9, y: iStart.y), timestamp: 2.04))
        plane.moved(id: 4, sample: TypingLogTouchSample(point: iEnd, timestamp: 2.08))
        XCTAssertTrue(plane.swipe?.isSwiping == true, "1.75x pitch crosses 1.65x promotion threshold")
        plane.ended(id: 4, sample: TypingLogTouchSample(point: iEnd, timestamp: 2.09))
        XCTAssertEqual(field.text, "reai", "fast 2-key mid-word roll past 1.65x must rescue to starting letter")
    }

    /// Lowercase mid-sentence English swipes penalise rare strongly capitalised proper nouns
    /// (e.g. 'lakers', en.names share 95) so close common words ('lots') win instead of hijacking.
    func testLowercaseMidSentenceSwipePrefersCommonWordOverStrongProperNoun() throws {
        let (field, plane) = try swipeKeyboard("we have")
        field.autocapitalizationType = .sentences
        plane.engine.refreshAutoCapitalization()
        XCTAssertFalse(plane.engine.isUppercase)
        XCTAssertFalse(plane.engine.swipeStartsSentence)
        let swipe = try XCTUnwrap(plane.swipe)
        let close = [
            SwipeDecoder.Candidate(text: "lakers", cost: 10.0),
            SwipeDecoder.Candidate(text: "lots", cost: 11.5),
        ]
        XCTAssertEqual(swipe.ranked(close), ["lots", "lakers"])

        // When the user explicitly shifts, the proper noun keeps its unpenalised rank.
        tap(.shift, on: plane, id: 10)
        XCTAssertTrue(plane.engine.isUppercase)
        XCTAssertEqual(swipe.ranked(close), ["lakers", "lots"])
    }
}

private final class SwipeTestLM: TypingLMScoring, @unchecked Sendable {
    var prefetchedKeys: [String] = []
    var clearedCount = 0
    var oddsByKey: [String: [String: Double]] = [:]
    var clauseScores: [String: Double]?

    func prefetchBoundary(leftContext: String) {
        let key = TypingLMContext.key(leftContext)
        if !key.isEmpty, prefetchedKeys.last != key { prefetchedKeys.append(key) }
    }

    func snapshot(leftContext: String) -> TypingLMSnapshot? {
        let key = TypingLMContext.key(leftContext)
        guard !key.isEmpty, let table = oddsByKey[key] else { return nil }
        return TypingLMSnapshot(contextKey: key, prefetchMS: 1.5) { word, _ in table[word] }
    }

    func scoreClause(
        left: String, candidates: [String], right: String,
        completion: @escaping @MainActor @Sendable ([String: Double]?) -> Void
    ) {
        let scores = clauseScores
        MainActor.assumeIsolated { completion(scores) }
    }

    func clearPrefetch() { clearedCount += 1 }
}

/// A host whose proxy keeps reporting `stale` until it is cleared, as one that has not caught
/// up to the keys' last insert yet.
@MainActor
private final class StaleField: FixtureTextTarget {
    var stale: String?

    override var documentContextBeforeInput: String? {
        stale ?? super.documentContextBeforeInput
    }
}
