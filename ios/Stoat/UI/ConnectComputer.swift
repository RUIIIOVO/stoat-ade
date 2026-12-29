import CoreImage
import PhotosUI
import SwiftUI
import Vision

extension MobileState {
    var canRenewRelay: Bool {
        !busy && !retrying && !relayUrl.isEmpty && ["offline", "relay_expired", "unavailable"].contains(connection)
    }

    var pairingRemovalWarning: String {
        t("将删除本机配对凭据、草稿和待核对消息。电脑上的任务继续运行。若电脑未收到请求，请在电脑上另行撤销授权。",
          "This deletes local pairing credentials, drafts and unconfirmed messages. Computer tasks keep running. If your computer misses the request, revoke access there too.")
    }

    var linkSummary: String {
        guard connected else {
            switch connection {
            case "pairing": return t("正在配对", "Pairing")
            case "connecting": return relayUpdating ? t("正在更新中继", "Updating relay") : t("正在连接", "Connecting")
            case "relay_expired": return t("中继令牌已过期", "Relay token expired")
            case "unavailable": return t("配对信息不可用", "Pairing unavailable")
            default: return retrying ? t("等待重连", "Waiting to reconnect") : t("已断开", "Disconnected")
            }
        }
        let route: String
        switch link?.path {
        case "direct":
            route = t("直连", "Direct")
        case "relay":
            switch link?.node {
            case "us": route = t("美国中继", "US relay")
            case "beijing": route = t("北京中继", "Beijing relay")
            case "private": route = t("自定义中继", "Private relay")
            default: route = t("中继连接", "Relayed")
            }
        case "offline", "reconnecting": return t("正在重连", "Reconnecting")
        default: return t("已连接", "Connected")
        }
        guard let ms = link?.rttMs, ms > 0 else { return route }
        return route + " · " + String(ms) + " ms"
    }

    var relayNotice: String? {
        guard connected else { return nil }
        switch relayStatus?.state {
        case "degraded":
            return link?.path == "direct"
                ? t("中继暂时不可用，当前直连可继续使用。", "The relay is unavailable. Your direct connection still works.")
                : t("中继暂时不可用，正在重试。", "Relay unavailable. Retrying.")
        case "connecting": return t("正在连接中继…", "Connecting to relay…")
        default: return nil
        }
    }
}

struct RetryStatus: View {
    let state: MobileState
    let retry: () -> Void
    let stop: () -> Void

    var body: some View {
        VStack(spacing: Spacing.controlGap) {
            if let deadline = state.retryAtMs {
                TimelineView(.periodic(from: .now, by: 1)) { tick in
                    let remaining = max(0, Int(ceil(Double(deadline) / 1000 - tick.date.timeIntervalSince1970)))
                    Text(remaining > 0
                         ? state.t("\(remaining) 秒后重试", "Retrying in \(remaining)s")
                         : state.t("正在重连…", "Reconnecting…"))
                        .monospacedDigit().stoatFont(15, .medium)
                }
            } else {
                Text(state.t("正在重连…", "Reconnecting…")).stoatFont(15, .medium)
            }
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Spacing.blockGap) { buttons }.fixedSize()
                VStack(spacing: Spacing.detailGap) { buttons }
            }
        }
        .frame(maxWidth: .infinity)
        .padding(Spacing.itemGap)
        .background(Ink.soft, in: .rect(cornerRadius: 12))
        .accessibilityIdentifier("connection.retry")
    }

    @ViewBuilder private var buttons: some View {
        Button(state.t("立即重连", "Retry now"), action: retry)
            .disabled(state.busy).frame(minHeight: Spacing.hit)
            .accessibilityIdentifier("connection.reconnect")
        Button(state.t("停止重试", "Stop retrying"), action: stop)
            .frame(minHeight: Spacing.hit).foregroundStyle(Ink.muted)
            .accessibilityIdentifier("connection.stop")
    }
}

struct ConnectComputer: View {
    @EnvironmentObject private var store: MobileStore
    @Binding var sheet: WorkspaceSheet?
    @Binding var scanning: Bool
    let settings: () -> Void
    @State private var confirmForget = false
    @State private var advanced = false
    @State private var image: PhotosPickerItem?
    @State private var readingImage = false

    private var state: MobileState {
        store.state
    }

    private var title: String {
        if state.retrying { return state.t("电脑暂时离线", "Computer offline") }
        switch state.connection {
        case "pairing": return state.t("正在请求配对", "Pairing request")
        case "connecting": return state.relayUpdating ? state.t("正在验证新令牌", "Checking new token")
            : state.t("正在连接电脑", "Connecting to your computer")
        case "relay_confirmation": return state.t("确认连接方式", "Confirm connection")
        case "offline": return state.t("电脑已断开", "Computer disconnected")
        case "relay_expired", "unavailable": return state.linkSummary
        case "revoked": return state.t("设备授权已撤销", "Device access revoked")
        default: return state.t("连接电脑", "Connect to your computer")
        }
    }

