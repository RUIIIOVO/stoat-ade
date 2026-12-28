import SwiftUI
import AVFoundation

struct ScannerView: View {
    let onCode: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    @State private var permission = AVCaptureDevice.authorizationStatus(for: .video)
    @State private var unavailable = false
    @State private var complete = false

    var body: some View {
        NavigationStack {
            Group {
                if unavailable || AVCaptureDevice.default(for: .video) == nil {
                    ContentUnavailableView {
                        Label("Camera unavailable", systemImage: "camera")
                    } description: {
                        Text("Close the scanner and paste the pairing code from your computer.")
                    }
                } else if permission == .authorized {
                    ZStack {
                        Color.black.ignoresSafeArea()
                        if phase == .active, !complete {
                            CameraPreview { value in
                                guard !complete else { return }
                                complete = true
                                dismiss()
                                onCode(value)
                            } onUnavailable: {
                                unavailable = true
                            }
                        }
                        VStack(spacing: Spacing.sectionGap) {
                            RoundedRectangle(cornerRadius: 24)
                                .stroke(.white.opacity(0.9), lineWidth: 2)
                                .frame(maxWidth: 280, maxHeight: 280)
                                .aspectRatio(1, contentMode: .fit)
                            Text("Point the camera at your computer’s Stoat pairing code.")
                                .font(.subheadline)
                                .multilineTextAlignment(.center)
                                .foregroundStyle(.white)
                                .padding(Spacing.itemGap)
                                .background(.black.opacity(0.65), in: RoundedRectangle(cornerRadius: 12))
                        }
                        .padding(Spacing.sectionGap)
                    }
                } else if permission == .notDetermined {
                    ProgressView()
                } else {
                    ContentUnavailableView {
                        Label("Camera access is off", systemImage: "camera")
                    } description: {
                        Text("Allow camera access in Settings or paste a pairing code instead.")
                    } actions: {
                        Button("Open Settings") {
                            if let url = URL(string: UIApplication.openSettingsURLString) {
                                UIApplication.shared.open(url)
                            }
                        }
                    }
                }
            }
            .navigationTitle("Scan code")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }.accessibilityIdentifier("scanner.cancel")
                }
            }
            .task(id: phase) {
                guard phase == .active, AVCaptureDevice.default(for: .video) != nil else { return }
                if AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined {
                    _ = await AVCaptureDevice.requestAccess(for: .video)
                }
                permission = AVCaptureDevice.authorizationStatus(for: .video)
            }
        }
    }
}

private struct CameraPreview: UIViewRepresentable {
    var onCode: (String) -> Void
    var onUnavailable: () -> Void

    final class Preview: UIView {
        override class var layerClass: AnyClass {
            AVCaptureVideoPreviewLayer.self
        }
    }

    final class Capture: NSObject, AVCaptureMetadataOutputObjectsDelegate {
        let session = AVCaptureSession()
        private let queue = DispatchQueue(label: "stoat.scanner")
        var output: ((String) -> Void)?
        var failed: (() -> Void)?

        func start() {
            queue.async { [self] in
                let metadata = AVCaptureMetadataOutput()
                guard let device = AVCaptureDevice.default(for: .video),
                      let input = try? AVCaptureDeviceInput(device: device),
                      session.canAddInput(input), session.canAddOutput(metadata)
                else {
                    DispatchQueue.main.async { self.failed?() }
                    return
                }
                session.beginConfiguration()
                session.addInput(input)
                session.addOutput(metadata)
                metadata.setMetadataObjectsDelegate(self, queue: .main)
                guard metadata.availableMetadataObjectTypes.contains(.qr) else {
                    session.commitConfiguration()
                    DispatchQueue.main.async { self.failed?() }
                    return
                }
                metadata.metadataObjectTypes = [.qr]
                session.commitConfiguration()
                session.startRunning()
                if !session.isRunning {
                    DispatchQueue.main.async { self.failed?() }
                }
            }
        }

        func stop() {
            output = nil
            failed = nil
            queue.async { [self] in session.stopRunning() }
        }

        func metadataOutput(_ output: AVCaptureMetadataOutput,
                            didOutput objects: [AVMetadataObject],
                            from connection: AVCaptureConnection)
        {
            for object in objects {
                guard let qr = object as? AVMetadataMachineReadableCodeObject,
                      let value = qr.stringValue else { continue }
                self.output?(value)
                self.output = nil
                break
            }
        }
    }

    func makeCoordinator() -> Capture {
        Capture()
    }

    func makeUIView(context: Context) -> Preview {
        let preview = Preview()
        let layer = preview.layer as! AVCaptureVideoPreviewLayer
        layer.videoGravity = .resizeAspectFill
        layer.session = context.coordinator.session
        context.coordinator.output = onCode
        context.coordinator.failed = onUnavailable
        context.coordinator.start()
        return preview
    }

    func updateUIView(_ uiView: Preview, context: Context) {}
    static func dismantleUIView(_ uiView: Preview, coordinator: Capture) {
        coordinator.stop()
    }
}
