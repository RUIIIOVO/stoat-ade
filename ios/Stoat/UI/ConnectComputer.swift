import CoreImage
import PhotosUI
import SwiftUI
import Vision

struct ConnectComputer: View {
    @EnvironmentObject private var store: MobileStore
    @Binding var sheet: WorkspaceSheet?
    @Binding var scanning: Bool
    let settings: () -> Void
    @State private var confirmForget = false
    @State private var image: PhotosPickerItem?
    @State private var readingImage = false

    private var state: MobileState {
        store.state
    }

    private var title: String {
        switch state.connection {
        case "pairing": state.t("在电脑上确认配对", "Confirm on your computer")
        case "connecting": state.t("正在连接电脑", "Connecting to your computer")
        case "relay_confirmation": state.t("确认连接方式", "Confirm connection")
        case "offline": state.t("电脑已断开", "Computer disconnected")
        case "revoked": state.t("设备授权已撤销", "Device access revoked")
        default: state.t("连接电脑", "Connect to your computer")
        }
    }

    private var detail: String {
        switch state.connection {
        case "pairing":
            state.t("请核对两端显示的验证码。只有完全一致时，才在电脑上允许配对。",
                    "Compare the codes on both devices. Approve the request on your computer only if they match.")
        case "connecting", "offline":
            state.computer.isEmpty ? state
                .t("请确认电脑上的 Stoat 正在运行。", "Make sure Stoat is running on your computer.") : state.computer
        case "relay_confirmation":
            state.relayTarget.isEmpty ?
                state.t("Stoat 跨网连接优先直连。中继只能转发加密数据，无法读取对话和文件内容，但可见 IP 地址和流量大小。", "Stoat Connect prefers direct connections. Relays can see IP addresses and traffic volume, but cannot read chats or files.") :
                state.t("请核对电脑指定的中继地址，并填写本机令牌。", "Verify the relay URL and enter the token for this phone.")
        case "revoked":
            state.t("要继续访问会话，请在电脑上生成新的配对码。",
                    "Generate a new pairing code on your computer to access your sessions again.")
        default:
            state.t("在电脑上打开 Stoat 的「设置」。\n开启「允许手机连接」，点击「显示配对码」。",
                    "In Stoat on your computer, open Settings, enable mobile access and click Show code.")
        }
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon("stoat", size: 28)
                    Text("Stoat").stoatFont(18, .semibold)
                }.padding(.leading, Spacing.controlGap)
                Spacer()
                ActionIcon("settings", state.t("设置", "Settings"), "workspace.settings", action: settings)
            }.padding(.horizontal, Spacing.itemGap).frame(minHeight: Spacing.bar)

            GeometryReader { viewport in
                ScrollView {
                    VStack(spacing: 0) {
                        Spacer(minLength: Spacing.turnGap)
                        ZStack {
                            RoundedRectangle(cornerRadius: 24).fill(Ink.selected).frame(width: 88, height: 88)
                            if state.connection == "connecting" {
                                ProgressView().controlSize(.large).tint(Ink.accent)
                            } else {
                                StoatIcon(state.connection == "offline" ? "cloud-off" : "monitor-smartphone", size: 44)
                                    .foregroundStyle(Ink.accent)
                            }
                        }
                        Text(title).stoatFont(24, .semibold).padding(.top, Spacing.sectionGap)
                        Text(detail).stoatFont(16).foregroundStyle(Ink.muted)
                            .lineSpacing(Spacing.detailGap).fixedSize(horizontal: false, vertical: true).padding(.top, Spacing.itemGap)
                        if state.connection == "pairing" {
                            if state.verification.isEmpty {
                                ProgressView().padding(.top, Spacing.sectionGap)
                            } else {
                                Text(state.verification)
                                    .font(.custom("JetBrainsMono-Regular", size: 28, relativeTo: .title))
                                    .tracking(2).lineLimit(1).minimumScaleFactor(0.65)
                                    .padding(.horizontal, Spacing.dialogInset).padding(.vertical, Spacing.itemGap)
                                    .background(Ink.panel, in: .rect(cornerRadius: 12))
                                    .padding(.top, Spacing.sectionGap)
                                    .accessibilityIdentifier("pair.verification")
                            }
                        }
                        Spacer(minLength: 44)
                        actions
                    }
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, Spacing.sectionGap).padding(.bottom, Spacing.dialogInset)
                    .frame(maxWidth: 440)
                    .frame(maxWidth: .infinity, minHeight: viewport.size.height)
                }.scrollBounceBehavior(.basedOnSize)
            }
        }
        .task(id: image) {
            guard let image else { return }
            readingImage = true
            defer { readingImage = false; self.image = nil }
            let data = try? await image.loadTransferable(type: Data.self)
            let code = await Task.detached(priority: .userInitiated) { Self.readQR(data) }.value
            guard !Task.isCancelled else { return }
            if let code {
                store.pair(code)
            } else {
                store.failure = state.t(
                    "请选取只包含一个 Stoat 配对码的清晰图片。",
                    "Choose a clear image containing one Stoat pairing code."
                )
            }
        }
        .alert(state.t("移除这台电脑？", "Forget this computer?"), isPresented: $confirmForget) {
            Button(state.t("移除", "Forget"), role: .destructive) { store.call("forget") }
            Button(state.t("取消", "Cancel"), role: .cancel) {}
        } message: { Text(state.t("下次连接时需要重新配对。", "You’ll need to pair again to reconnect.")) }
    }

    @ViewBuilder private var actions: some View {
        switch state.connection {
        case "relay_confirmation":
            RelayConfirmation()
        case "connecting", "pairing":
            Button(state.t("取消", "Cancel")) {
                store.call(state.connection == "pairing" ? "forget" : "disconnect")
            }.frame(minHeight: Spacing.hit).accessibilityIdentifier("pair.cancel")
        case "offline":
            Button(state.t("重新连接", "Reconnect")) { store.call("reconnect") }
                .buttonStyle(PrimaryButton(large: true))
                .accessibilityIdentifier("connection.reconnect")
            Button(state.t("移除电脑", "Forget computer")) { confirmForget = true }
                .padding(.top, Spacing.controlGap).frame(minHeight: 52).accessibilityIdentifier("connection.forget")
        default:
            Button { scanning = true } label: {
                HStack(spacing: Spacing.controlGap) {
                    StoatIcon("scan-qr", size: 20)
                    Text(state.t("扫描配对码", "Scan pairing code"))
                }
            }
            .buttonStyle(PrimaryButton(large: true))
            .accessibilityIdentifier("pair.scan")
            .disabled(readingImage || state.busy)
            HStack(spacing: Spacing.controlGap) {
                PhotosPicker(selection: $image, matching: .images) {
                    if readingImage {
                        ProgressView()
                    } else {
                        Text(state.t("从图片识别", "Open QR image"))
                            .frame(maxWidth: .infinity, minHeight: Spacing.hit).contentShape(Rectangle())
                    }
                }
                .accessibilityIdentifier("pair.image")
                Button { sheet = .pasteCode } label: {
                    Text(state.t("粘贴配对码", "Paste pairing code"))
                        .frame(maxWidth: .infinity, minHeight: Spacing.hit)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("pair.manual")
            }
            .disabled(readingImage || state.busy)
            .stoatFont(15, .medium)
            .padding(.top, Spacing.controlGap)
            RelayControl().disabled(readingImage)
        }
    }

    nonisolated static func readQR(_ data: Data?) -> String? {
        guard let data, let source = CGImageSourceCreateWithData(data as CFData, nil),
              let image = CGImageSourceCreateThumbnailAtIndex(source, 0, [
                  kCGImageSourceCreateThumbnailFromImageAlways: true,
                  kCGImageSourceThumbnailMaxPixelSize: 2048,
                  kCGImageSourceCreateThumbnailWithTransform: true,
              ] as CFDictionary) else { return nil }
        let request = VNDetectBarcodesRequest()
        request.symbologies = [.qr]
        try? VNImageRequestHandler(cgImage: image).perform([request])
        let results: [String]
        if let observations = request.results, !observations.isEmpty {
            guard observations.count == 1 else { return nil }
            results = observations.compactMap(\.payloadStringValue)
        } else {
            // Vision's hardware path can be unavailable on the simulator.
            // A software detector also handles older low-contrast captures.
            let context = CIContext(options: [.useSoftwareRenderer: true])
            let scanner = CIDetector(ofType: CIDetectorTypeQRCode, context: context,
                                     options: [CIDetectorAccuracy: CIDetectorAccuracyHigh])
            let observations = scanner?.features(in: CIImage(cgImage: image)) ?? []
            guard observations.count == 1 else { return nil }
            results = observations.compactMap { ($0 as? CIQRCodeFeature)?.messageString }
        }
        guard let value = results.first, MobileStore.validCode(value) else { return nil }
        return value
    }
}

