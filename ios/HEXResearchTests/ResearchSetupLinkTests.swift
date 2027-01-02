import XCTest
@testable import HEXResearch

final class ResearchSetupLinkTests: XCTestCase {
    private let endpoint = "https://receiver.example/v1/drops/keyboard.touch"
    private let token = "test-only-token-abcd"

    private func link(endpoint: String? = nil, token: String? = nil, label: String? = nil) -> URL {
        var parts = URLComponents(string: "hexresearch://configure")!
        parts.queryItems = [
            URLQueryItem(name: "endpoint", value: endpoint ?? self.endpoint),
            URLQueryItem(name: "token", value: token ?? self.token),
        ]
        if let label { parts.queryItems!.append(URLQueryItem(name: "label", value: label)) }
        return parts.url!
    }

    func testValidLinkAndMaskedConfirmationValues() throws {
        let config = try ResearchSetupLink.parse(link(label: "anomaly-dev")).get()
        XCTAssertEqual(config.endpoint.absoluteString, endpoint)
        XCTAssertEqual(config.token, token)
        XCTAssertEqual(config.label, "anomaly-dev")
        XCTAssertEqual(config.maskedToken, "••••abcd")
        XCTAssertNil(try ResearchSetupLink.parse(link()).get().label)
    }

    func testTokenTrimAndPrintableASCIIBoundaries() throws {
        let printable = String((33...126).map { Character(UnicodeScalar($0)!) })
        XCTAssertEqual(try ResearchSetupLink.parse(link(token: " \n" + printable + "\t ")).get().token, printable)
        for count in [16, 256] {
            XCTAssertNoThrow(try ResearchSetupLink.parse(link(token: String(repeating: "a", count: count))).get())
        }
        for value in ["", " \n ", String(repeating: "a", count: 15),
                      String(repeating: "a", count: 257), "test only token abcd",
                      "test-only\ttoken-abcd", "test-only\ntoken-abcd",
                      "test-only\u{7f}token-abcd", "test-only\u{0}token-abcd", "test-only-token-éabc"] {
            XCTAssertThrowsError(try ResearchSetupLink.parse(link(token: value)).get())
        }
    }

    func testEndpointUsesExactTransportValidation() {
        for value in [
            "http://receiver.example/v1/drops/keyboard.touch",
            "https:///v1/drops/keyboard.touch",
            "https://receiver.example",
            "https://receiver.example/v1/drops/keyboard.touch/",
            "https://receiver.example/v1/drops/%6beyboard.touch",
            "https://receiver.example/redirect",
            "https://receiver.example/v1/drops/keyboard.touch?redirect=https://other.example",
            "https://receiver.example/v1/drops/keyboard.touch?",
            "https://receiver.example/v1/drops/keyboard.touch#fragment",
            "https://receiver.example/v1/drops/keyboard.touch#",
            "https://user:password@receiver.example/v1/drops/keyboard.touch",
            "https://@receiver.example/v1/drops/keyboard.touch",
        ] {
            XCTAssertThrowsError(try ResearchTransport.endpoint(value))
            XCTAssertThrowsError(try ResearchSetupLink.parse(link(endpoint: value)).get())
        }
    }

    func testWrongSchemeAuthorityPathAndAmbiguousQueriesAreRejected() {
        let valid = link().absoluteString
        for value in [
            valid.replacingOccurrences(of: "hexresearch:", with: "https:"),
            valid.replacingOccurrences(of: "configure?", with: "other?"),
            valid.replacingOccurrences(of: "configure?", with: "configure/path?"),
            valid.replacingOccurrences(of: "configure?", with: "configure/?"),
            valid.replacingOccurrences(of: "configure?", with: "user@configure?"),
            valid.replacingOccurrences(of: "configure?", with: "configure:123?"),
            valid + "#fragment", valid + "&token=another-test-token",
            valid + "&endpoint=https://other.example/v1/drops/keyboard.touch",
            valid + "&label=a&label=b", valid + "&redirect=https://other.example",
            valid + "&label", "hexresearch://configure", "hexresearch://configure?token=abcdefgh12345678",
            "hexresearch://configure?endpoint=https://receiver.example/v1/drops/keyboard.touch",
        ] {
            XCTAssertThrowsError(try ResearchSetupLink.parse(URL(string: value)!).get())
        }
    }

