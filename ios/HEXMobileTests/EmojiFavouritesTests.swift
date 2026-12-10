import UIKit
import XCTest
@testable import HEX

/// Settings › Labs › Emoji favourites: a long press on an emoji in the panel pins it to a
/// Favourites section above Frequently used, in the order it was pinned, and the same long press
/// takes it out again. Off, the panel has no section and the store keeps nothing.
@MainActor
final class EmojiFavouritesTests: XCTestCase {
    private var suiteName: String!
    private var defaults: UserDefaults!

    override func setUp() async throws {
        suiteName = "EmojiFavouritesTests-\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
        defaults.removePersistentDomain(forName: suiteName)
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    private func library() throws -> EmojiLibrary {
        try XCTUnwrap(EmojiLibrary.load(language: "en", bundle: Bundle(for: FullKeyboardView.self)))
    }

    /// The pins are the person's, kept in the App Group through the next keyboard, in the order
    /// they were pinned; unpinning takes one out and leaves the rest in their places.
    func testPinsKeepTheirOrderAndRoundTripThroughTheAppGroup() throws {
        let store = EmojiUsageStore(defaults: defaults)
        XCTAssertTrue(store.pins.isEmpty)
        XCTAssertTrue(store.togglePin("🎉"), "pinned")
        XCTAssertTrue(store.togglePin("🔥"))
        XCTAssertEqual(EmojiUsageStore(defaults: defaults).pins, ["🎉", "🔥"], "the order they were pinned, next launch too")
        XCTAssertTrue(EmojiUsageStore(defaults: defaults).isPinned("🔥"))

        XCTAssertFalse(store.togglePin("🎉"), "unpinned")
        XCTAssertEqual(EmojiUsageStore(defaults: defaults).pins, ["🔥"], "the rest keep their places")
        XCTAssertFalse(store.isEmpty, "a pin is kept too")
        store.clear()
        XCTAssertTrue(EmojiUsageStore(defaults: defaults).pins.isEmpty, "Clear emoji history empties the pins")
    }

    /// On, the pinned emoji come first, in their own section above Frequently used, in the order
    /// they were pinned; a pin is not repeated in Frequently used. Off, there is no section
    /// however many are pinned.
    func testPinnedEmojiLeadInTheirOwnSection() throws {
        let library = try library()
        let usage = EmojiUsageStore(defaults: defaults)
        let party = try XCTUnwrap(library.entryByEmoji["🎉"])
        let fire = try XCTUnwrap(library.entryByEmoji["🔥"])
        usage.record("🎉")
        usage.record("🔥")
        usage.togglePin("🔥")
        usage.togglePin("🎉")

        let panel = EmojiPanelView(library: library, usage: usage)
        panel.favouritesEnabled = true
        panel.frame = CGRect(x: 0, y: 0, width: 402, height: 300)
        panel.fill(before: nil)
        XCTAssertEqual(panel.sections.first?.title, "Favourites")
        XCTAssertEqual(panel.sections.first?.entries, [fire, party], "pinned order: fire, then party")
        XCTAssertEqual(panel.sections.count > 1 ? panel.sections[1].title : nil, "Frequently used")
        XCTAssertFalse(panel.sections[1].entries.contains(fire), "a pin is not repeated below")
        XCTAssertFalse(panel.sections[1].entries.contains(party))

        // Off, the same pins draw no section at all.
        let off = EmojiPanelView(library: library, usage: usage)
        off.favouritesEnabled = false
        off.frame = CGRect(x: 0, y: 0, width: 402, height: 300)
        off.fill(before: nil)
        XCTAssertEqual(off.sections.first?.title, "Frequently used", "the Lab off hides Favourites")
        XCTAssertFalse(off.sections.contains { $0.title == "Favourites" })
    }

    /// Pinning from the panel fills it again at once: the section comes, and taking the pin out
    /// puts the emoji back into Frequently used in its use order.
    func testPinningAndUnpinningFromThePanelRefillIt() throws {
        let library = try library()
        let usage = EmojiUsageStore(defaults: defaults)
        let party = try XCTUnwrap(library.entryByEmoji["🎉"])
        usage.record("🎉")
        let panel = EmojiPanelView(library: library, usage: usage)
        panel.favouritesEnabled = true
        panel.frame = CGRect(x: 0, y: 0, width: 402, height: 300)
        panel.fill(before: nil)
        XCTAssertFalse(panel.sections.contains { $0.title == "Favourites" }, "nothing pinned yet")

        panel.setPinned(true, entry: party)
        XCTAssertEqual(panel.sections.first?.title, "Favourites")
        XCTAssertEqual(panel.sections.first?.entries, [party])

        panel.setPinned(false, entry: party)
        XCTAssertFalse(panel.sections.contains { $0.title == "Favourites" }, "unpinning takes the section away")
        XCTAssertEqual(panel.sections.first?.entries.first, party, "and the emoji is back under Frequently used")
    }

    /// Off by default, the App Group key is `experiments.emojiFavourites`, and
    /// `--experiment-emoji-favourites` turns it on.
    func testEmojiFavouritesIsOffByDefault() {
        let settings = FullKeyboardSettings(defaults: defaults)
        XCTAssertFalse(settings.emojiFavourites)
        XCTAssertFalse(FullKeyboardSettings(defaults: nil).emojiFavourites, "without the App Group")
        settings.applyLaunchArguments(["HEX", FullKeyboardSettings.emojiFavouritesLaunchArgument])
        XCTAssertTrue(settings.emojiFavourites)
        XCTAssertEqual(defaults.object(forKey: "experiments.emojiFavourites") as? Bool, true)
    }
}
