import CoreGraphics

/// Settings › Keyboard › Number row's band, above row 1 on an iPhone (`KeyboardMetrics.numberRowHeight`).
extension KeyboardLayout {
    /// `KeyboardKey.row` for the band's keys (row 1 is 0, the strip's Hex key -1).
    static let numberRowIndex = -2
    static let numberRowDigits = "1234567890".map(String.init)

    /// Whether this layout has the band: its switch is on and this is an iPhone. Every page
    /// draws keys in it, so the keyboard keeps its height from page to page.
    static func drawsNumberRow(_ metrics: KeyboardMetrics) -> Bool {
        metrics.numberRowHeight > 0
    }

    /// What the band holds on a page: 1 to 0 on the letters and #+= pages, which have no digits
    /// of their own. The 123 page's row 1 is those digits, so its band holds the #+= page's row 1
    /// ([ ] { } # % ^ * + =), as Apple's 13-inch iPad keyboard puts those symbols right under its
    /// number row on its 123 page (iPadOS 27.2 simulator). None of them is on the 123 page already.
    static func numberRowKeys(for layer: KeyboardLayer, language: KeyboardLanguage) -> [String] {
        layer == .numbers ? characterRows(for: .symbols, language: language)[0] : numberRowDigits
    }
}
