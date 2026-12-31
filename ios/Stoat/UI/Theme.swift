import SwiftUI

/// Resolve the shared theme inside UIKit views and SwiftUI sheets.
enum Ink {
    static func color(_ pair: (light: Int, dark: Int)) -> Color {
        Color(UIColor { traits in
            let rgb = traits.userInterfaceStyle == .dark ? pair.dark : pair.light
            return UIColor(
                red: CGFloat((rgb >> 16) & 255) / 255, green: CGFloat((rgb >> 8) & 255) / 255,
                blue: CGFloat(rgb & 255) / 255, alpha: 1
            )
        })
    }

    static let canvas = color(ThemeColors.canvas)
    static let surface = color(ThemeColors.surface)
    static let panel = color(ThemeColors.panel)
    static let soft = color(ThemeColors.soft)
    static let text = color(ThemeColors.ink)
    static let muted = color(ThemeColors.muted)
    static let primary = color(ThemeColors.primary)
    static let onPrimary = color(ThemeColors.onPrimary)
    static let primaryPressed = color(ThemeColors.primaryPressed)
    static let accent = color(ThemeColors.accent)
    static let selected = color(ThemeColors.selected)
    static let message = color(ThemeColors.message)
    static let done = color(ThemeColors.statusDone)
    static let waiting = color(ThemeColors.statusWaiting)
    static let error = color(ThemeColors.negative)
    static let positive = color(ThemeColors.positive)
    static let claude = color(ThemeColors.claude)
    static let line = muted.opacity(ThemeColors.lineOpacity)
    static let outline = muted.opacity(ThemeColors.outlineOpacity)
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

/// System text styles follow Dynamic Type, including the different scaling curves for headings and captions.
enum StoatType {
    static let title = Font.title.weight(.semibold)
    static let action = Font.callout.weight(.medium)
    static let body = Font.callout
    static let detail = Font.subheadline
    static let caption = Font.footnote
    static let code = Font.custom("JetBrainsMono-Regular", size: 28, relativeTo: .title)
}

enum StoatMotion {
    // Match the desktop's short feedback and 8 pt page entrance. No spring on automatic changes.
    static let icon = Animation.easeOut(duration: 0.12)
    static let reveal = Animation.easeOut(duration: 0.165)
    static let page = Animation.easeOut(duration: 0.2)

    static func entrance(reduced: Bool, removal: AnyTransition = .opacity) -> AnyTransition {
        reduced ? .identity : .asymmetric(
            insertion: .offset(y: Spacing.controlGap).combined(with: .opacity),
            removal: removal
        )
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
            .foregroundStyle(Ink.onPrimary)
            .background(configuration.isPressed ? Ink.primaryPressed : Ink.primary, in: .rect(cornerRadius: large ? 12 : 8))
            .opacity(enabled ? 1 : 0.5)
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
            .animation(reduceMotion ? nil : StoatMotion.icon, value: expanded)
    }
}

struct AgentMark: View {
    let kind: String
    var selected = true
    var size: CGFloat = 20

    var body: some View {
        let glyph = ["codex", "claude", "pi", "terminal"].contains(kind) ? kind : "bot"
        let color = selected ? (kind == "claude" ? Ink.claude : Ink.accent) : Ink.muted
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
