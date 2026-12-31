import SwiftUI
import AVFoundation

struct ScannerView: View {
    let onCode: (String) -> Void
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase
    private enum Camera { case checking, ready, denied, unavailable, closed }
    @State private var camera = Camera.checking

    var body: some View {
        NavigationStack {
            Group {
                switch camera {
                case .unavailable:
                    ContentUnavailableView {
                        Label("Camera unavailable", systemImage: "camera")
                    } description: {
                        Text("Go back and choose Photos or Paste.")
                    }
                case .ready:
                    ZStack {
                        Color.black.ignoresSafeArea()
                        if phase == .active {
                            CameraPreview { value in
                                guard camera == .ready else { return }
                                camera = .closed
                                onCode(value)
                                dismiss()
                            } onUnavailable: {
                                if camera == .ready { camera = .unavailable }
                            }
                        }
                        VStack(spacing: Spacing.sectionGap) {
                            RoundedRectangle(cornerRadius: 24)
                                .stroke(.white.opacity(0.9), lineWidth: 2)
                                .frame(maxWidth: 280, maxHeight: 280)
                                .aspectRatio(1, contentMode: .fit)
                            Text("Scan the code on your computer.")
                                .font(.subheadline)
                                .multilineTextAlignment(.center)
                                .foregroundStyle(.white)
                                .padding(Spacing.itemGap)
                                .background(.black.opacity(0.65), in: RoundedRectangle(cornerRadius: 12))
                        }
                        .padding(Spacing.sectionGap)
                    }
                case .checking:
                    ProgressView()
                case .closed:
                    Color.black.ignoresSafeArea()
                case .denied:
                    ContentUnavailableView {
                        Label("Camera access is off", systemImage: "camera")
                    } description: {
                        Text("Allow camera access or go back to paste the code.")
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
                    Button("Cancel") {
                        camera = .closed
                        dismiss()
                    }.accessibilityIdentifier("scanner.cancel")
                }
            }
            .task(id: phase) {
                guard phase == .active, camera != .closed else { return }
                guard AVCaptureDevice.default(for: .video) != nil else {
                    camera = .unavailable
                    return
                }
                if AVCaptureDevice.authorizationStatus(for: .video) == .notDetermined {
                    _ = await AVCaptureDevice.requestAccess(for: .video)
                }
                guard !Task.isCancelled, camera != .closed else { return }
                camera = AVCaptureDevice.authorizationStatus(for: .video) == .authorized ? .ready : .denied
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
        private static let queue = DispatchQueue(label: "stoat.scanner", qos: .userInitiated)
        var output: ((String) -> Void)?
        var failed: (() -> Void)?

        func start() {
            Self.queue.async { [self] in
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
            Self.queue.async { [self] in session.stopRunning() }
        }

        func metadataOutput(_ output: AVCaptureMetadataOutput,
                            didOutput objects: [AVMetadataObject],
                            from connection: AVCaptureConnection)
        {
            guard objects.count == 1, let qr = objects.first as? AVMetadataMachineReadableCodeObject,
                  let value = qr.stringValue, let deliver = self.output else { return }
            self.output = nil
            failed = nil
            deliver(value)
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
