import CoreImage
import PhotosUI
import SwiftUI
import Vision

struct PairingInput: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var image: PhotosPickerItem?
    @State private var expanded = false
    @State private var source: Source?
    @State private var submittedCode: String?

    let reserveRelaySpace: Bool

    private enum Source { case camera, clipboard, photos }
    private var state: MobileState { store.state }

    var body: some View {
        VStack(spacing: Spacing.itemGap) {
            Button { source = .camera } label: {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon("scan-qr")
                    Text(state.t("扫码配对", "Scan QR code"))
                }
            }
            .buttonStyle(PrimaryButton(large: true))
            .accessibilityIdentifier("pair.scan")

            ViewThatFits(in: .horizontal) {
                HStack(spacing: Spacing.itemGap) { alternatives }
                VStack(spacing: Spacing.controlGap) { alternatives }
            }

            // On a tall phone keep the scan button still when revealing the relay row.
            VStack(spacing: Spacing.controlGap) {
                Button { expanded.toggle() } label: {
                    HStack(spacing: Spacing.detailGap) {
                        Text(state.t("自定义中继", "Custom relay")).font(StoatType.detail)
                        DisclosureArrow(expanded: expanded, size: 16)
                    }
                    .frame(minHeight: Spacing.hit)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .foregroundStyle(expanded ? Ink.accent : Ink.muted)
                .accessibilityValue(expanded ? state.t("已展开", "Expanded") : state.t("已折叠", "Collapsed"))
                .accessibilityIdentifier("relay.advanced")
                if expanded {
                    RelayControl().transition(StoatMotion.entrance(reduced: reduceMotion))
                }
            }
            .frame(minHeight: reserveRelaySpace ? 2 * Spacing.hit + Spacing.controlGap : nil, alignment: .top)
            .animation(reduceMotion ? nil : StoatMotion.reveal, value: expanded)
        }
        .disabled(image != nil || state.busy)
        .photosPicker(isPresented: presenting(.photos), selection: $image, matching: .images)
        .fullScreenCover(isPresented: presenting(.camera), onDismiss: submit) {
            ScannerView { submittedCode = $0 }
        }
        .sheet(isPresented: presenting(.clipboard), onDismiss: submit) {
            ManualPair { submittedCode = $0 }
                .foregroundStyle(Ink.text)
                .tint(Ink.accent)
                .multilineTextAlignment(.leading)
                .presentationBackground(Ink.surface)
                .presentationCornerRadius(20)
                .presentationDetents([.height(280), .large])
        }
        .task(id: image) { await importImage() }
    }

    @ViewBuilder private var alternatives: some View {
        Button { source = .photos } label: {
            HStack(spacing: Spacing.controlGap) {
                if image != nil {
                    ProgressView().controlSize(.small)
                } else {
                    Image(systemName: "photo").font(.system(size: 16)).accessibilityHidden(true)
                }
                Text(state.t("相册", "Photos"))
            }
        }
        .accessibilityLabel(state.t("从相册识别配对码", "Read pairing code from Photos"))
        .accessibilityIdentifier("pair.image")
        .buttonStyle(PairingOptionStyle())
        Button { source = .clipboard } label: {
            HStack(spacing: Spacing.controlGap) {
                StoatIcon("clipboard", size: 18)
                Text(state.t("粘贴", "Paste"))
            }
        }
        .accessibilityLabel(state.t("粘贴配对码", "Paste pairing code"))
        .accessibilityIdentifier("pair.manual")
        .buttonStyle(PairingOptionStyle())
    }

    private func presenting(_ route: Source) -> Binding<Bool> {
        Binding(get: { source == route }, set: { if !$0 && source == route { source = nil } })
    }

    // Wait for the native presentation to close before showing any bridge error.
    private func submit() {
        guard let code = submittedCode else { return }
        submittedCode = nil
        store.pair(code)
    }

    private func importImage() async {
        guard let item = image else { return }
        let data = try? await item.loadTransferable(type: Data.self)
        guard !Task.isCancelled else { return }
        let code = await Self.decode(data)
        guard !Task.isCancelled, item == image else { return }
        image = nil
        if let code {
            store.pair(code)
        } else {
            store.failure = state.t("请选择只含一个清晰配对码的图片。",
                                    "Choose a clear photo with one Stoat pairing code.")
        }
    }

    nonisolated private static func decode(_ data: Data?) async -> String? {
        guard !Task.isCancelled else { return nil }
        return ConnectComputer.readQR(data)
    }
}

