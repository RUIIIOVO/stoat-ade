import SwiftUI

private struct Directory: Hashable {
    let host: String
    let path: String
    var title: String {
        path.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? path
    }
}

extension MobileState {
    func hostName(_ host: String) -> String {
        if let name = hosts.first(where: { $0.name == host })?.label, !name.isEmpty {
            return name
        }
        return host.isEmpty ? (computer.isEmpty ? t("本机", "Local") : computer) : host
    }

    var computers: [String] {
        var names = [""]
        for host in hosts.map(\.name) + sessions.map(\.host) where !names.contains(host) {
            names.append(host)
        }
        return names
    }

    func agents(on host: String) -> [String] {
        let listed = hosts.first { $0.name == host }?.agents ?? (host.isEmpty ? agents : [])
        return ["codex", "claude", "pi"].filter { listed.contains($0) }
    }

    func defaultAgent(on host: String) -> String? {
        guard available(host) else { return nil }
        let kinds = agents(on: host)
        let preferred = prefs.defaultAgents[host]
        let desktop = hosts.first { $0.name == host }?.defaultAgent
        return [preferred, desktop].compactMap { $0 }.first(where: kinds.contains)
            ?? kinds.first
    }

    func available(_ host: String) -> Bool {
        hosts.first { $0.name == host }?.online ?? (host.isEmpty || sessions.contains { $0.host == host && $0.online })
    }
}

private extension [MobileSession] {
    var directories: [Directory] {
        var seen = Set<Directory>()
        return compactMap {
            let directory = Directory(host: $0.host, path: $0.cwd)
            return seen.insert(directory).inserted ? directory : nil
        }
    }

    func members(_ directory: Directory) -> [MobileSession] {
        filter { $0.host == directory.host && $0.cwd == directory.path }
    }

    func title(_ directory: Directory) -> String {
        directories.contains { $0 != directory && $0.host == directory.host && $0.title == directory.title }
            ? directory.path : directory.title
    }
}

