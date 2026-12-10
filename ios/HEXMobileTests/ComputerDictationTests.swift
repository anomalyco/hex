import Foundation
import XCTest
@testable import HEX

final class ComputerDictationTests: XCTestCase {
    private var suiteName = ""
    private var defaults: UserDefaults!
    private let computer = PairedComputer(url: "http://100.101.1.2:47831", token: "hexp_" + String(repeating: "a", count: 64))

    override func setUp() async throws {
        suiteName = "hex.tests.computer.\(UUID().uuidString)"
        defaults = UserDefaults(suiteName: suiteName)!
    }

    override func tearDown() async throws {
        defaults.removePersistentDomain(forName: suiteName)
    }

    /// A computer that answers every request with `answer`, keeping what was sent.
    private final class FakeComputer: ComputerTransport, @unchecked Sendable {
        let answer: @Sendable (URLRequest) throws -> (Int, Data)
        private let lock = NSLock()
        private var requests: [URLRequest] = []

        init(_ answer: @escaping @Sendable (URLRequest) throws -> (Int, Data)) { self.answer = answer }

        var sent: [URLRequest] { lock.withLock { requests } }

        func send(_ request: URLRequest) async throws -> (status: Int, body: Data) {
            lock.withLock { requests.append(request) }
            let (status, body) = try answer(request)
            return (status, body)
        }
    }

    private func wavFile(seconds: Double) throws -> URL {
        let samples = Int(seconds * 16_000)
        var data = Data("RIFF".utf8)
        func le32(_ value: Int) { withUnsafeBytes(of: UInt32(value).littleEndian) { data.append(contentsOf: $0) } }
        func le16(_ value: Int) { withUnsafeBytes(of: UInt16(value).littleEndian) { data.append(contentsOf: $0) } }
        le32(36 + samples * 2); data.append(contentsOf: Data("WAVEfmt ".utf8)); le32(16); le16(1); le16(1)
        le32(16_000); le32(32_000); le16(2); le16(16); data.append(contentsOf: Data("data".utf8)); le32(samples * 2)
        data.append(Data(count: samples * 2))
        let url = FileManager.default.temporaryDirectory.appendingPathComponent("computer-\(UUID().uuidString).wav")
        try data.write(to: url)
        addTeardownBlock { try? FileManager.default.removeItem(at: url) }
        return url
    }

    func testHttpGoesOnlyToATailnetOrPrivateAddressWrittenAsNumbers() {
        for allowed in ["http://100.101.1.2:47831", "http://192.168.1.20:47831", "http://10.0.0.5:47831/",
                        "http://172.16.4.4:47831", "http://[fd7a:115c:a1e0::9]:47831", "https://mac.tail1234.ts.net"] {
            XCTAssertNil(ComputerAddress.problem(allowed), allowed)
        }
        for unencrypted in ["http://8.8.8.8:47831", "http://mac.local:47831", "http://100.128.0.1:47831",
                            "http://172.32.0.1:47831", "http://[2001:db8::1]:47831", "http://127.0.0.1:47831"] {
            XCTAssertEqual(ComputerAddress.problem(unencrypted), .unencrypted, unencrypted)
        }
        for wrong in ["", "ftp://100.101.1.2", "https://mac.local/hex", "https://me@mac.local", "https://mac.local/?a=1"] {
            XCTAssertEqual(ComputerAddress.problem(wrong), .notAnAddress, wrong)
        }
    }

    func testTheDesktopsPairingLinkReadsBack() {
        // Exactly what desktop Hex's `hex phones pair` QR code holds (src/phones.rs, pairing_link).
        let offer = PairingOffer(link: "hex-pair://v1?url=http%3A%2F%2F%5Bfd7a%3A%3A9%5D%3A47831&code=ABCDE-FGHJK")
        XCTAssertEqual(offer, PairingOffer(url: "http://[fd7a::9]:47831", code: "ABCDE-FGHJK"))
        XCTAssertEqual(offer.flatMap { PairingOffer(link: $0.link) }, offer)
        XCTAssertNil(PairingOffer(link: "hex-pair://v2?url=http%3A%2F%2F10.0.0.1%3A47831&code=A"))
        XCTAssertNil(PairingOffer(link: "hex-pair://v1?url=http%3A%2F%2F8.8.8.8%3A47831&code=A"))
        XCTAssertNil(PairingOffer(link: "hex-pair://v1?url=http%3A%2F%2F10.0.0.1%3A47831"))
    }

