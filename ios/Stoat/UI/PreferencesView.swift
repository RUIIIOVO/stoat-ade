import SwiftUI

struct PreferencesView: View {
    enum Page: String { case list, general, appearance, terminal, agents, connection, sync }

    @EnvironmentObject private var store: MobileStore
    @State private var page = Page.list
    @State private var confirm = false
    let close: () -> Void
    private var state: MobileState {
        store.state
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: Spacing.detailGap) {
                ActionIcon("chevron-left", state.t("返回", "Back"), "settings.back") {
                    if page == .list {
                        close()
                    } else {
                        page = .list
                    }
                }
                Text(title(page)).stoatFont(18, .semibold)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .accessibilityIdentifier("settings.title.\(page.rawValue)")
                    .accessibilityAddTraits(.isHeader)
            }.padding(.horizontal, Spacing.controlGap).frame(minHeight: Spacing.settingsRow)
            ScrollView {
                VStack(alignment: .leading, spacing: Spacing.settingsGap) {
                    switch page {
                    case .list: categories
                    case .general: general
                    case .appearance: appearance
                    case .terminal: terminal
                    case .agents: agents
                    case .sync: SyncSettings()
                    case .connection: connection
                    }
                }
                .padding(.top, Spacing.blockGap).padding(.bottom, Spacing.sectionGap).padding(.horizontal, Spacing.gutter)
                .frame(maxWidth: Spacing.settingsWidth + 2 * Spacing.gutter).frame(maxWidth: .infinity)
            }
            .id(page)
        }
        .alert(state.t("移除这台电脑？", "Forget this computer?"), isPresented: $confirm) {
            Button(state.t("移除", "Forget"), role: .destructive) {
                store.call("forget")
                close()
            }
            Button(state.t("取消", "Cancel"), role: .cancel) {}
        } message: {
            Text(state.t("这台设备将删除配对凭据。电脑上的会话会继续运行。",
                         "This device will remove its pairing key. Sessions on the computer will continue running."))
        }
    }

    private func title(_ page: Page) -> String {
        switch page {
        case .list: state.t("设置", "Settings")
        case .general: state.t("通用", "General")
        case .appearance: state.t("外观", "Appearance")
        case .terminal: state.t("终端", "Terminal")
        case .agents: state.t("智能体", "Agents")
        case .sync: state.t("配置同步", "Settings sync")
        case .connection: state.t("电脑连接", "Computer")
        }
    }

    private func link(_ target: Page, _ glyph: String) -> some View {
        Button { page = target } label: {
            HStack(spacing: Spacing.controlGap) {
                ActionLabel(icon: glyph, title: title(target))
                StoatIcon("chevron-right", size: 14).foregroundStyle(Ink.muted)
            }
            .padding(.horizontal, Spacing.detailGap).contentShape(Rectangle())
        }
        .buttonStyle(.plain).accessibilityIdentifier("settings.\(target.rawValue)")
    }

    @ViewBuilder private var categories: some View {
        section(state.t("偏好设置", "Preferences"), card: false) {
            link(.general, "sliders")
            link(.appearance, "palette")
            link(.terminal, "terminal")
            link(.agents, "bot")
        }
        section(state.t("连接", "Connection"), card: false) {
            link(.sync, "rotate-ccw")
            link(.connection, "monitor")
        }
    }

    private func section(_ title: String, card: Bool = true, @ViewBuilder content: () -> some View) -> some View {
        VStack(alignment: .leading, spacing: Spacing.controlGap) {
            Text(title).stoatFont(13, .semibold).foregroundStyle(Ink.muted)
                .frame(minHeight: 20).accessibilityAddTraits(.isHeader)
            VStack(alignment: .leading, spacing: 0, content: content)
                .padding(.horizontal, card ? Spacing.settingsInset : 0)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(card ? Ink.soft : Color.clear, in: .rect(cornerRadius: 12))
        }
    }

    private func binding<Value>(_ key: WritableKeyPath<MobilePreferences, Value>) -> Binding<Value> {
        Binding(get: { store.state.prefs[keyPath: key] }, set: { value in
            var updated = store.state.prefs
            updated[keyPath: key] = value
            store.save(updated)
        })
    }

    @ViewBuilder private var general: some View {
        section(state.t("界面", "Interface")) {
            let choices = ["auto", "zh", "en"]
            let names = [state.t("跟随系统", "System"), "简体中文", "English"]
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("语言", "Language")).stoatFont()
                Spacer(minLength: 0)
                Menu {
                    ForEach(choices.indices, id: \.self) { i in
                        Button(names[i]) { binding(\.language).wrappedValue = choices[i] }
                            .accessibilityIdentifier("language.\(choices[i])")
                    }
                } label: {
                    HStack(spacing: Spacing.detailGap) {
                        Text(names[choices.firstIndex(of: state.prefs.language) ?? 0]).stoatFont()
                        Spacer(minLength: 0)
                        StoatIcon("chevron-down", size: 14).foregroundStyle(Ink.muted)
                    }
                    .padding(.horizontal, Spacing.itemGap).frame(width: Spacing.settingsField).frame(minHeight: Spacing.hit)
                    .background(Ink.surface, in: .rect(cornerRadius: 8))
                    .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line) }
                    .foregroundStyle(Ink.text)
                }.accessibilityIdentifier("settings.language")
            }.frame(minHeight: Spacing.settingsRow)
        }
        section(state.t("工作空间", "Workspace")) {
            Toggle(state.t("恢复上次工作区", "Restore workspace"), isOn: binding(\.restore))
                .stoatFont().frame(minHeight: Spacing.settingsRow).accessibilityIdentifier("settings.restore")
            Divider()
            Toggle(state.t("关闭运行中任务前确认", "Confirm before closing a running task"), isOn: binding(\.confirm))
                .stoatFont().frame(minHeight: Spacing.settingsRow).accessibilityIdentifier("settings.confirm")
        }
        section(state.t("对话", "Chat")) {
            Toggle(state.t("按回车键发送", "Send with Return"), isOn: binding(\.sendOnEnter))
                .stoatFont().frame(minHeight: Spacing.settingsRow).accessibilityIdentifier("settings.sendOnEnter")
        }
    }

    private func fontRow(_ title: String, _ key: WritableKeyPath<MobilePreferences, Int>, _ id: String) -> some View {
        let value = binding(key)
        return HStack(spacing: Spacing.controlGap) {
            Text(title).stoatFont()
            Spacer(minLength: 0)
            HStack(spacing: 0) {
                ActionIcon("minus", state.t("减小字号", "Decrease text size"), id + ".decrease", size: 16) {
                    value.wrappedValue -= 1
                }
                .disabled(value.wrappedValue <= (id == "terminalSize" ? 10 : 12))
                Text(String(value.wrappedValue)).stoatFont().monospacedDigit().frame(width: 40)
                ActionIcon("plus", state.t("增大字号", "Increase text size"), id + ".increase", size: 16) {
                    value.wrappedValue += 1
                }
                .disabled(value.wrappedValue >= (id == "terminalSize" ? 22 : 24))
            }.background(Ink.surface, in: .rect(cornerRadius: 8))
                .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line) }
        }.frame(minHeight: Spacing.settingsRow)
    }

    @ViewBuilder private var appearance: some View {
        section(state.t("主题", "Theme"), card: false) {
            HStack(alignment: .top, spacing: Spacing.itemGap) {
                sample("auto", state.t("跟随系统", "System"))
                sample("light", state.t("浅色", "Light"))
                sample("dark", state.t("深色", "Dark"))
            }
        }
        section(state.t("对话", "Chat")) {
            fontRow(state.t("对话字号", "Conversation size"), \.chatSize, "chatSize")
            Text(state.t("新窗格沿用当前主机和目录。", "New panes use the same host and directory."))
                .stoatFont(CGFloat(state.prefs.chatSize)).padding(Spacing.itemGap)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Ink.surface, in: .rect(cornerRadius: 8))
                .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line) }
                .padding(.bottom, Spacing.itemGap)
        }
    }

    private func dropdown(_ title: String, id: String, kind: String? = nil, @ViewBuilder options: () -> some View) -> some View {
        Menu(content: options) {
            HStack(spacing: Spacing.controlGap) {
                if let kind { AgentMark(kind: kind) }
                Text(title).stoatFont().lineLimit(1).minimumScaleFactor(0.85)
                Spacer(minLength: 0)
                StoatIcon("chevron-down", size: 14).foregroundStyle(Ink.muted)
            }
            .padding(.horizontal, Spacing.fieldInset).frame(width: kind == nil ? Spacing.settingsField : Spacing.agentField, height: Spacing.formHeight)
            .background(Ink.surface, in: .rect(cornerRadius: 8))
            .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line) }
            .foregroundStyle(Ink.text)
        }.accessibilityIdentifier(id)
    }

    @ViewBuilder private var agents: some View {
        section(state.t("新对话", "New chat")) {
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("默认视图", "Default view")).stoatFont()
                Spacer(minLength: 0)
                let terminal = state.t("终端", "Terminal")
                let chat = state.t("图形对话", "Chat")
                dropdown(state.prefs.startTerminal ? terminal : chat, id: "agents.view") {
                    Button(chat) { binding(\.startTerminal).wrappedValue = false }
                    Button(terminal) { binding(\.startTerminal).wrappedValue = true }
                }
            }.frame(minHeight: Spacing.settingsRow)
        }
        section(state.t("各主机的默认智能体", "Default agent by host")) {
            if state.hosts.isEmpty {
                Text(state.t("连接电脑后可选择默认智能体。", "Connect a computer to choose an agent."))
                    .stoatFont().foregroundStyle(Ink.muted).frame(minHeight: Spacing.settingsRow)
            }
            ForEach(state.hosts) { host in
                if host.id != state.hosts.first?.id {
                    Divider()
                }
                let selected = state.prefs.defaultAgents[host.name] ?? host.defaultAgent
                HStack(spacing: Spacing.controlGap) {
                    Text(state.hostName(host.name)).stoatFont().lineLimit(2).truncationMode(.middle)
                    Spacer(minLength: 0)
                    let fallback = state.t("跟随电脑", "Use desktop")
                    dropdown(selected.map(state.kindLabel) ?? fallback, id: "agents.host." + host.name, kind: selected ?? "bot") {
                        Button(fallback) { setAgent(nil, on: host) }
                        ForEach(host.agents, id: \.self) { name in
                            Button { setAgent(name, on: host) } label: { AgentMenuLabel(kind: name) }
                        }
                    }.disabled(!host.online)
                }.frame(minHeight: Spacing.settingsRow)
            }
        }
    }

    private func setAgent(_ name: String?, on host: MobileHost) {
        var updated = state.prefs
        updated.defaultAgents[host.name] = name
        store.save(updated)
    }

    @ViewBuilder private var terminal: some View {
        section(state.t("字体", "Font")) {
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("终端字体", "Terminal font")).stoatFont()
                Spacer(minLength: Spacing.itemGap)
                Text("JetBrains Mono").font(.custom("JetBrainsMono-Regular", size: 14, relativeTo: .body))
            }.frame(minHeight: Spacing.settingsRow)
            Divider()
            fontRow(state.t("字号", "Font size"), \.terminalSize, "terminalSize")
            Divider()
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("行高", "Line height")).stoatFont()
                Spacer(minLength: 0)
                dropdown(String(state.prefs.lineHeight), id: "terminal.height") {
                    ForEach([1.25, 1.5, 1.75], id: \.self) { value in
                        Button(String(value)) { binding(\.lineHeight).wrappedValue = value }
                    }
                }
            }.frame(minHeight: Spacing.settingsRow)
            Divider()
            Toggle(state.t("连字", "Ligatures"), isOn: binding(\.ligatures))
                .stoatFont().frame(minHeight: Spacing.settingsRow).accessibilityIdentifier("terminal.ligatures")
        }
        section(state.t("光标", "Cursor")) {
            HStack(spacing: Spacing.controlGap) {
                Text(state.t("形状", "Shape")).stoatFont()
                Spacer(minLength: 0)
                let shapes = ["block", "bar", "underline"]
                let labels = [state.t("方块", "Block"), state.t("竖线", "Bar"), state.t("下划线", "Underline")]
                dropdown(labels[shapes.firstIndex(of: state.prefs.cursor) ?? 0], id: "terminal.cursor") {
                    ForEach(shapes.indices, id: \.self) { i in
                        Button(labels[i]) { binding(\.cursor).wrappedValue = shapes[i] }
                            .accessibilityIdentifier("cursor." + shapes[i])
                    }
                }
            }.frame(minHeight: Spacing.settingsRow)
            let sample = "❯ git status --short\n0O  1lI  =>  !=  <= "
            TerminalText(text: sample, runs: [], cursor: sample.utf16.count - 1, prefs: state.prefs)
                .allowsHitTesting(false)
                .padding(Spacing.itemGap).frame(maxWidth: .infinity, alignment: .leading)
                .background(Ink.surface, in: .rect(cornerRadius: 8))
                .overlay { RoundedRectangle(cornerRadius: 8).strokeBorder(Ink.line) }
                .padding(.bottom, Spacing.itemGap)
        }
    }

    private func sample(_ theme: String, _ name: String) -> some View {
        let selected = theme == state.prefs.theme
        return Button { binding(\.theme).wrappedValue = theme } label: {
            VStack(spacing: Spacing.controlGap) {
                ThemeSample(theme: theme)
                    .frame(height: 72)
                    .overlay {
                        if selected {
                            RoundedRectangle(cornerRadius: 15).inset(by: -3)
                                .stroke(Ink.accent, lineWidth: 2)
                        }
                    }
                Text(name).stoatFont(13, selected ? .semibold : .regular)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(selected ? Ink.accent : Ink.text)
                    .frame(minHeight: 20)
            }.contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("theme.\(theme)")
    }

    @ViewBuilder private var connection: some View {
        if ["unpaired", "revoked", "relay_confirmation"].contains(state.connection) {
            section(state.t("配对", "Pairing")) {
                Button { close() } label: {
                    ActionLabel(icon: "scan-qr", title: state.t("连接电脑", "Connect to computer"), color: Ink.accent)
                        .frame(minHeight: Spacing.settingsRow)
                }.buttonStyle(.plain)
            }
        } else {
            section(state.t("我的电脑", "My computer")) {
                HStack(spacing: Spacing.itemGap) {
                    StoatIcon("monitor", size: 20).foregroundStyle(Ink.muted)
                    Text(state.computer.isEmpty ? "Stoat" : state.computer).stoatFont().lineLimit(2)
                    Spacer(minLength: 0)
                    Text(state.connected ? state.t("已连接", "Connected") : state.t("已断开", "Disconnected"))
                        .stoatFont(13).foregroundStyle(Ink.muted)
                }.frame(minHeight: Spacing.settingsRow)
                Divider()
                Button {
                    store.call(state.connected ? "disconnect" : "reconnect")
                    close()
                } label: {
                    ActionLabel(icon: state.connected ? "unplug" : "link", title: state.connected ?
                        state.t("断开连接", "Disconnect") : state.t("重新连接", "Reconnect"))
                        .frame(minHeight: Spacing.settingsRow)
                }.buttonStyle(.plain)
                    .accessibilityIdentifier(state.connected ? "connection.disconnect" : "connection.reconnect")
                Divider()
                Button { confirm = true } label: {
                    ActionLabel(icon: "trash", title: state.t("移除电脑", "Forget computer"), color: Ink.error)
                        .foregroundStyle(Ink.error).frame(minHeight: Spacing.settingsRow)
                }.buttonStyle(.plain).accessibilityIdentifier("connection.forget")
            }
        }
        if !state.relayUrl.isEmpty || ["unpaired", "revoked", "relay_confirmation"].contains(state.connection) {
            section(state.t("自定义中继", "Custom relay")) {
                RelayControl().padding(.vertical, Spacing.controlGap)
            }
        }
    }
}

