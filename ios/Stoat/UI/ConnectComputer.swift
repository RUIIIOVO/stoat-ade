import SwiftUI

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
                        .monospacedDigit().font(StoatType.detail.weight(.medium))
                }
            } else {
                Text(state.t("正在重连…", "Reconnecting…")).font(StoatType.detail.weight(.medium))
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
        Button(action: retry) {
            Text(state.t("立即重连", "Retry now")).frame(minHeight: Spacing.hit)
        }
        .disabled(state.busy)
        .accessibilityIdentifier("connection.reconnect")
        Button(action: stop) {
            Text(state.t("停止重试", "Stop retrying")).frame(minHeight: Spacing.hit)
        }
        .foregroundStyle(Ink.muted)
        .accessibilityIdentifier("connection.stop")
    }
}

/// Only a presentation key. The bridge remains the source of truth for the connection.
enum PairingStage {
    case start, revoked, requesting, verify, connecting, confirm, retry, offline, expired, unavailable, wait
}

private struct PairingStatus {
    let stage: PairingStage
    let title: String
    let detail: String
}

private extension MobileState {
    var pairingStatus: PairingStatus {
        if retrying || connection == "offline" {
            return .init(stage: retrying ? .retry : .offline,
                         title: retrying ? t("电脑暂时离线", "Computer offline") : t("连接已断开", "Disconnected"),
                         detail: t("请保持电脑唤醒，打开「允许手机连接」。",
                                   "Keep your computer awake and turn on “Allow mobile access.”"))
        }
        switch connection {
        case "unpaired":
            return .init(stage: .start, title: t("连接电脑", "Pair your computer"), detail: "")
        case "revoked":
            return .init(stage: .revoked, title: t("授权已撤销", "Access revoked"),
                         detail: t("请在电脑上重新生成配对码。", "Get a new pairing code on your computer."))
        case "pairing":
            if verification.isEmpty {
                return .init(stage: .requesting, title: t("正在请求配对", "Requesting access"), detail: "")
            }
            return .init(stage: .verify, title: t("核对配对码", "Verify the code"),
                         detail: t("仅当两端的 8 位字符完全一致时，才在电脑上授权。",
                                   "Approve on your computer only if all 8 characters match."))
        case "connecting":
            return relayUpdating
                ? .init(stage: .connecting, title: t("正在验证令牌", "Checking token"),
                        detail: t("验证通过后才会替换原配置。", "Your current setup stays in place until verified."))
                : .init(stage: .connecting, title: t("正在连接", "Connecting"), detail: computer)
        case "relay_confirmation":
            let detail: String
            if !relayTarget.isEmpty {
                detail = relayTarget == relayUrl
                    ? t("请核对地址。不会切换到其他中继。", "Check the address. No other relay will be used.")
                    : t("请核对地址，填写本机令牌。不会切换到其他中继。",
                        "Check the address and enter this phone’s token. No other relay will be used.")
            } else {
                let route = officialRelay
                    ? t("直连失败时使用美国中继。", "Direct when possible, otherwise via the US relay. ")
                    : t("直连失败时使用预设中继。", "Direct when possible, otherwise via the configured relay. ")
                detail = route + t("数据端到端加密。中继可见设备公开标识、IP 地址和流量大小。",
                                   "Data is end-to-end encrypted. Relays see public device IDs, IP addresses and traffic volume.")
            }
            return .init(stage: .confirm, title: t("确认中继", "Confirm relay"), detail: detail)
        case "relay_expired":
            return .init(stage: .expired, title: linkSummary,
                         detail: t("请向原中继申请本机新令牌。草稿和待核对消息已保留。",
                                   "Use a new token for this phone from the same relay. Drafts and pending messages are safe on this device."))
        case "unavailable":
            return .init(stage: .unavailable, title: linkSummary,
                         detail: t("请在电脑上核对授权。本机已保留配对和草稿。",
                                   "Check access on your computer. Your pairing and drafts are still on this device."))
        default:
            return .init(stage: .wait, title: t("正在连接", "Connecting"), detail: "")
        }
    }
}