struct SessionDrawer: View {
    @EnvironmentObject private var store: MobileStore
    @Binding var page: WorkspacePage
    @Binding var sheet: WorkspaceSheet?
    let settings: () -> Void
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var foldedHosts = Set<String>()
    @State private var folded = Set<Directory>()
    @State private var expanded = Set<Directory>()
    private var state: MobileState {
        store.state
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Spacing.controlGap) {
                StoatIcon("stoat", size: 28).padding(.leading, Spacing.controlGap)
                VStack(alignment: .leading, spacing: 0) {
                    Text("Stoat").stoatFont(18, .semibold)
                    Text(state.linkSummary).stoatFont(12).foregroundStyle(Ink.muted).lineLimit(1)
                }
                Spacer()
                ActionIcon("x", state.t("关闭", "Close"), "drawer.close") { page = .content }
            }.frame(minHeight: Spacing.bar)
            Button {
                if let session = state.current, session.online,
                   let kind = state.defaultAgent(on: session.host)
                {
                    store.call("open", ["kind": kind, "host": session.host,
                                        "cwd": session.cwd, "expected": session.id,
                                        "terminal": state.prefs.startTerminal])
                    page = .content
                } else {
                    let current = state.current.flatMap { $0.online ? $0 : nil }
                    sheet = .open(host: current?.host ?? "", cwd: current?.cwd ?? "~")
                }
            } label: {
                ActionLabel(icon: "square-pen", title: state.t("新对话", "New chat"))
            }.padding(.horizontal, Spacing.railInset).accessibilityIdentifier("drawer.new").disabled(state.busy)
            Button { sheet = .search } label: {
                ActionLabel(icon: "search", title: state.t("搜索", "Search"))
            }.padding(.horizontal, Spacing.railInset).accessibilityIdentifier("workspace.search")
            Divider().padding(.horizontal, Spacing.railInset).padding(.top, Spacing.controlGap)
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("工作空间", "Workspaces")).stoatFont(13, .medium)
                    .foregroundStyle(Ink.muted)
                Spacer(minLength: 0)
                Button {
                    let host = state.current.flatMap { $0.online ? $0.host : nil } ?? ""
                    sheet = .open(host: host, cwd: "~")
                } label: {
                    HStack(spacing: Spacing.detailGap) {
                        StoatIcon("folder-plus", size: 16)
                        Text(state.t("新建", "New")).stoatFont(14, .medium)
                    }
                    .padding(.horizontal, Spacing.controlGap).frame(minHeight: Spacing.hit).contentShape(Rectangle())
                }
                .foregroundStyle(Ink.muted)
                .disabled(state.busy || state.connection != "connected")
                .accessibilityIdentifier("drawer.open")
                .accessibilityLabel(state.t("新建工作空间", "New workspace"))
            }
            .padding(.leading, Spacing.rowInset)
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        ForEach(state.recoverable ?? [], id: \.self) { id in
                            Button { store.call("review_draft", ["id": id]) } label: {
                                ActionLabel(icon: "file-code", title: state.t("未发送的草稿", "Saved draft") + " · " + String(id.prefix(while: { $0 != ":" })))
                            }
                        }
                        ForEach(state.computers, id: \.self) { host in
                            if state.computers.count > 1 {
                                hostRow(host).padding(.top, host.isEmpty ? 0 : Spacing.groupGap)
                            }
                            if !foldedHosts.contains(host) {
                                ForEach(state.sessions.directories.filter { $0.host == host },
                                        id: \.self)
                                { directory in
                                    directorySection(directory)
                                }
                            }
                        }
                    }
                    .padding(.vertical, Spacing.detailGap)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.19), value: foldedHosts)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.19), value: folded)
                    .animation(reduceMotion ? nil : .easeInOut(duration: 0.19), value: expanded)
                }
                .onAppear {
                    if !state.active.isEmpty, state.sessions.count > 10 {
                        proxy.scrollTo(state.active)
                    }
                }
            }
            Button(action: settings) {
                ActionLabel(icon: "settings", title: state.t("设置", "Settings"))
            }
            .padding(.horizontal, Spacing.railInset).frame(minHeight: 64)
            .foregroundStyle(Ink.muted).accessibilityIdentifier("workspace.settings")
        }
        .buttonStyle(.plain)
        .padding(.horizontal, Spacing.railInset)
        .background(Ink.panel.ignoresSafeArea())
        .sheet(item: Binding(get: { state.preview }, set: { value in
            if value == nil { store.call("review_draft", ["id": ""]) }
        })) { draft in
            VStack(alignment: .leading, spacing: Spacing.itemGap) {
                Text(state.t("原会话已不可用，请核对后复制草稿。", "Session unavailable. Review the draft before copying."))
                ScrollView { Text(draft.text).textSelection(.enabled).frame(maxWidth: .infinity, alignment: .leading) }
                HStack {
                    Button(state.t("复制草稿", "Copy draft")) {
                        UIPasteboard.general.setItems([["public.utf8-plain-text": draft.text]], options: [.localOnly: true])
                    }
                    Spacer()
                    Button(state.t("丢弃草稿", "Discard draft"), role: .destructive) {
                        store.call("review_draft", ["id": draft.id, "discard": true])
                    }
                    Button(state.t("关闭", "Close")) { store.call("review_draft", ["id": ""]) }
                }.buttonStyle(.bordered)
            }.padding(Spacing.sectionGap)
        }
    }

    private func hostRow(_ host: String) -> some View {
        HStack(spacing: 0) {
            Button {
                if !foldedHosts.insert(host).inserted {
                    foldedHosts.remove(host)
                }
            } label: {
                HStack(spacing: Spacing.itemGap) {
                    StoatIcon(state.available(host) ? (host.isEmpty ? "laptop" : "monitor") : "cloud-off", size: 16)
                        .frame(width: 20)
                    Text(state.hostName(host)).lineLimit(1).stoatFont(13, .medium)
                    Spacer(minLength: 0)
                    if foldedHosts.contains(host) {
                        StoatIcon("chevron-right", size: 14)
                    }
                }
                .frame(minHeight: Spacing.hit).contentShape(Rectangle())
            }.foregroundStyle(Ink.muted)
            if state.available(host) {
                ActionIcon("folder-plus", state.t("新建工作空间", "New workspace"), "host.open.\(host)", size: 18) {
                    sheet = .open(host: host, cwd: "~")
                }
            }
        }.padding(.leading, Spacing.rowInset)
    }

    private func directorySection(_ folder: Directory) -> some View {
        let sessions = state.sessions.members(folder)
        let limited = sessions.count > 6 && !expanded.contains(folder)
        var visible = Array(sessions.prefix(limited ? 5 : sessions.count))
        if limited, let selected = sessions.first(where: { $0.id == state.active }),
           !visible.contains(where: { $0.id == selected.id })
        {
            visible[4] = selected
        }
        return VStack(spacing: Spacing.detailGap) {
            HStack(spacing: 0) {
                Button {
                    if !folded.insert(folder).inserted {
                        folded.remove(folder)
                    }
                } label: {
                    HStack(spacing: Spacing.itemGap) {
                        StoatIcon(folded.contains(folder) ? "folder" : "folder-open", size: 18)
                            .frame(width: 20).foregroundStyle(Ink.muted)
                        Text(state.sessions.title(folder)).lineLimit(1).truncationMode(.middle).stoatFont(14, .medium)
                        Spacer(minLength: 0)
                    }.frame(minHeight: Spacing.hit).contentShape(Rectangle())
                }.accessibilityLabel(folder.path)
                if state.available(folder.host) {
                    ActionIcon("plus", state.t("新建会话", "New session"), "folder.new.\(folder.path)", size: 16) {
                        sheet = .quick(host: folder.host, cwd: folder.path)
                    }
                }
            }.padding(.leading, Spacing.rowInset)
            if !folded.contains(folder) {
                ForEach(visible) { session in
                    SessionRow(session: session, current: session.id == state.active, navigation: true) {
                        store.call("select", ["id": session.id])
                        page = .content
                    }.id(session.id).transition(.opacity)
                }
                if sessions.count > 6 {
                    Button {
                        if !expanded.insert(folder).inserted {
                            expanded.remove(folder)
                        }
                    } label: {
                        HStack(spacing: Spacing.controlGap) {
                            DisclosureArrow(expanded: !limited, size: 16).frame(width: Spacing.treeIcon)
                            Text(limited
                                ? state.t("展开剩余 \(sessions.count - 5) 个会话", "Show \(sessions.count - 5) more")
                                : state.t("收起会话", "Show less")).stoatFont(13)
                            Spacer()
                        }
                        .padding(.leading, Spacing.rowInset + Spacing.treeIndent).frame(minHeight: Spacing.hit).contentShape(Rectangle())
                    }.foregroundStyle(Ink.muted)
                }
            }
        }.padding(.top, state.computers.count == 1 && state.sessions.directories.first == folder ? Spacing.controlGap : Spacing.detailGap)
    }
}