private struct ThemeSample: View {
    let theme: String
    var body: some View {
        let light = Color(red: 0.945, green: 0.957, blue: 0.973)
        let dark = Color(red: 0.11, green: 0.13, blue: 0.155)
        Canvas { context, size in
            let frame = CGRect(origin: .zero, size: size)
            context.fill(Path(frame), with: .color(theme == "dark" ? dark : light))
            if theme == "auto" {
                var edge = Path()
                edge.move(to: CGPoint(x: frame.midX + 12, y: 0))
                edge.addLine(to: CGPoint(x: frame.maxX, y: 0))
                edge.addLine(to: CGPoint(x: frame.maxX, y: frame.maxY))
                edge.addLine(to: CGPoint(x: frame.midX - 12, y: frame.maxY))
                edge.closeSubpath()
                context.fill(edge, with: .color(dark))
            }
            let color = theme == "dark" ? Color.white : theme == "light" ? Color.black : Color.gray
            for (x, y, w, h, opacity) in [
                (0.06, 0.12, 0.24, 0.76, 0.11),
                (0.37, 0.24, 0.46, 0.08, 0.68),
                (0.37, 0.42, 0.32, 0.08, 0.28),
            ] {
                let item = CGRect(x: size.width * x, y: size.height * y, width: size.width * w, height: size.height * h)
                context.fill(Path(roundedRect: item, cornerRadius: 4), with: .color(color.opacity(opacity)))
            }
        }.clipShape(.rect(cornerRadius: 12))
    }
}

