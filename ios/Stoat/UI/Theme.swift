import SwiftUI

/// These values mirror design/tokens.css. The dynamic color provider also
/// resolves correctly inside UIKit views and sheets presented by SwiftUI.
enum Ink {
    static func color(_ light: Int, _ dark: Int) -> Color {
        Color(UIColor { traits in
            let rgb = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(
                red: CGFloat((rgb >> 16) & 255) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1
            )
        })
    }

    static let canvas = color(0xFFFFFF, 0x202226)
    static let surface = color(0xFFFFFF, 0x2B2E34)
    static let panel = color(0xF3F4F6, 0x16181B)
    static let soft = color(0xF7F8FA, 0x26292E)
    static let text = color(0x202227, 0xE4EAF2)
    static let muted = color(0x61656E, 0xA6B2C4)
    static let accent = color(0x246BD2, 0x89BCFF)
    static let selected = color(0xE7F0FF, 0x203958)
    static let message = color(0xEFF4FD, 0x233044)
    static let done = color(0x2879ED, 0x68AAFF)
    static let waiting = color(0xEEB516, 0xFFD052)
    static let error = color(0xC44746, 0xFF9490)
    static let positive = color(0x168065, 0x67CEAC)
    static let line = muted.opacity(0.14)
    static let outline = muted.opacity(0.24)
}

extension MobilePreferences {
    var chinese: Bool {
        switch language {
        case "zh": true
        case "en": false
        default: Locale.preferredLanguages.first?.hasPrefix("zh") ?? false
        }
    }

    func t(_ zh: String, _ en: String) -> String {
        chinese ? zh : en
    }
}

extension MobileState {
    func t(_ zh: String, _ en: String) -> String {
        prefs.t(zh, en)
    }

    var current: MobileSession? {
        sessions.first { $0.id == active }
    }

    var connected: Bool {
        connection == "connected"
    }

    func kindLabel(_ kind: String) -> String {
        switch kind {
        case "codex": "Codex"
        case "claude": "Claude Code"
        case "pi": "Pi"
        case "terminal": t("终端", "Terminal")
        default: kind
        }
    }

    func friendlyTitle(_ session: MobileSession) -> String {
        let name = session.title.isEmpty || session.title == session.kind ? kindLabel(session.kind) : session.title
        let matches = sessions.filter {
            $0.host == session.host && $0.cwd == session.cwd && $0.title == session.title
        }
        guard matches.count > 1, let index = matches.firstIndex(where: { $0.id == session.id }) else {
            return name
        }
        return "\(name) #\(index + 1)"
    }

    func stateLabel(_ session: MobileSession) -> String {
        guard session.online else { return t("已断开", "Disconnected") }
        switch session.status {
        case "running": return t("执行中", "Running")
        case "waiting": return t("等待输入", "Waiting for input")
        case "error": return t("出错", "Error")
        case "done": return t("已完成", "Completed")
        default: return ""
        }
    }

    func context(_ session: MobileSession) -> String {
        [session.host.isEmpty ? "" : hostName(session.host), kindLabel(session.kind), session.directory]
            .filter { !$0.isEmpty && $0 != session.title }
            .joined(separator: " · ")
    }
}

extension MobileSession {
    var directory: String {
        cwd.split(whereSeparator: { $0 == "/" || $0 == "\\" }).last.map(String.init) ?? cwd
    }
}

extension View {
    func stoatFont(_ size: CGFloat = 14, _ weight: Font.Weight = .regular) -> some View {
        modifier(ScaledText(points: size, weight: weight))
    }

    func stoatField() -> some View {
        padding(.horizontal, Spacing.fieldInset).padding(.vertical, Spacing.controlGap).frame(minHeight: Spacing.formHeight)
            .background(Ink.panel, in: .rect(cornerRadius: 8))
            .textInputAutocapitalization(.never).autocorrectionDisabled()
    }
}

private struct ScaledText: ViewModifier {
    @ScaledMetric private var size: CGFloat
    let weight: Font.Weight
    init(points: CGFloat, weight: Font.Weight) {
        _size = ScaledMetric(wrappedValue: points, relativeTo: .body)
        self.weight = weight
    }

    func body(content: Content) -> some View {
        content.font(.system(size: size, weight: weight))
    }
}