    private var detail: String {
        if state.retrying || state.connection == "offline" {
            return state.t("请确认电脑保持唤醒，Stoat 的「允许手机连接」已开启。", "Keep your computer awake with Allow mobile access on in Stoat.")
        }
        switch state.connection {
        case "pairing":
            return state.t("电脑出现配对请求后，请核对两端的 8 位字符。仅在完全一致时授权。",
                    "When the request appears on your computer, approve only if all 8 characters match.")
        case "connecting":
            return state.relayUpdating
                ? state.t("验证成功后才会替换原配置。", "Your existing profile stays in place until verified.")
                : state.computer
        case "relay_expired":
            return state.t("草稿和待核对消息仍在本机。请用同一中继为手机签发的新令牌恢复连接。",
                           "Drafts and pending messages are still on this device. Use a new token for this phone on the same relay.")
        case "unavailable":
            return state.t("请核对电脑上的设备授权。原配对和草稿仍在本机。", "Check device access on your computer. Your pairing and drafts are still on this device.")
        case "relay_confirmation":
            if !state.relayTarget.isEmpty {
                return state.t("请核对电脑指定的中继地址，并填写本机令牌。自定义中继不会回退到其他节点。",
                               "Check the relay address and enter this phone’s token. Private relays do not fall back to other nodes.")
            }
            let route = state.officialRelay
                ? state.t("优先直连，必要时通过美国节点中转。", "Direct when possible, otherwise via the US relay. ")
                : state.t("优先直连，必要时通过此版本配置的节点中转。", "Direct when possible, otherwise via the configured relay. ")
            return route + state.t("数据已端到端加密。中继可见设备公开标识、IP 地址和流量大小。",
                                  "Traffic is end-to-end encrypted. Relays see public device IDs, IP addresses and traffic volume.")
        case "revoked":
            return state.t("要继续访问会话，请在电脑上生成新的配对码。",
                    "Generate a new pairing code on your computer to access your sessions again.")
        default:
            return state.t("无需登录。在电脑打开「设置 → 手机连接」，点击「开启并配对手机」。",
                    "No sign-in needed. On your computer, go to Settings → Mobile access and choose Enable and pair.")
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
                            if state.connection == "connecting" && !state.retrying {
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
                                Text(state.t("手机配对核对码", "Phone pairing code"))
                                    .stoatFont(13, .medium).foregroundStyle(Ink.muted)
                                    .padding(.top, Spacing.blockGap)
                                Text(state.verification)
                                    .font(.custom("JetBrainsMono-Regular", size: 28, relativeTo: .title))
                                    .tracking(2).lineLimit(1).minimumScaleFactor(0.65)
                                    .padding(.horizontal, Spacing.dialogInset).padding(.vertical, Spacing.itemGap)
                                    .background(Ink.panel, in: .rect(cornerRadius: 12))
                                    .padding(.top, Spacing.controlGap)
                                    .accessibilityIdentifier("pair.verification")
                                Text(state.t("授权后，手机可操作电脑和已连接 SSH 主机上的所有 Stoat 终端。", "This grants control of every Stoat terminal on this computer and its connected SSH hosts."))
                                    .stoatFont(13).foregroundStyle(Ink.muted).padding(.top, Spacing.itemGap)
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
        } message: { Text(state.pairingRemovalWarning) }
    }

    @ViewBuilder private var actions: some View {
        if state.retrying {
            RetryStatus(state: state, retry: { store.call("reconnect") }, stop: { store.call("disconnect") })
        } else {
            connectionActions
        }
    }

    @ViewBuilder private var connectionActions: some View {
        switch state.connection {
        case "relay_confirmation":
            RelayConfirmation()
        case "connecting", "pairing":
            Button(state.t("取消", "Cancel")) {
                store.call(state.connection == "pairing" ? "forget" : "disconnect")
            }.frame(minHeight: Spacing.hit).accessibilityIdentifier("pair.cancel")
        case "offline", "relay_expired", "unavailable":
            if state.connection == "offline" {
                Button(state.t("重新连接", "Reconnect")) { store.call("reconnect") }
                    .buttonStyle(PrimaryButton(large: true))
                    .accessibilityIdentifier("connection.reconnect")
            }
            if state.canRenewRelay {
                RelayControl().padding(.top, Spacing.itemGap)
            }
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
            ViewThatFits(in: .horizontal) {
                HStack(spacing: Spacing.blockGap) { alternativeActions }.fixedSize()
                VStack(spacing: Spacing.detailGap) { alternativeActions }
            }
            .disabled(readingImage || state.busy)
            .stoatFont(15, .medium)
            .padding(.top, Spacing.controlGap)
            Button {
                advanced.toggle()
            } label: {
                HStack(spacing: Spacing.detailGap) {
                    Text(state.t("自定义中继", "Private relay")).stoatFont(14)
                    StoatIcon(advanced ? "chevron-up" : "chevron-down", size: 16)
                }.frame(minHeight: Spacing.hit)
            }.accessibilityIdentifier("relay.advanced").foregroundStyle(Ink.muted)
            if advanced {
                RelayControl().disabled(readingImage)
            }
        }
    }

    @ViewBuilder private var alternativeActions: some View {
        PhotosPicker(selection: $image, matching: .images) {
            if readingImage { ProgressView() }
            else { Text(state.t("从图片识别", "Open QR image")).frame(minHeight: Spacing.hit) }
        }
        .accessibilityIdentifier("pair.image")
        Button { sheet = .pasteCode } label: {
            Text(state.t("粘贴配对码", "Paste pairing code")).frame(minHeight: Spacing.hit)
        }.accessibilityIdentifier("pair.manual")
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
