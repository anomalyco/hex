import Foundation

/// What the keyboard's capture page found WebKit able to do, from its one-line probe
/// (`KeyboardWebCapture`): `getUserMedia` for the microphone and an `AudioContext` to read the
/// samples. iOS Lockdown Mode turns both off, and a keyboard extension has no API that says so.
nonisolated struct KeyboardWebCaptureCapability: Equatable, Sendable {
    let hasGetUserMedia: Bool
    let hasAudioContext: Bool

    /// Lockdown Mode's signature: WebKit's microphone or its audio is gone, so in-keyboard
    /// dictation can't record anything however Hex asks.
    var isUnavailable: Bool { !hasGetUserMedia || !hasAudioContext }

    static let available = KeyboardWebCaptureCapability(hasGetUserMedia: true, hasAudioContext: true)
}

/// Whether the keyboard's WebKit page can open the microphone at all, kept in the App Group
/// between keyboards. The page asks once (it posts its `KeyboardWebCaptureCapability` as it loads,
/// which the keyboard reaches before the first dictation tap), so the Hex key can say why it
/// can't dictate instead of failing through the capture's error path. A verdict recorded on
/// another iOS version is ignored: an OS update may lift or add the restriction, and the next
/// page load asks again.
nonisolated struct KeyboardCaptureAvailability {
    static let availableKey = "keyboard.webCaptureAvailable"
    static let checkedOnKey = "keyboard.webCaptureCheckedOn"

    private let defaults: UserDefaults?

    init(defaults: UserDefaults? = KeyboardBridge.sharedDefaults) {
        self.defaults = defaults
    }

    /// The page found WebKit's microphone or its audio missing, on this iOS version.
    var isUnavailable: Bool {
        guard defaults?.string(forKey: Self.checkedOnKey) == Self.osVersion,
              let available = defaults?.object(forKey: Self.availableKey) as? Bool
        else { return false }
        return !available
    }

    /// Keeps the page's answer for the next dictation tap and the next keyboard.
    func record(_ capability: KeyboardWebCaptureCapability, osVersion: String = Self.osVersion) {
        defaults?.set(!capability.isUnavailable, forKey: Self.availableKey)
        defaults?.set(osVersion, forKey: Self.checkedOnKey)
    }

    func forget() {
        defaults?.removeObject(forKey: Self.availableKey)
        defaults?.removeObject(forKey: Self.checkedOnKey)
    }

    /// The running system, as stamped with each verdict.
    static var osVersion: String {
        let version = ProcessInfo.processInfo.operatingSystemVersion
        return "\(version.majorVersion).\(version.minorVersion).\(version.patchVersion)"
    }
}