    func testPairingTradesTheCodeForThisPhonesToken() async throws {
        let fake = FakeComputer { _ in (200, Data(#"{"token":"hexp_abc","id":"a1b2c3d4","name":"iPhone","apiVersion":"2"}"#.utf8)) }
        let paired = await ComputerClient(transport: fake).pair(PairingOffer(url: "http://100.101.1.2:47831/", code: "ABCDE-FGHJK"), name: "iPhone")
        XCTAssertEqual(paired, .paired(PairedComputer(url: "http://100.101.1.2:47831", token: "hexp_abc")))
        XCTAssertEqual(fake.sent.first?.url?.absoluteString, "http://100.101.1.2:47831/pair")
        let body = try XCTUnwrap(fake.sent.first?.httpBody)
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: body) as? [String: String])
        XCTAssertEqual(json, ["code": "ABCDE-FGHJK", "name": "iPhone"])
        let wrong = FakeComputer { _ in (403, Data(#"{"code":"pairing-code-wrong"}"#.utf8)) }
        let wrongResult = await ComputerClient(transport: wrong).pair(PairingOffer(url: computer.url, code: "x"), name: "P")
        XCTAssertEqual(wrongResult, .wrongCode)
        let none = FakeComputer { _ in (403, Data(#"{"code":"pairing-not-started"}"#.utf8)) }
        let noneResult = await ComputerClient(transport: none).pair(PairingOffer(url: computer.url, code: "x"), name: "P")
        XCTAssertEqual(noneResult, .noCode)
        let down = FakeComputer { _ in throw URLError(.timedOut) }
        let downResult = await ComputerClient(transport: down).pair(PairingOffer(url: computer.url, code: "x"), name: "P")
        XCTAssertEqual(downResult, .unreachable)
    }

    func testARecordingGoesAsOneWavWithThePhonesToken() async throws {
        let settings = ComputerDictationSettings(defaults: defaults)
        settings.isEnabled = true
        settings.save(computer)
        let fake = FakeComputer { _ in (200, Data(#"{"transcript":"hello there","durationMs":1000}"#.utf8)) }
        let url = try wavFile(seconds: 1)
        let text = try await ComputerDictation.transcribe(url, settings: settings, client: ComputerClient(transport: fake))
        XCTAssertEqual(text, "hello there")
        let request = try XCTUnwrap(fake.sent.first)
        XCTAssertEqual(request.url?.absoluteString, "http://100.101.1.2:47831/transcriptions")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer \(computer.token)")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Content-Type"), "audio/wav")
        XCTAssertEqual(request.httpBody, try Data(contentsOf: url))
    }

    func testAComputerThatCantAnswerLeavesItToTheIPhone() async throws {
        let settings = ComputerDictationSettings(defaults: defaults)
        settings.isEnabled = true
        settings.save(computer)
        let url = try wavFile(seconds: 1)
        for status in [503, 0, 401] {
            let fake = FakeComputer { _ in
                if status == 0 { throw URLError(.cannotConnectToHost) }
                return (status, Data(#"{"code":"computer-busy"}"#.utf8))
            }
            let text = try await ComputerDictation.transcribe(url, settings: settings, client: ComputerClient(transport: fake))
            XCTAssertNil(text, "nil hands the recording to the iPhone's own engines")
        }
        // Longer than the computer takes in one clip: transcribed here.
        let long = try wavFile(seconds: 31)
        let never = FakeComputer { _ in (200, Data(#"{"transcript":"never"}"#.utf8)) }
        let longText = try await ComputerDictation.transcribe(long, settings: settings, client: ComputerClient(transport: never))
        XCTAssertNil(longText)
        XCTAssertTrue(never.sent.isEmpty)
    }

    func testUseOnlyMyComputerFailsInsteadAndLoadsNoModel() async throws {
        let settings = ComputerDictationSettings(defaults: defaults)
        settings.isEnabled = true
        settings.onlyComputer = true
        XCTAssertFalse(settings.skipsLocalModel, "with nothing paired the keyboard still loads its model")
        settings.save(computer)
        XCTAssertTrue(settings.skipsLocalModel)
        let url = try wavFile(seconds: 1)
        do {
            _ = try await ComputerDictation.transcribe(url, settings: settings, client: ComputerClient(transport: FakeComputer { _ in throw URLError(.timedOut) }))
            XCTFail("Use only my computer must not fall back")
        } catch let error as ComputerDictationError {
            XCTAssertEqual(error, .unreachable)
        }
        do {
            _ = try await ComputerDictation.transcribe(url, settings: settings, client: ComputerClient(transport: FakeComputer { _ in (401, Data()) }))
            XCTFail("a revoked iPhone must say so")
        } catch let error as ComputerDictationError {
            XCTAssertEqual(error, .unpaired)
        }
    }

    func testWithTheLabOffNothingLeavesTheIPhone() async throws {
        let settings = ComputerDictationSettings(defaults: defaults)
        settings.save(computer)
        settings.onlyComputer = true
        let fake = FakeComputer { _ in (200, Data(#"{"transcript":"never"}"#.utf8)) }
        let text = try await ComputerDictation.transcribe(try wavFile(seconds: 1), settings: settings, client: ComputerClient(transport: fake))
        XCTAssertNil(text)
        XCTAssertTrue(fake.sent.isEmpty)
        XCTAssertFalse(settings.skipsLocalModel)
        settings.isEnabled = true
        settings.forget()
        XCTAssertNil(settings.activeComputer)
    }
}
