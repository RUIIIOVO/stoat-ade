import SwiftUI

enum WorkspaceSheet: Identifiable {
    case pasteCode
    case open(host: String, cwd: String)
    case search, recipient(String), switcher
    case pane(MobileSession), rename(MobileSession)
    case quick(host: String, cwd: String)
    case split(MobileSession)

    var compactMenu: Bool {
        switch self {
        case .quick, .split: true
        default: false
        }
    }

    var id: String {
        switch self {
        case .pasteCode: "paste-code"
        case .open: "open"
        case .search: "search"
        case .recipient: "recipient"
        case .switcher: "switcher"
        case .pane: "pane"
        case .rename: "rename"
        case .quick: "quick"
        case .split: "split"
        }
    }
}

enum WorkspacePage: Equatable { case content, drawer, settings }

private extension MobileState {
    var hasCloseDraft: Bool { !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    func needsCloseConfirmation(_ session: MobileSession) -> Bool {
        hasCloseDraft || (prefs.confirm && ["running", "waiting"].contains(session.status))
    }

    func closeTitle(_ session: MobileSession?) -> String {
        guard let session else { return t("关闭会话？", "Close session?") }
        let name = friendlyTitle(session)
        return t("关闭「\(name)」？", "Close “\(name)”?")
    }

    func closeAction(_ session: MobileSession) -> String {
        if hasCloseDraft && !["running", "waiting"].contains(session.status) {
            return t("丢弃并关闭", "Discard and close")
        }
        return t("停止并关闭", "Stop and close")
    }

    func closeDetail(_ session: MobileSession) -> String {
        if hasCloseDraft {
            if ["running", "waiting"].contains(session.status) {
                return t("关闭会停止当前任务，未发送的草稿也会丢失。", "Closing will stop the task and discard your unsent draft.")
            }
            return t("还有一条消息未发送，关闭后草稿将丢失。", "Your unsent draft will be discarded.")
        }
        return t("关闭会停止电脑上的当前任务。", "Closing will stop the current task on your computer.")
    }
}

struct WorkspaceView: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var page: WorkspacePage = .content
    @State private var sheet: WorkspaceSheet?
    @State private var scanning = false
    @State private var closeRequest: MobileSession?
    @State private var previousPage: WorkspacePage = .content
    private var state: MobileState {
        store.state
    }

