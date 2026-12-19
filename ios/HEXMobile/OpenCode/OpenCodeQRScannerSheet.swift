import AVFoundation
import SwiftUI
import UIKit

/// Camera QR scanner for pairing an OpenCode server (`AVCaptureMetadataOutput`, `.qr` only,
/// scans once). Only compiled into the containing app target.
struct OpenCodeQRScannerSheet: View {
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let onScan: (String) -> Void

    @State private var authorizationStatus = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var cameraAvailable = AVCaptureDevice.default(for: .video) != nil

    var body: some View {
        NavigationStack {
            ZStack {
                HexTheme.bgDeep.ignoresSafeArea()

                if !cameraAvailable {
                    unavailableView(
                        title: String(localized: "No camera available"),
                        detail: String(localized: "Use Paste pairing link instead to pair your OpenCode server."),
                        showSettings: false
                    )
                } else {
                    switch authorizationStatus {
                    case .authorized:
                        ZStack(alignment: .bottom) {
                            QRScannerCameraView { code in
                                onScan(code)
                                dismiss()
                            }
                            .ignoresSafeArea()

                            Text("Point the camera at the pairing QR code in OpenCode.")
                                .font(.subheadline)
                                .foregroundStyle(HexTheme.textBase)
                                .multilineTextAlignment(.center)
                                .padding(.horizontal, 16)
                                .padding(.vertical, 10)
                                .background(HexTheme.bgDeep.opacity(0.85), in: Capsule())
                                .padding(.horizontal, 20)
                                .padding(.bottom, 28)
                        }
                    case .notDetermined:
                        ProgressView()
                            .tint(HexTheme.textBase)
                    case .denied, .restricted:
                        unavailableView(
                            title: String(localized: "Camera access is off"),
                            detail: String(localized: "Allow camera access in iOS Settings to scan an OpenCode pairing code, or paste a pairing link instead."),
                            showSettings: true
                        )
                    @unknown default:
                        unavailableView(
                            title: String(localized: "Camera unavailable"),
                            detail: String(localized: "Use Paste pairing link instead to pair your OpenCode server."),
                            showSettings: false
                        )
                    }
                }
            }
            .navigationTitle("Scan pairing code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
        }
        .preferredColorScheme(.dark)
        .task {
            cameraAvailable = AVCaptureDevice.default(for: .video) != nil
            guard cameraAvailable else { return }
            let status = AVCaptureDevice.authorizationStatus(for: .video)
            authorizationStatus = status
            if status == .notDetermined {
                let granted = await AVCaptureDevice.requestAccess(for: .video)
                authorizationStatus = granted ? .authorized : .denied
            }
        }
    }

    private func unavailableView(title: String, detail: String, showSettings: Bool) -> some View {
        VStack(spacing: 12) {
            Text(title)
                .font(.headline)
                .foregroundStyle(HexTheme.textBase)
            Text(detail)
                .font(.subheadline)
                .foregroundStyle(HexTheme.textMuted)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            if showSettings {
                Button("Open iOS Settings") {
                    if let url = URL(string: UIApplication.openSettingsURLString) {
                        openURL(url)
                    }
                }
                .font(.body.weight(.medium))
                .foregroundStyle(HexTheme.textBase)
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(Color.white.opacity(0.11), in: Capsule())
                .buttonStyle(.plain)
                .padding(.top, 4)
            }
        }
        .padding(.horizontal, 28)
    }
}

private struct QRScannerCameraView: UIViewControllerRepresentable {
    let onScan: (String) -> Void

    func makeUIViewController(context: Context) -> QRScannerViewController {
        let controller = QRScannerViewController()
        controller.onScan = onScan
        return controller
    }

    func updateUIViewController(_ uiViewController: QRScannerViewController, context: Context) {
        uiViewController.onScan = onScan
    }
}

private nonisolated final class QRScannerCaptureController: NSObject, AVCaptureMetadataOutputObjectsDelegate, @unchecked Sendable {
    let session = AVCaptureSession()
    private let queue = DispatchQueue(label: "anomaly.hex.mobile.opencode.qr")
    private let lock = NSLock()
    private var configured = false
    private var hasScanned = false
    private var onScan: (@MainActor @Sendable (String) -> Void)?

    func setHandler(_ handler: (@MainActor @Sendable (String) -> Void)?) {
        lock.withLock { onScan = handler }
    }

    func start() {
        lock.withLock { hasScanned = false }
        queue.async { [self] in
            if !configured {
                configured = true
                session.beginConfiguration()
                if let device = AVCaptureDevice.default(for: .video),
                   let input = try? AVCaptureDeviceInput(device: device),
                   session.canAddInput(input) {
                    session.addInput(input)
                    let output = AVCaptureMetadataOutput()
                    if session.canAddOutput(output) {
                        session.addOutput(output)
                        output.setMetadataObjectsDelegate(self, queue: queue)
                        if output.availableMetadataObjectTypes.contains(.qr) {
                            output.metadataObjectTypes = [.qr]
                        }
                    }
                }
                session.commitConfiguration()
            }
            if !session.isRunning {
                session.startRunning()
            }
        }
    }

    func stop() {
        queue.async { [self] in
            if session.isRunning {
                session.stopRunning()
            }
        }
    }

    func metadataOutput(
        _ output: AVCaptureMetadataOutput,
        didOutput metadataObjects: [AVMetadataObject],
        from connection: AVCaptureConnection
    ) {
        guard let readable = metadataObjects.first as? AVMetadataMachineReadableCodeObject,
              readable.type == .qr,
              let value = readable.stringValue,
              !value.isEmpty else {
            return
        }
        let handler: (@MainActor @Sendable (String) -> Void)? = lock.withLock {
            guard !hasScanned else { return nil }
            hasScanned = true
            return onScan
        }
        guard let handler else { return }
        if session.isRunning {
            session.stopRunning()
        }
        Task { @MainActor in
            handler(value)
        }
    }
}

private final class QRScannerViewController: UIViewController {
    var onScan: ((String) -> Void)? {
        didSet {
            capture.setHandler(onScan.map { callback in
                { @MainActor value in callback(value) }
            })
        }
    }

    private let capture = QRScannerCaptureController()
    private var previewLayer: AVCaptureVideoPreviewLayer?

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black

        let layer = AVCaptureVideoPreviewLayer(session: capture.session)
        layer.videoGravity = .resizeAspectFill
        layer.frame = view.bounds
        view.layer.addSublayer(layer)
        previewLayer = layer
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        previewLayer?.frame = view.bounds
    }

    override func viewWillAppear(_ animated: Bool) {
        super.viewWillAppear(animated)
        capture.start()
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        capture.stop()
    }
}