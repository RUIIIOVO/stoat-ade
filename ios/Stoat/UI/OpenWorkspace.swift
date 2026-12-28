import SwiftUI

struct OpenWorkspace: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    @State private var host: String
    @State private var cwd: String
    @State private var kind: String?
    @State private var terminal = false
    let opened: () -> Void

    init(host: String, cwd: String, opened: @escaping () -> Void) {
        _host = State(initialValue: host)
        _cwd = State(initialValue: cwd.isEmpty ? "~" : cwd)
        self.opened = opened
    }

    private var state: MobileState {
        store.state
    }

    private var agents: [String] {
        state.agents(on: host)
    }

    private var selected: String? {
        if let kind, kind == "terminal" || agents.contains(kind) {
            return kind
        }
        return state.defaultAgent(on: host) ?? (state.available(host) ? "terminal" : nil)
    }

    var body: some View {
        ScrollView {
            SheetHeading(title: state.t("新建工作空间", "New workspace"))
            VStack(alignment: .leading, spacing: Spacing.fieldGap) {
                if state.computers.count > 1 {
                    VStack(alignment: .leading, spacing: Spacing.controlGap) {
                        Text(state.t("主机", "Host")).stoatFont()
                        Menu {
                            ForEach(state.computers, id: \.self) { item in
                                Button(state.hostName(item)) {
                                    if host != item {
                                        host = item
                                        kind = nil
                                        cwd = state.current?.host == item ? state.current?.cwd ?? "~" : "~"
                                    }
                                }.disabled(!state.available(item))
                            }
                        } label: { field(state.hostName(host)) }
                            .accessibilityIdentifier("open.host")
                    }
                }
                VStack(alignment: .leading, spacing: Spacing.controlGap) {
                    Text(state.t("工作目录", "Working directory")).stoatFont()
                    TextField("~", text: $cwd)
                        .stoatField().submitLabel(.done)
                        .accessibilityIdentifier("open.directory")
                }
                VStack(alignment: .leading, spacing: Spacing.controlGap) {
                    Text(state.t("打开方式", "Open with")).stoatFont()
                    Menu {
                        ForEach(agents + ["terminal"], id: \.self) { value in
                            Button { kind = value } label: { AgentMenuLabel(kind: value) }
                                .accessibilityIdentifier("open.kind.\(value)")
                        }
                    } label: {
                        field(
                            selected.map(state.kindLabel) ?? state.t("选择智能体或终端", "Choose an agent or terminal"),
                            kind: selected
                        )
                    }.accessibilityIdentifier("open.kind")
                    if let selected, selected != "terminal" {
                        Toggle(state.t("使用终端视图", "Open in terminal view"), isOn: $terminal)
                            .stoatFont().frame(minHeight: Spacing.hit).accessibilityIdentifier("open.terminal")
                    }
                }
                Button(state.t("打开", "Open")) {
                    guard let selected, !state.busy else { return }
                    let path = cwd.trimmingCharacters(in: .whitespacesAndNewlines)
                    store.call("open", ["host": host, "cwd": path.isEmpty ? "~" : path, "kind": selected,
                                        "terminal": terminal || selected == "terminal"])
                    dismiss()
                    opened()
                }
                .disabled(selected == nil || state.busy || !state.available(host))
                .buttonStyle(PrimaryButton(large: true)).accessibilityIdentifier("open.submit")
            }
            .padding(.horizontal, Spacing.dialogInset).padding(.bottom, Spacing.dialogInset)
        }
        .scrollBounceBehavior(.basedOnSize)
        .onAppear { terminal = state.prefs.startTerminal }.scrollDismissesKeyboard(.interactively)
    }

    private func field(_ label: String, kind: String? = nil) -> some View {
        HStack(spacing: Spacing.controlGap) {
            if let kind {
                AgentMark(kind: kind)
            }
            Text(label).lineLimit(1).stoatFont(16)
            Spacer(minLength: 0)
            StoatIcon("chevron-down", size: 14).foregroundStyle(Ink.muted)
        }.foregroundStyle(Ink.text).stoatField().contentShape(Rectangle())
    }
}