struct ConnectComputer: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var confirmForget = false
    let settings: () -> Void

    private var state: MobileState { store.state }

    // Keep the diagram anchored as short phases replace the scan controls.
    // A minimum, not a fixed height: long translations and larger text can still grow.
    private static let portraitContentHeight: CGFloat = 488

    var body: some View {
        let status = state.pairingStatus
        VStack(spacing: 0) {
            HStack {
                Spacer()
                ActionIcon("settings", state.t("设置", "Settings"), "workspace.settings", action: settings)
            }
            .padding(.horizontal, Spacing.controlGap)
            .frame(minHeight: Spacing.bar)

            GeometryReader { viewport in
                let width = viewport.size.width
                let height = viewport.size.height
                let split = width >= 520 && width > height && !typeSize.isAccessibilitySize
                let compact = height < 560 || typeSize.isAccessibilitySize
                let layout = split
                    ? AnyLayout(HStackLayout(spacing: Spacing.turnGap))
                    : AnyLayout(VStackLayout(spacing: compact ? Spacing.blockGap : Spacing.turnGap))
                ScrollView {
                    layout {
                        VStack(spacing: compact ? Spacing.itemGap : Spacing.sectionGap) {
                            if !typeSize.isAccessibilitySize && height >= (split ? 200 : 400) {
                                PairingGraphic(stage: status.stage, compact: compact)
                            }
                            heading(status)
                                .id(status.stage)
                                .transition(StoatMotion.entrance(reduced: reduceMotion, removal: .identity))
                        }
                        .frame(maxWidth: .infinity)
                        VStack(spacing: Spacing.itemGap) {
                            actions(status.stage, reserveRelaySpace: !compact && !split)
                        }
                        .frame(maxWidth: .infinity)
                        .id(status.stage)
                        .disabled(store.connectionPending)
                        .transition(StoatMotion.entrance(reduced: reduceMotion, removal: .identity))
                    }
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: split ? 760 : 400,
                           minHeight: split || compact ? nil : Self.portraitContentHeight,
                           alignment: .top)
                    .padding(.horizontal, Spacing.gutter)
                    .padding(.vertical, compact ? Spacing.controlGap : Spacing.blockGap)
                    .frame(maxWidth: .infinity, minHeight: height)
                    .animation(reduceMotion ? nil : StoatMotion.reveal, value: status.stage)
                }
                .scrollBounceBehavior(.basedOnSize)
            }
        }
        .alert(state.t("移除这台电脑？", "Forget this computer?"), isPresented: $confirmForget) {
            Button(state.t("移除", "Forget"), role: .destructive) { store.call("forget") }
            Button(state.t("取消", "Cancel"), role: .cancel) {}
        } message: { Text(state.pairingRemovalWarning) }
    }

    private func heading(_ status: PairingStatus) -> some View {
        VStack(spacing: Spacing.controlGap) {
            Text(status.title).font(StoatType.title)
                .accessibilityAddTraits(.isHeader)
            if !status.detail.isEmpty {
                Text(verbatim: status.detail)
                    .font(StoatType.body).foregroundStyle(Ink.muted)
                    .lineSpacing(Spacing.detailGap)
            }
            if status.stage == .start { DesktopInstructions() }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var verification: some View {
        VStack(spacing: Spacing.controlGap) {
            Text(verbatim: state.verification)
                .font(StoatType.code)
                .tracking(2).lineLimit(1).minimumScaleFactor(0.5)
                .padding(Spacing.itemGap)
                .background(Ink.panel, in: .rect(cornerRadius: 12))
                .accessibilityLabel(state.verification.map(String.init).joined(separator: " "))
                .accessibilityIdentifier("pair.verification")
            Text(state.t("授权后，手机可控制电脑及其 SSH 主机上的所有 Stoat 终端。",
                         "This phone will control all Stoat terminals on this computer and its connected SSH hosts."))
                .font(StoatType.caption).foregroundStyle(Ink.muted)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    @ViewBuilder private func actions(_ stage: PairingStage, reserveRelaySpace: Bool) -> some View {
        switch stage {
        case .start, .revoked:
            PairingInput(reserveRelaySpace: reserveRelaySpace)
        case .retry:
            RetryStatus(state: state, retry: { store.call("reconnect") }, stop: { store.call("disconnect") })
        case .confirm:
            RelayConfirmation()
        case .requesting, .verify, .connecting:
            if stage == .verify { verification }
            Button { store.call("disconnect") } label: {
                Text(state.t("取消", "Cancel")).frame(minWidth: Spacing.hit, minHeight: Spacing.hit)
            }.accessibilityIdentifier("pair.cancel")
        case .offline, .expired, .unavailable:
            if stage == .offline {
                Button(state.t("重新连接", "Reconnect")) { store.call("reconnect") }
                    .buttonStyle(PrimaryButton(large: true))
                    .accessibilityIdentifier("connection.reconnect")
            }
            if state.canRenewRelay { RelayControl() }
            Button(role: .destructive) { confirmForget = true } label: {
                Text(state.t("移除电脑", "Forget computer")).frame(minHeight: Spacing.hit)
            }.foregroundStyle(Ink.error).accessibilityIdentifier("connection.forget")
        case .wait:
            EmptyView()
        }
    }
}

private struct DesktopInstructions: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var showHelp = false

    var body: some View {
        let state = store.state
        let path = typeSize.isAccessibilitySize
            ? state.t("配对步骤", "How to pair")
            : state.t("桌面端设置 › 手机连接", "Desktop settings › Mobile access")
        Button { showHelp.toggle() } label: {
            HStack(spacing: Spacing.controlGap) {
                Text(path).font(StoatType.detail)
                StoatIcon("info", size: 16)
            }
            .frame(minHeight: Spacing.hit)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(Ink.muted)
        .accessibilityIdentifier("pair.help")
        .accessibilityHint(state.t("查看配对步骤", "Show pairing instructions"))
        .popover(isPresented: $showHelp) {
            ViewThatFits(in: .vertical) {
                instructions
                ScrollView { instructions }
            }
            .frame(idealWidth: 320, maxWidth: 360)
            .presentationCompactAdaptation(typeSize.isAccessibilitySize ? .sheet : .popover)
        }
    }

    private var instructions: some View {
        Text(store.state.t("在电脑上打开 Stoat，进入「设置 → 手机连接」，点击「开启并配对手机」。已开启时，点击「显示配对码」。无需登录。",
                         "In Stoat on your computer, open Settings → Mobile access. Choose Enable and pair, or Show code if already enabled. No sign-in needed."))
            .font(StoatType.detail)
            .foregroundStyle(Ink.text)
            .multilineTextAlignment(.leading)
            .lineSpacing(Spacing.detailGap)
            .padding(Spacing.blockGap)
    }
}