private struct SyncSettings: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.openURL) private var openURL
    @State private var json = ""
    private var state: MobileState { store.state }
    private var version: UInt64 { state.syncVersion ?? 0 }
    private var status: String { state.syncStatus ?? "" }
    private var preview: String { state.syncPreview ?? "" }

    private func act(_ action: String, _ value: String = "") {
        store.call("sync_settings", ["action": action, "value": value])
    }

    private var message: String {
        switch status {
        case "busy": state.t("正在同步…", "Syncing…")
        case "uploaded": state.t("已上传加密配置", "Encrypted settings uploaded")
        case "applied": state.t("设置已应用", "Settings applied")
        case "conflict": state.t("云端已更新，请下载后核对。", "Cloud copy changed. Download to review.")
        case "missing": state.t("云端暂无配置。", "No cloud copy yet.")
        case "code": state.t("登录已过期，请重新登录。", "Sign in again.")
        case "invalid": state.t("配置无效或版本不兼容。", "Invalid or incompatible settings.")
        case "offline", "limited": state.t("同步服务暂时不可用，请稍后重试。", "Sync unavailable. Try again later.")
        default: ""
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: Spacing.itemGap) {
            Text(state.t("Stoat 云同步", "Stoat Sync")).stoatFont(17, .semibold)
            Text(state.t("在浏览器中登录。仅同步语言、外观、字体、终端显示和默认视图。配对与主机信息留在本机。",
                         "Sign in with your browser. Sync language, appearance, fonts, terminal display and default view. Pairing and hosts stay local."))
                .stoatFont(14).foregroundStyle(Ink.muted)
            if let link = state.syncLogin, link.hasPrefix("https://api.stoatade.com/login?request="), let url = URL(string: link) {
                Text(state.t("浏览器核对码  ", "Browser code  ") + (state.syncCheck ?? ""))
                Link(state.t("打开登录页", "Open sign-in"), destination: url)
                Button(state.t("取消", "Cancel")) { act("logout") }
            } else if state.syncSignedIn != true && preview.isEmpty {
                Button(state.t("登录或注册", "Sign in or register")) { act("login") }
            } else if state.syncSignedIn == true {
                Text(state.t("已登录 · v", "Signed in · v") + String(version))
                if preview.isEmpty {
                    Button(state.t("上传本机设置", "Upload local settings")) { act("upload") }.disabled(state.syncReady != true)
                    Button(state.t("下载并预览", "Download and review")) { act("download") }
                }
                Button(state.t("退出登录", "Sign out")) { act("logout") }
            }
            if !message.isEmpty { Text(message).stoatFont(14) }
            Divider()
            if status == "login" {
                EmptyView()
            } else if preview.isEmpty {
                Button(state.t("导出 JSON", "Export JSON")) { act("export") }
                TextField(state.t("粘贴设置 JSON", "Paste settings JSON"), text: $json, axis: .vertical)
                    .lineLimit(1...4).textFieldStyle(.roundedBorder).autocorrectionDisabled()
                Button(state.t("预览导入", "Review import")) { act("import", json); json = "" }
                    .disabled(json.isEmpty || json.utf8.count > 16384)
            } else {
                Text(preview).font(.system(size: 13, design: .monospaced)).textSelection(.enabled)
                if status == "export" {
                    Button(state.t("复制 JSON", "Copy JSON")) { UIPasteboard.general.string = preview }
                } else {
                    Button(state.t("替换本机偏好", "Replace local preferences")) { act("apply") }
                    if status == "preview" {
                        Button(state.t("保留本机设置", "Keep local settings")) { act("keep") }
                    }
                }
                Button(state.t("关闭", "Close")) { act("cancel") }
            }
        }
        .onChange(of: state.syncLogin) { _, link in
            if let link, link.hasPrefix("https://api.stoatade.com/login?request="), let url = URL(string: link) { openURL(url) }
        }
        .buttonStyle(.bordered).disabled(status == "busy")
        .padding(Spacing.settingsInset).frame(maxWidth: .infinity, alignment: .leading)
        .background(Ink.soft, in: .rect(cornerRadius: 12))
    }
}