    var body: some View {
        Group {
            if page == .settings {
                PreferencesView { page = previousPage }
            } else if state.connected {
                ZStack {
                    if page == .drawer {
                        SessionDrawer(page: $page, sheet: $sheet, settings: settings)
                            .transition(.move(edge: .leading))
                            .zIndex(1)
                    } else {
                        workspace.transition(.opacity)
                    }
                }
                .animation(reduceMotion ? nil : .easeInOut(duration: 0.22), value: page == .drawer)
            } else {
                ConnectComputer(sheet: $sheet, scanning: $scanning, settings: settings)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .foregroundStyle(Ink.text)
        .tint(Ink.accent)
        .background(Ink.canvas.ignoresSafeArea())
        .sheet(item: $sheet) { route in
            sheetBody(route)
                .foregroundStyle(Ink.text)
                .tint(Ink.accent)
                .presentationBackground(route.compactMenu ? Color.clear : Ink.surface)
                .presentationDragIndicator(route.compactMenu ? .hidden : .automatic)
                .presentationCornerRadius(20)
        }
        .fullScreenCover(isPresented: $scanning) {
            ScannerView { store.pair($0) }
        }
        .onChange(of: state.connection) { _, connection in
            if connection != "connected" {
                if page == .drawer {
                    page = .content
                }
                sheet = nil
            }
            if connection == "revoked" || connection == "pairing" || connection == "unpaired" {
                previousPage = .content
                page = .content
            }
        }
        .onChange(of: state.sessions.isEmpty) { _, empty in
            if !empty, state.active.isEmpty, !state.prefs.restore {
                page = .drawer
            }
        }
        .onChange(of: state.confirmClose) { _, id in
            if let id, !id.isEmpty, id == state.active {
                closeRequest = state.current
            }
        }
        .alert(state.closeTitle(closeRequest),
               isPresented: Binding(get: { closeRequest != nil }, set: {
                   if !$0 {
                       closeRequest = nil
                   }
               }),
               presenting: closeRequest)
        { session in
            Button(state.t("取消", "Cancel"), role: .cancel) {}
            Button(state.closeAction(session), role: .destructive) {
                if store.state.active == session.id {
                    store.call("close", ["expected": session.id, "confirmed": true])
                }
            }
        } message: { session in Text(state.closeDetail(session)) }
        .onChange(of: state.active) { _, _ in
            closeRequest = nil
            switch sheet {
            case .pane, .rename, .recipient, .split: sheet = nil
            default: break
            }
        }
    }

    private func settings() {
        previousPage = page
        page = .settings
    }

    private func start() {
        sheet = .open(host: state.current?.host ?? "", cwd: state.current?.cwd ?? "~")
    }

    private var workspace: some View {
        VStack(spacing: 0) {
            WorkspaceBar(page: $page, sheet: $sheet, start: start)
            if let delivery = state.delivery {
                DeliveryBanner(delivery: delivery).id(delivery.ticket)
            }
            if let session = state.current {
                Group {
                    if !session.online {
                        disconnected(session)
                    } else if state.terminal || session.kind == "terminal" {
                        TerminalView(session: session)
                    } else {
                        ChatView(session: session, sheet: $sheet)
                    }
                }.id(session.id)
            } else {
                VStack(spacing: Spacing.blockGap) {
                    if state.busy {
                        ProgressView()
                    } else {
                        StoatIcon("folder-open", size: 36).foregroundStyle(Ink.accent)
                        Text(state.t("选择电脑上的工作目录和打开方式。", "Choose a folder and an agent on your computer."))
                            .stoatFont(16).multilineTextAlignment(.center).padding(.horizontal, Spacing.sectionGap)
                        Button(action: start) {
                            HStack(spacing: Spacing.controlGap) {
                                StoatIcon("folder-plus", size: 18)
                                Text(state.t("新建工作空间", "New workspace"))
                            }
                        }.buttonStyle(PrimaryButton()).accessibilityIdentifier("workspace.empty")
                    }
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .contextMenu {
            if let session = state.current, session.online, state.connected, !state.busy {
                Button {
                    if store.state.active == session.id { sheet = .rename(session) }
                } label: { Label(state.t("重命名", "Rename"), systemImage: "pencil") }
                if session.kind != "terminal" {
                    Button {
                        store.call("toggle_view", ["expected": session.id])
                    } label: {
                        Label(state.terminal ? state.t("切换为对话", "Show chat") : state.t("切换为终端", "Show terminal"),
                              systemImage: state.terminal ? "bubble.left" : "terminal")
                    }
                }
                Divider()
                Button {
                    store.call("split", ["expected": session.id, "axis": "right", "kind": session.kind])
                } label: { Label(state.t("向右分屏", "Split right"), systemImage: "rectangle.split.2x1") }
                Button {
                    store.call("split", ["expected": session.id, "axis": "down", "kind": session.kind])
                } label: { Label(state.t("向下分屏", "Split down"), systemImage: "rectangle.split.1x2") }
                Divider()
                Button(role: .destructive) {
                    guard let live = store.state.current, live.id == session.id else { return }
                    if store.state.needsCloseConfirmation(live) {
                        closeRequest = live
                    } else {
                        store.call("close", ["expected": session.id])
                    }
                } label: { Label(state.t("关闭窗格", "Close pane"), systemImage: "xmark") }
            }
        }
    }

    private func disconnected(_ session: MobileSession) -> some View {
        VStack(spacing: Spacing.blockGap) {
            StoatIcon("cloud-off", size: 36).foregroundStyle(Ink.muted)
            Text(state.hostName(session.host) + state.t(" 已断开", " disconnected")).stoatFont(16, .medium)
            Text(state.t("请在电脑上重新连接这台主机。", "Reconnect this host on your computer."))
                .stoatFont().foregroundStyle(Ink.muted)
            Button(state.t("切换会话", "Switch session")) { sheet = .switcher }.buttonStyle(PrimaryButton())
        }
        .multilineTextAlignment(.center)
        .padding(Spacing.blockGap)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func sheetBody(_ route: WorkspaceSheet) -> some View {
        switch route {
        case .pasteCode:
            ManualPair().presentationDetents([.medium, .large])
        case let .open(host, cwd):
            OpenWorkspace(host: host, cwd: cwd) { page = .content }
                .presentationDetents([.height(438), .large])
        case .search, .recipient, .switcher:
            SessionPicker(mode: route) { page = .content }
                .presentationDetents([.fraction(0.88), .large])
        case let .quick(host, cwd):
            PaneMenu(host: host, cwd: cwd, source: nil) { page = .content }
        case let .split(session):
            PaneMenu(host: session.host, cwd: session.cwd, source: session) { page = .content }
        case let .pane(session):
            if session.id == state.active {
                SessionActions(session: session) {
                    sheet = .rename(session)
                }.presentationDetents([.height(128), .medium])
            }
        case let .rename(session):
            if session.id == state.active {
                RenameSession(session: session).presentationDetents([.height(214), .medium])
            }
        }
    }
}

private struct WorkspaceBar: View {
    @EnvironmentObject private var store: MobileStore
    @Binding var page: WorkspacePage
    @Binding var sheet: WorkspaceSheet?
    let start: () -> Void
    private var state: MobileState {
        store.state
    }

    var body: some View {
        HStack(spacing: Spacing.detailGap) {
            ActionIcon("menu", state.t("工作区", "Workspace"), "workspace.menu") { page = .drawer }
                .padding(.trailing, Spacing.detailGap)
            if let session = state.current {
                Button { sheet = .pane(session) } label: {
                    HStack(spacing: Spacing.controlGap) {
                        AgentMark(kind: session.kind)
                        VStack(alignment: .leading, spacing: Spacing.detailGap) {
                            Text(state.friendlyTitle(session)).stoatFont(14, .semibold)
                            Text(state.context(session)).stoatFont(12).foregroundStyle(Ink.muted)
                        }.lineLimit(1).truncationMode(.middle)
                        StoatIcon("chevron-down", size: 14).foregroundStyle(Ink.muted)
                    }
                    .padding(.horizontal, Spacing.detailGap).frame(minHeight: Spacing.hit)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("workspace.title")
            } else {
                Text(state.computer.isEmpty ? "Stoat" : state.computer).stoatFont(16, .semibold).lineLimit(1)
            }
            Spacer(minLength: 0)
            if state.sessions.count > 1 {
                ActionIcon("list-tree", state.t("切换窗格", "Switch pane"), "workspace.switch") {
                    sheet = .switcher
                }
            }
            if let session = state.current, session.online {
                if session.kind != "terminal" {
                    ActionIcon(
                        state.terminal ? "message-square" : "terminal",
                        state.terminal ? state.t("切换为对话", "Show chat") : state.t("切换为终端", "Show terminal"),
                        state.terminal ? "session.chat" : "session.terminal"
                    ) {
                        store.call("toggle_view", ["expected": session.id])
                    }
                }
                ActionIcon("columns-2", state.t("分屏", "Split pane"), "workspace.split") {
                    sheet = .split(session)
                }
            } else if !state.sessions.isEmpty {
                ActionIcon("plus", state.t("新建工作空间", "New workspace"), "workspace.new", action: start)
            }
        }
        .padding(.horizontal, Spacing.itemGap)
        .frame(minHeight: Spacing.bar)
        .overlay(alignment: .bottom) { Rectangle().fill(Ink.line).frame(height: 1) }
    }
}

private struct SessionActions: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    let session: MobileSession
    let rename: () -> Void
    @State private var closing: MobileSession?
    private var state: MobileState {
        store.state
    }

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                Button(action: rename) { ActionLabel(icon: "pencil", title: state.t("重命名", "Rename")) }
                    .accessibilityIdentifier("session.rename")
                Divider().padding(.vertical, Spacing.detailGap)
                Button {
                    guard state.active == session.id, let live = state.current else { return }
                    if state.needsCloseConfirmation(live) {
                        closing = live
                    } else {
                        dismiss()
                        store.call("close", ["expected": session.id])
                    }
                } label: {
                    ActionLabel(icon: "x", title: state.t("关闭窗格", "Close pane"), color: Ink.error)
                        .foregroundStyle(Ink.error)
                }.accessibilityIdentifier("session.close")
            }
            .buttonStyle(.plain)
            .padding(.horizontal, Spacing.sectionGap).padding(.vertical, Spacing.itemGap)
        }.scrollBounceBehavior(.basedOnSize)
            .alert(state.closeTitle(closing), isPresented: Binding(
                get: { closing != nil }, set: {
                    if !$0 {
                        closing = nil
                    }
                }
            ), presenting: closing) { session in
                Button(state.closeAction(session), role: .destructive) {
                    if session.id == store.state.active {
                        dismiss()
                        store.call("close", ["expected": session.id, "confirmed": true])
                    }
                }
                Button(state.t("取消", "Cancel"), role: .cancel) {}
            } message: { session in
                Text(state.closeDetail(session))
            }
    }
}

private struct RenameSession: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State private var title: String
    @FocusState private var focused: Bool
    private let id: String

    init(session: MobileSession) {
        _title = State(initialValue: session.title)
        id = session.id
    }

    private func save() {
        let text = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty, store.state.active == id else { return }
        store.call("rename", ["title": text, "expected": id])
        dismiss()
    }

    var body: some View {
        ScrollView {
            SheetHeading(title: store.state.t("重命名", "Rename"))
            VStack(spacing: Spacing.fieldGap) {
                TextField(store.state.t("名称", "Title"), text: $title)
                    .stoatField().focused($focused).submitLabel(.done).onSubmit(save)
                    .accessibilityIdentifier("rename.title")
                Button(store.state.t("保存", "Save"), action: save)
                    .buttonStyle(PrimaryButton(large: true))
                    .disabled(title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }.padding(.horizontal, Spacing.dialogInset)
        }
        .scrollBounceBehavior(.basedOnSize)
        .onAppear { focused = true }
    }
}

private struct DeliveryBanner: View {
    @EnvironmentObject private var store: MobileStore
    @State private var reviewing = false
    let delivery: DeliveryReview
    private var state: MobileState { store.state }

    var body: some View {
        Button { reviewing = true } label: {
            HStack(spacing: Spacing.controlGap) {
                StoatIcon("circle-alert", size: 16).foregroundStyle(Ink.waiting)
                Text(state.t("发送结果未知，点此核对", "Delivery unknown. Review message"))
                    .stoatFont(14, .medium).lineLimit(1)
                Spacer()
                StoatIcon("chevron-right", size: 14)
            }
            .padding(.horizontal, Spacing.gutter).frame(minHeight: Spacing.hit)
            .background(Ink.soft)
        }
        .buttonStyle(.plain).accessibilityIdentifier("delivery.review")
        .sheet(isPresented: $reviewing) {
            VStack(alignment: .leading, spacing: Spacing.itemGap) {
                HStack {
                    Text(state.t("核对发送结果", "Check delivery")).stoatFont(17, .semibold)
                    Spacer()
                    CopyText(text: delivery.text, title: state.t("复制消息", "Copy message"))
                    Button(state.t("稍后", "Later")) { reviewing = false }
                }
                Text(delivery.caption).stoatFont(13).foregroundStyle(Ink.muted).lineLimit(2)
                Text(state.t("请先查看原会话。Stoat 不会自动重发，确认后将移除这条记录。",
                             "Check the original conversation first. Stoat won't resend. Marking reviewed removes this record."))
                    .stoatFont(14)
                ScrollView {
                    Text(verbatim: delivery.text).textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
                .padding(Spacing.itemGap)
                .background(Ink.soft, in: .rect(cornerRadius: 10))
                HStack {
                    if state.sessions.contains(where: { $0.id == delivery.target && $0.online }) {
                        Button(state.t("查看原会话", "Open conversation")) {
                            store.call("open_delivery", ["ticket": delivery.ticket])
                            reviewing = false
                        }.accessibilityIdentifier("delivery.open")
                    }
                    Spacer()
                    Button(state.t("已核对", "Mark reviewed")) {
                        store.call("dismiss_delivery", ["ticket": delivery.ticket])
                        reviewing = false
                    }.accessibilityIdentifier("delivery.dismiss")
                }
                .frame(minHeight: Spacing.hit)
            }
            .padding(Spacing.gutter)
            .foregroundStyle(Ink.text).tint(Ink.accent)
            .presentationBackground(Ink.surface)
            .presentationDetents([.medium, .large])
        }
    }
}