struct ManualPair: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State private var code = ""
    @FocusState private var focused: Bool
    private var state: MobileState {
        store.state
    }

    private var clean: String {
        code.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    var body: some View {
        ScrollView {
            SheetHeading(title: state.t("粘贴配对码", "Paste pairing code"))
            VStack(alignment: .leading, spacing: Spacing.blockGap) {
                Text(state.t("从电脑上的 Stoat 复制配对码。请勿将配对码分享给他人。",
                             "Copy the pairing code from Stoat on your computer. Keep this code private."))
                    .stoatFont().foregroundStyle(Ink.muted)
                HStack(spacing: Spacing.controlGap) {
                    SecureField("stoat://pair/v1/…", text: $code)
                        .keyboardType(.URL).focused($focused).stoatField()
                        .privacySensitive().accessibilityIdentifier("pair.code")
                        .submitLabel(.go).onSubmit(submit)
                    PasteButton(payloadType: String.self) { values in
                        if let text = values.first {
                            code = text; focused = false
                        }
                    }
                    .labelStyle(.titleOnly)
                    .frame(minHeight: Spacing.hit)
                    .accessibilityIdentifier("pair.paste")
                }
                if !clean.isEmpty, !MobileStore.validCode(clean) {
                    Text(state.t("请粘贴完整的配对码。", "Paste the entire pairing code."))
                        .stoatFont(13).foregroundStyle(Ink.error)
                }
                Button(state.t("连接", "Connect"), action: submit)
                    .buttonStyle(PrimaryButton(large: true))
                    .disabled(!MobileStore.validCode(clean) || state.busy)
                    .accessibilityIdentifier("pair.submit")
            }.padding(.horizontal, Spacing.dialogInset).padding(.bottom, Spacing.dialogInset)
        }
        .scrollBounceBehavior(.basedOnSize)
        .onAppear { focused = true }
    }

    private func submit() {
        guard MobileStore.validCode(clean), !state.busy else { return }
        let input = clean
        code = ""
        dismiss()
        store.pair(input)
    }
}
