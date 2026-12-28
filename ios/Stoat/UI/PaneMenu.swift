import SwiftUI

/// Tap a direction to create a real sibling on the computer. Neither opening
/// this sheet nor canceling it sends a command.
struct PaneMenu: View {
    let host: String
    let cwd: String
    let source: MobileSession?
    let opened: () -> Void
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    private var state: MobileState {
        store.state
    }

    private var split: Bool {
        source != nil
    }

    private let kinds = ["codex", "claude", "pi", "terminal"]

    private func available(_ kind: String) -> Bool {
        guard !state.busy, state.connected, state.available(host) else { return false }
        let agents = state.hosts.first(where: { $0.name == host })?.agents ?? state.agents
        return kind == "terminal" || agents.contains(kind)
    }

    var body: some View {
        ScrollView {
            controls
                .frame(maxWidth: .infinity)
        }
        .scrollBounceBehavior(.basedOnSize)
        .presentationDetents([.height(split ? 248 : 222), .large])
    }

    private var controls: some View {
        VStack(spacing: 0) {
            if split {
                HStack(spacing: Spacing.detailGap) {
                    Text(state.t("分屏", "Split")).frame(maxWidth: .infinity, alignment: .leading)
                    Text(state.t("向右", "Right")).frame(width: Spacing.hit)
                    Text(state.t("向下", "Down")).frame(width: Spacing.hit)
                }
                .foregroundStyle(Ink.muted).stoatFont(12, .medium)
                .padding(.leading, Spacing.itemGap).frame(height: 40)
            }
            ForEach(kinds, id: \.self) { kind in
                if !split, kind == "terminal" {
                    Divider().padding(.horizontal, Spacing.controlGap).padding(.vertical, Spacing.detailGap)
                }
                HStack(spacing: Spacing.detailGap) {
                    let label = HStack(spacing: Spacing.itemGap) {
                        AgentMark(kind: kind, selected: false)
                        Text(state.kindLabel(kind)).stoatFont()
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }.padding(.leading, Spacing.itemGap).frame(minHeight: Spacing.hit).contentShape(Rectangle())
                    if let source {
                        label
                        direction("right", glyph: "columns-2", kind: kind, source: source)
                        direction("down", glyph: "rows", kind: kind, source: source)
                    } else {
                        Button {
                            guard available(kind) else { return }
                            store.call("open", ["host": host, "cwd": cwd, "kind": kind,
                                                "terminal": kind == "terminal" || state.prefs.startTerminal])
                            dismiss()
                            opened()
                        } label: { label }
                            .buttonStyle(.plain)
                            .accessibilityIdentifier("quick." + kind)
                    }
                }
                .disabled(!available(kind))
                .opacity(available(kind) ? 1 : 0.45)
            }
        }
        .padding(.horizontal, Spacing.itemGap).padding(.vertical, Spacing.itemGap)
        .frame(maxWidth: 440)
        .background(Ink.surface, in: .rect(cornerRadius: 20))
        .overlay { RoundedRectangle(cornerRadius: 20).strokeBorder(Ink.line) }
        .padding(.horizontal, Spacing.itemGap).padding(.bottom, Spacing.itemGap)
    }

    private func direction(_ axis: String, glyph: String, kind: String, source: MobileSession) -> some View {
        let direction = axis == "right" ? state.t("向右分屏", "Split right") : state.t("向下分屏", "Split down")
        return ActionIcon(glyph, state.kindLabel(kind) + " · " + direction, "split.\(kind).\(axis)", size: 18) {
            guard store.state.active == source.id, available(kind) else { return }
            store.call("split", ["expected": source.id, "kind": kind, "axis": axis])
            dismiss()
            opened()
        }
    }
}