    func testLabelIsShortASCIIIdentifier() {
        for value in ["anomaly-dev", "A1._-", String(repeating: "x", count: 32)] {
            XCTAssertNoThrow(try ResearchSetupLink.parse(link(label: value)).get())
        }
        for value in ["", "two words", "é", "host/path", "a\nb", String(repeating: "x", count: 33)] {
            XCTAssertThrowsError(try ResearchSetupLink.parse(link(label: value)).get())
        }
    }

    @MainActor
    func testOpeningAndCancelNeverWriteAndOnlyConfirmedSnapshotSaves() throws {
        var saved: [ResearchSetupLink.Config] = []
        let setup = ResearchSetupConfirmation { saved.append($0) }
        XCTAssertFalse(setup.confirm(UUID()))
        setup.open(link())
        let first = try XCTUnwrap(setup.pending)
        XCTAssertTrue(saved.isEmpty)
        setup.open(link(endpoint: "https://other.example/v1/drops/keyboard.touch"))
        XCTAssertEqual(setup.pending, first, "A second URL cannot swap the displayed destination.")
        XCTAssertFalse(setup.confirm(UUID()))
        XCTAssertTrue(saved.isEmpty)
        setup.cancel()
        XCTAssertFalse(setup.confirm(first.id))
        XCTAssertTrue(saved.isEmpty)

        setup.open(link())
        let approved = try XCTUnwrap(setup.pending)
        XCTAssertTrue(setup.confirm(approved.id))
        XCTAssertEqual(saved, [approved])
        XCTAssertNil(setup.pending)
        XCTAssertFalse(setup.confirm(approved.id), "Confirmation cannot replay a save.")
    }

    @MainActor
    func testInvalidLinksDoNotWriteAndErrorsNeverEchoSecrets() {
        var writes = 0
        let setup = ResearchSetupConfirmation { _ in writes += 1 }
        setup.open(link(endpoint: "http://receiver.example/redirect"))
        XCTAssertNil(setup.pending)
        XCTAssertNotNil(setup.error)
        XCTAssertFalse(setup.error?.contains(token) ?? true)
        XCTAssertFalse(setup.confirm(UUID()))
        XCTAssertEqual(writes, 0)
    }

    @MainActor
    func testFailedKeychainSaveRetainsConfirmationForExplicitRetry() throws {
        var attempts = 0
        let setup = ResearchSetupConfirmation { _ in
            attempts += 1
            if attempts == 1 { throw ResearchKeychain.Failure.unavailable }
        }
        setup.open(link())
        let config = try XCTUnwrap(setup.pending)
        XCTAssertFalse(setup.confirm(config.id))
        XCTAssertEqual(setup.pending, config)
        XCTAssertNotNil(setup.error)
        XCTAssertEqual(attempts, 1)
        XCTAssertTrue(setup.confirm(config.id))
        XCTAssertEqual(attempts, 2)
        XCTAssertNil(setup.pending)
        XCTAssertNil(setup.error)
    }

    func testRedirectNeverForwardsCredentials() {
        let session = URLSession(configuration: .ephemeral)
        defer { session.invalidateAndCancel() }
        let task = session.dataTask(with: URL(string: endpoint)!)
        let response = HTTPURLResponse(url: URL(string: endpoint)!, statusCode: 307,
                                       httpVersion: nil, headerFields: ["Location": "https://other.example"])!
        var request = URLRequest(url: URL(string: "https://other.example")!)
        request.setValue("Bearer " + token, forHTTPHeaderField: "Authorization")
        ResearchTransport().urlSession(session, task: task, willPerformHTTPRedirection: response,
                                       newRequest: request) { redirected in
            XCTAssertNil(redirected)
        }
    }
}