private struct SessionRow: View {
    @EnvironmentObject private var store: MobileStore
    let session: MobileSession
    let current: Bool
    let navigation: Bool
    let activate: () -> Void

    var body: some View {
        let state = store.state
        let name = state.friendlyTitle(session)
        Button(action: activate) {
            HStack(spacing: Spacing.controlGap) {
                AgentMark(kind: session.kind, selected: current)
                Text(name).stoatFont(navigation ? 15 : 14).lineLimit(1).truncationMode(.middle)
                    .foregroundStyle(current || !navigation ? Ink.text : Ink.muted)
                if navigation {
                    Spacer(minLength: 0)
                }
                SessionMark(session: session).frame(width: navigation ? 28 : nil)
                if !navigation {
                    if current {
                        StoatIcon("check", size: 16).foregroundStyle(Ink.accent)
                    }
                    Spacer(minLength: 0)
                }
            }
            .padding(.leading, Spacing.rowInset + Spacing.treeIndent).padding(.trailing, Spacing.controlGap)
            .frame(maxWidth: .infinity, minHeight: Spacing.hit, alignment: .leading)
            .background(navigation && current ? Ink.surface : Color.clear, in: .rect(cornerRadius: 8))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel([name, state.kindLabel(session.kind), state.stateLabel(session)]
            .filter { !$0.isEmpty }.joined(separator: ", "))
        .accessibilityAddTraits(current ? .isSelected : [])
        .accessibilityIdentifier("workspace.session.\(session.id)")
    }
}

struct SessionPicker: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var host: String?
    @FocusState private var focused: Bool
    let mode: WorkspaceSheet
    let selected: () -> Void
    private var state: MobileState {
        store.state
    }

