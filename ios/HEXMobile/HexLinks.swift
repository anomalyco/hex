import SafariServices
import UIKit

/// Hex's web pages and contact links for the iPhone app.
enum HexLinks {
    static let site = URL(string: "https://anoma.ly/hex")!
    static let privacyPolicy = site.appending(path: "privacy")
    static let support = site.appending(path: "iphone")
    static let reportIssue = URL(string: "https://github.com/anomalyco/hex/issues/new/choose")!
    // Stand-in address; confirm final address before merging.
    static let feedbackEmail = "hex@anoma.ly"
    static let appStoreReview = URL(string: "itms-apps://itunes.apple.com/app/id6836837368?action=write-review")!

    /// A `mailto:` draft addressed to `feedbackEmail` with a short, editable device block.
    /// Hex sends nothing itself; the person's mail app owns the draft.
    static func feedbackEmailURL(
        appVersion: String,
        appBuild: String,
        iosVersion: String,
        modelIdentifier: String
    ) -> URL {
        let body = "\n\nHex \(appVersion) (\(appBuild))\niOS \(iosVersion)\n\(modelIdentifier)"
        var components = URLComponents()
        components.scheme = "mailto"
        components.path = feedbackEmail
        components.queryItems = [
            URLQueryItem(name: "subject", value: "Hex for iPhone"),
            URLQueryItem(name: "body", value: body),
        ]
        return components.url ?? URL(string: "mailto:\(feedbackEmail)")!
    }

    @MainActor
    static func feedbackEmailURL() -> URL {
        let info = Bundle.main.infoDictionary
        return feedbackEmailURL(
            appVersion: info?["CFBundleShortVersionString"] as? String ?? "",
            appBuild: info?["CFBundleVersion"] as? String ?? "",
            iosVersion: UIDevice.current.systemVersion,
            modelIdentifier: modelIdentifier
        )
    }

    /// The model identifier (`iPhone17,1`), or the simulated one on a simulator.
    static var modelIdentifier: String {
        if let simulated = ProcessInfo.processInfo.environment["SIMULATOR_MODEL_IDENTIFIER"] {
            return simulated
        }
        var system = utsname()
        uname(&system)
        return withUnsafeBytes(of: &system.machine) {
            String(decoding: $0.prefix { $0 != 0 }, as: UTF8.self)
        }
    }
}

/// Opens a web page in Safari inside Hex (`SFSafariViewController`), over whatever is showing.
@MainActor
enum SafariSheet {
    static func present(_ url: URL) {
        let scene = UIApplication.shared.connectedScenes
            .compactMap { $0 as? UIWindowScene }
            .first { $0.activationState == .foregroundActive }
        guard var top = scene?.keyWindow?.rootViewController else { return }
        while let presented = top.presentedViewController, !presented.isBeingDismissed {
            top = presented
        }
        let controller = SFSafariViewController(url: url)
        controller.overrideUserInterfaceStyle = .dark
        top.present(controller, animated: true)
    }
}