private struct PairingOptionStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(StoatType.action)
            .foregroundStyle(configuration.isPressed ? Ink.accent : Ink.text)
            .padding(.horizontal, Spacing.itemGap)
            .padding(.vertical, Spacing.controlGap)
            .frame(maxWidth: .infinity, minHeight: Spacing.menuRow)
            .background(configuration.isPressed ? Ink.selected : Ink.panel, in: .rect(cornerRadius: 12))
            .contentShape(Rectangle())
    }
}

extension ConnectComputer {
    nonisolated static func readQR(_ data: Data?) -> String? {
        guard let data, let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceThumbnailMaxPixelSize: 2048,
                  kCGImageSourceCreateThumbnailWithTransform: true,
              ] as CFDictionary) else { return nil }
        guard !Task.isCancelled else { return nil }
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        try? VNImageRequestHandler(cgImage: image).perform([request])
        guard !Task.isCancelled else { return nil }
        let result: String?
        if let observations = request.results, !observations.isEmpty {
            guard observations.count == 1 else { return nil }
            result = observations.first?.payloadStringValue
        } else {
            // Vision's hardware path can be unavailable on the simulator.
            // A software detector also handles older low-contrast captures.
            let context = CIContext(options: [.useSoftwareRenderer: true])
            let scanner = CIDetector(ofType: CIDetectorTypeQRCode, context: context,
                                     options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
            let observations = scanner?.features(in: CIImage(cgImage: image)) ?? []
            guard observations.count == 1 else { return nil }
            result = (observations.first as? CIQRCodeFeature)?.messageString
        }
        guard let value = result, MobileStore.validCode(value) else { return nil }
        return value
    }
}

private struct ManualPair: View {
    @Environment(\.dynamicTypeSize) private var typeSize
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    @FocusState private var focused: Bool
    let onCode: (String) -> Void
    private var state: MobileState {
        store.state
    }

    private var clean: String {
        code.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        let value = clean
        let valid = MobileStore.validCode(value)
        let layout = typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: Spacing.controlGap))
            : AnyLayout(HStackLayout(spacing: Spacing.controlGap))
        ScrollView {
            SheetHeading(title: state.t("粘贴配对码", "Paste pairing code"))
            VStack(alignment: .leading, spacing: Spacing.blockGap) {
                Text(state.t("从电脑复制配对码，切勿转发。",
                             "Copy the code from your computer. Keep it private."))
                    .font(StoatType.detail).foregroundStyle(Ink.muted)
                layout {
                    SecureField("stoat://pair/v1/…", text: $code)
                        .accessibilityLabel(state.t("配对码", "Pairing code"))
                        .keyboardType(.URL).focused($focused).stoatField()
                        .privacySensitive().accessibilityIdentifier("pair.code")
                        .submitLabel(.go).onSubmit(submit)
                    PasteButton(payloadType: String.self) { values in
                        if let text = values.first {
                            code = text; focused = false
                        }
                    }
                    .labelStyle(.titleOnly)
                    .controlSize(.large)
                    .frame(minHeight: Spacing.hit)
                    .accessibilityIdentifier("pair.paste")
                }
                if !value.isEmpty, !valid {
                    Text(state.t("请粘贴完整的配对码。", "Paste the entire pairing code."))
                        .font(StoatType.caption).foregroundStyle(Ink.error)
                }
                Button(state.t("连接", "Connect"), action: submit)
                    .buttonStyle(PrimaryButton(large: true))
                    .disabled(!valid || state.busy || store.connectionPending)
                    .accessibilityIdentifier("pair.submit")
            }.padding(.horizontal, Spacing.dialogInset).padding(.bottom, Spacing.dialogInset)
        }
        .scrollBounceBehavior(.basedOnSize)
        .onAppear { focused = true }
    }

    private func submit() {
        let input = clean
        guard !state.busy, !store.connectionPending, MobileStore.validCode(input) else { return }
        code = ""
        onCode(input)
        dismiss()
    }
}