struct ActionIcon: View {
    let glyph: String
    let title: String
    let identifier: String
    let size: CGFloat
    let action: () -> Void

    init(_ glyph: String, _ title: String, _ identifier: String, size: CGFloat = 20, action: @escaping () -> Void) {
        self.glyph = glyph
        self.title = title
        self.identifier = identifier
        self.size = size
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            StoatIcon(glyph, size: size)
                .frame(width: Spacing.hit, height: Spacing.hit)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(Ink.muted)
        .accessibilityLabel(title)
        .accessibilityIdentifier(identifier)
    }
}

struct ActionLabel: View {
    let icon: String
    let title: String
    var color = Ink.muted
    var body: some View {
        HStack(spacing: Spacing.itemGap) {
            StoatIcon(icon, size: 20).foregroundStyle(color)
            Text(title).stoatFont().frame(maxWidth: .infinity, alignment: .leading)
        }.frame(minHeight: Spacing.hit).contentShape(Rectangle())
    }
}

struct PrimaryButton: ButtonStyle {
    var large = false
    @Environment(\.isEnabled) var enabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .stoatFont(large ? 16 : 14, .medium)
            .padding(.horizontal, Spacing.gutter).padding(.vertical, Spacing.controlGap)
            .frame(maxWidth: large ? .infinity : nil, minHeight: large ? Spacing.menuRow : Spacing.hit)
            .foregroundStyle(Ink.canvas)
            .background(Ink.accent, in: .rect(cornerRadius: large ? 12 : 8))
            .opacity(enabled ? (configuration.isPressed ? 0.8 : 1) : 0.5)
    }
}

/// iOS menus convert each row into a native action and retain Label's icon.
struct AgentMenuLabel: View {
    let kind: String
    @EnvironmentObject private var store: MobileStore

    var body: some View {
        Label {
            Text(store.state.kindLabel(kind))
        } icon: {
            Image(kind == "pi" ? "stoat-pi-active" : "stoat-" + kind)
                .renderingMode(kind == "pi" ? .original : .template)
        }
    }
}

struct DisclosureArrow: View {
    let expanded: Bool
    let size: CGFloat
    var sideways = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        StoatIcon("chevron-down", size: size)
            .rotationEffect(.degrees(sideways ? (expanded ? 0 : -90) : (expanded ? 180 : 0)))
            .animation(reduceMotion ? nil : .easeOut(duration: 0.12), value: expanded)
    }
}

struct AgentMark: View {
    let kind: String
    var selected = true
    var size: CGFloat = 20

    var body: some View {
        let glyph = ["codex", "claude", "pi", "terminal"].contains(kind) ? kind : "bot"
        let color = selected ? (kind == "claude" ? Ink.color(0xD97757, 0xD97757) : Ink.accent) : Ink.muted
        StoatIcon(selected && kind == "pi" ? "pi-active" : glyph, size: size)
            .foregroundStyle(color)
            .accessibilityHidden(true)
    }
}

struct SessionMark: View {
    let session: MobileSession
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        Group {
            if !session.online {
                StoatIcon("cloud-off", size: 16).foregroundStyle(Ink.muted)
            } else if session.status == "running" {
                if reduceMotion {
                    StoatIcon("loader-circle", size: 14).foregroundStyle(Ink.done)
                } else {
                    ProgressView().controlSize(.mini).tint(Ink.done)
                }
            } else if session.status == "waiting" {
                Circle().fill(Ink.waiting).frame(width: 8, height: 8)
            } else if session.unread, ["done", "error"].contains(session.status) {
                Circle().fill(session.status == "error" ? Ink.error : Ink.done).frame(width: 8, height: 8)
            }
        }.accessibilityHidden(true)
    }
}

struct SheetHeading: View {
    @EnvironmentObject private var store: MobileStore
    @Environment(\.dismiss) private var dismiss
    let title: String
    var body: some View {
        HStack(spacing: Spacing.controlGap) {
            Text(title).stoatFont(16, .semibold).frame(maxWidth: .infinity, alignment: .leading)
            ActionIcon("x", store.state.t("关闭", "Close"), "sheet.close", size: 16) { dismiss() }
        }.padding(.leading, Spacing.dialogInset).padding(.trailing, Spacing.controlGap).frame(minHeight: Spacing.bar)
    }
}
