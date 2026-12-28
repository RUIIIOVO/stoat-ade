import SwiftUI

struct TerminalView: View {
    @EnvironmentObject private var store: MobileStore
    let session: MobileSession
    @State private var focused = false
    @State private var control = false
    @State private var followsOutput = true
    @State private var initialPaint = true
    @Environment(\.dynamicTypeSize) private var typeSize

    private var state: MobileState {
        store.state
    }

    private var font: UIFont {
        let size = CGFloat(state.prefs.terminalSize)
        return UIFont(name: "JetBrainsMono-Regular", size: size) ?? .monospacedSystemFont(
            ofSize: size,
            weight: .regular
        )
    }

    var body: some View {
        VStack(spacing: 0) {
            GeometryReader { viewport in
                let cell = ("M" as NSString).size(withAttributes: [.font: font]).width
                let lineHeight = TerminalText.height(state.prefs)
                let columns = max(12, Int((viewport.size.width - 32) / max(cell, 1)))
                let rows = max(4, Int((viewport.size.height - 24) / lineHeight))
                ScrollViewReader { proxy in
                    ScrollView {
                        VStack(alignment: .leading, spacing: 0) {
                            TerminalText(text: state.screen, runs: state.runs,
                                         cursor: state.cursor, prefs: state.prefs)
                                .frame(maxWidth: .infinity, alignment: .leading)
                            Color.clear.frame(height: 1).id("terminal-end")
                                .onGeometryChange(for: Bool.self) { marker in
                                    marker.frame(in: .scrollView).minY < viewport.size.height + 24
                                } action: { followsOutput = $0 }
                        }
                        .frame(minHeight: max(0, viewport.size.height - 24), alignment: .topLeading)
                        .padding(.horizontal, Spacing.gutter).padding(.vertical, Spacing.itemGap)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            if state.terminalReady {
                                focused = true
                            }
                        }
                    }
                    .scrollDismissesKeyboard(.interactively)
                    .onAppear { proxy.scrollTo("terminal-end", anchor: .bottom) }
                    .onChange(of: state.screen) { _, value in
                        guard initialPaint || followsOutput || focused else { return }
                        if !value.isEmpty {
                            initialPaint = false
                        }
                        DispatchQueue.main.async { proxy.scrollTo("terminal-end", anchor: .bottom) }
                    }
                    .onChange(of: viewport.size.height) { _, _ in
                        if focused || followsOutput {
                            DispatchQueue.main.async { proxy.scrollTo("terminal-end", anchor: .bottom) }
                        }
                    }
                    .overlay(alignment: .bottomTrailing) {
                        if !followsOutput {
                            ActionIcon("arrow-down", state.t("跳到末尾", "Jump to bottom"), "terminal.bottom") {
                                followsOutput = true
                                proxy.scrollTo("terminal-end", anchor: .bottom)
                            }
                            .background(Ink.surface, in: Circle()).shadow(color: .black.opacity(0.1), radius: 4)
                            .padding(Spacing.itemGap)
                        }
                    }
                }
                .task(id: "\(session.id):\(columns)x\(rows)") {
                    try? await Task.sleep(for: .milliseconds(120))
                    guard !Task.isCancelled, store.state.active == session.id else { return }
                    store.call("resize", ["cols": columns, "rows": rows, "expected": session.id])
                }
            }
            .background(alignment: .bottomLeading) {
                if state.terminalReady {
                    TerminalKeyboard(isFocused: $focused, onText: type)
                }
            }
            if state.terminalReady {
                controls
            } else {
                HStack(spacing: Spacing.controlGap) {
                    ProgressView().controlSize(.small)
                    Text(state.t("正在连接终端…", "Connecting to terminal…")).stoatFont(13)
                }
                .foregroundStyle(Ink.muted)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(Ink.soft)
            }
        }
        .onChange(of: state.terminalReady) { _, ready in
            if !ready {
                focused = false; control = false
            }
        }
        .onDisappear { focused = false }
    }

    private var controls: some View {
        HStack(spacing: 0) {
            GeometryReader { space in
                let width = max(44, space.size.width - 8)
                let visible = max(1, min(9, Int(width / 44)))
                let slot = min(64, width / CGFloat(visible))
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 0) {
                        key("Esc", "esc", "\u{1b}").frame(width: slot)
                        Button {
                            control.toggle()
                            if control {
                                focused = true
                            }
                        } label: {
                            Text("Ctrl")
                                .stoatFont(13, .medium)
                                .frame(width: 44, height: 36)
                                .foregroundStyle(control ? Ink.accent : Ink.text)
                                .background(control ? Ink.selected : Color.clear, in: .rect(cornerRadius: 8))
                                .frame(height: 44).contentShape(Rectangle())
                        }
                        .frame(width: slot)
                        .accessibilityIdentifier("terminal.ctrl")
                        .accessibilityAddTraits(control ? .isSelected : [])
                        key("Tab", "tab", "\t").frame(width: slot)
                        ActionIcon("arrow-left", state.t("向左", "Left"), "terminal.left", size: 18) { write("\u{1b}[D") }.frame(width: slot)
                        ActionIcon("arrow-up", state.t("向上", "Up"), "terminal.up", size: 18) { write("\u{1b}[A") }.frame(width: slot)
                        ActionIcon("arrow-down", state.t("向下", "Down"), "terminal.down", size: 18) { write("\u{1b}[B") }.frame(width: slot)
                        ActionIcon("arrow-right", state.t("向右", "Right"), "terminal.right", size: 18) { write("\u{1b}[C") }.frame(width: slot)
                        key("Enter", "enter", "\r").frame(width: slot)
                        key("Ctrl+C", "interrupt", "\u{3}").frame(width: slot)
                    }
                    .scrollTargetLayout()
                }
                .scrollTargetBehavior(.viewAligned)
                .padding(.horizontal, Spacing.detailGap)
                .frame(maxHeight: .infinity)
            }
            Divider().frame(height: 24)
            ActionIcon(focused ? "chevron-down" : "keyboard",
                       focused ? state.t("收起键盘", "Hide keyboard") : state.t("显示键盘", "Show keyboard"),
                       "terminal.keyboard") { focused.toggle() }
                .padding(.trailing, Spacing.controlGap)
        }
        .frame(height: 48)
        .buttonStyle(.plain)
        .background(Ink.soft)
        .overlay(alignment: .top) { Rectangle().fill(Ink.line).frame(height: 1) }
    }

    private func key(_ title: String, _ id: String, _ text: String) -> some View {
        Button { write(text) } label: {
            Text(title).stoatFont(13, .medium).lineLimit(1).minimumScaleFactor(0.8)
                .frame(width: Spacing.hit, height: Spacing.hit).contentShape(Rectangle())
        }.accessibilityIdentifier("terminal.\(id)")
    }

    private func type(_ value: String) {
        if control, value.utf8.count == 1, let ascii = value.uppercased().utf8.first, (64 ... 95).contains(ascii) {
            write(String(Unicode.Scalar(ascii - 64)))
        } else {
            write(value)
        }
    }

    private func write(_ value: String) {
        guard store.state.active == session.id, store.state.terminalReady, store.state.connected else { return }
        control = false
        followsOutput = true
        store.call("write", ["text": value, "expected": session.id])
    }
}