    private var recipient: Bool {
        if case .recipient = mode {
            true
        } else {
            false
        }
    }

    private var results: [MobileSession] {
        let words = query.lowercased().split(whereSeparator: \.isWhitespace)
        return state.sessions.filter { session in
            if let host, session.host != host {
                return false
            }
            if recipient, session.id == state.active || !session.online || session.kind == "terminal" {
                return false
            }
            let haystack = [session.title, session.cwd, state.hostName(session.host), state.kindLabel(session.kind)]
                .joined(separator: " ").lowercased()
            return words.allSatisfy { haystack.contains($0) }
        }
    }

    var body: some View {
        let matches = results
        VStack(spacing: 0) {
            HStack(spacing: Spacing.controlGap) {
                StoatIcon(recipient ? "at-sign" : "search", size: 20).foregroundStyle(Ink.muted)
                TextField(recipient ? state.t("选择收件人", "Recipient") : state.t("搜索", "Search"), text: $query)
                    .focused($focused).submitLabel(.search)
                    .textInputAutocapitalization(.never).autocorrectionDisabled().stoatFont(16)
                    .onSubmit {
                        if matches.count == 1, let one = matches.first {
                            choose(one)
                        }
                    }
                    .accessibilityIdentifier("picker.query")
                if state.computers.count > 1 {
                    Menu {
                        Button(state.t("全部主机", "All hosts")) { host = nil }
                        ForEach(state.computers, id: \.self) { value in
                            Button(state.hostName(value)) { host = value }
                        }
                    } label: {
                        HStack(spacing: Spacing.detailGap) {
                            Text(host.map(state.hostName) ?? state.t("全部主机", "All hosts"))
                                .lineLimit(1).stoatFont(13)
                            StoatIcon("chevron-down", size: 14)
                        }.frame(maxWidth: 108, minHeight: Spacing.hit, alignment: .trailing)
                    }.foregroundStyle(Ink.muted)
                }
                ActionIcon("x", state.t("关闭", "Close"), "picker.close", size: 16) { dismiss() }
            }
            .padding(.leading, Spacing.blockGap).padding(.trailing, Spacing.detailGap).frame(minHeight: Spacing.settingsRow)
            Divider()
            if matches.isEmpty {
                ContentUnavailableView {
                    Text(recipient ? state.t("没有可用的收件人", "No available recipients") : state.t("没有匹配项", "No results"))
                        .stoatFont(16, .medium)
                }
            } else {
                ScrollView {
                    LazyVStack(spacing: 0, pinnedViews: [.sectionHeaders]) {
                        ForEach(matches.directories, id: \.self) { folder in
                            Section {
                                ForEach(matches.members(folder)) { item in
                                    SessionRow(
                                        session: item,
                                        current: item.id == (recipient ? state.recipient : state.active),
                                        navigation: false
                                    ) { choose(item) }
                                }
                            } header: {
                                HStack(spacing: Spacing.controlGap) {
                                    StoatIcon("folder-open", size: 16)
                                    Text(matches.title(folder)).stoatFont(13, .medium).truncationMode(.middle)
                                    if host == nil {
                                        Text("·  " + state.hostName(folder.host)).stoatFont(12)
                                    }
                                    Spacer(minLength: 0)
                                }
                                .lineLimit(1).foregroundStyle(Ink.muted)
                                .frame(minHeight: 36).padding(.horizontal, Spacing.gutter).background(Ink.surface)
                            }
                        }
                    }.padding(.vertical, Spacing.controlGap)
                }.scrollDismissesKeyboard(.interactively)
            }
            Divider()
            Text(state.t("\(matches.count) 个会话", "\(matches.count) sessions")).stoatFont(12)
                .foregroundStyle(Ink.muted)
                .frame(maxWidth: .infinity, minHeight: 36, alignment: .leading).padding(.horizontal, Spacing.gutter)
        }
        .onAppear {
            if case .search = mode {
                focused = true
            }
        }
    }

    private func choose(_ session: MobileSession) {
        if case let .recipient(originalID) = mode {
            guard store.state.active == originalID else { return }
            store.call("recipient", ["id": session.id, "expected": originalID])
        } else {
            store.call("select", ["id": session.id])
        }
        dismiss()
        selected()
    }
}
