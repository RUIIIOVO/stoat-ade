import SwiftUI

/// A small version of the desktop window. Only the display changes as pairing advances.
struct PairingGraphic: View {
    let stage: PairingStage
    let compact: Bool
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    private var glyph: String {
        switch stage {
        case .start: "qr-code"
        case .requesting, .connecting, .wait: "loader-circle"
        case .verify: "shield-check"
        case .confirm: "server"
        case .retry, .offline: "cloud-off"
        case .revoked, .unavailable: "unplug"
        case .expired: "key-round"
        }
    }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            HStack(spacing: 0) {
                sidebar
                ZStack {
                    if !reduceMotion && (stage == .requesting || stage == .connecting || stage == .wait) {
                        ProgressView().controlSize(.large).tint(Ink.accent).transition(.identity)
                    } else {
                        StoatIcon(glyph, size: 44)
                            .foregroundStyle(Ink.accent)
                            .id(glyph)
                            .transition(reduceMotion ? .identity : .asymmetric(
                                insertion: .scale(scale: 0.9).combined(with: .opacity),
                                removal: .identity
                            ))
                    }
                }
                .animation(reduceMotion ? nil : StoatMotion.icon, value: glyph)
                .frame(width: 108, height: 104)
                .background(Ink.surface, in: .rect(cornerRadius: 10))
                .padding(Spacing.detailGap)
            }
            .background(Ink.panel, in: .rect(cornerRadius: 14))
            .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(Ink.outline) }
            .padding(.trailing, 24).padding(.bottom, 16)

            ZStack {
                RoundedRectangle(cornerRadius: 13).fill(Ink.selected)
                    .overlay { RoundedRectangle(cornerRadius: 13).strokeBorder(Ink.accent, lineWidth: 2.5) }
                Capsule().fill(Ink.accent).frame(width: 14, height: 4)
                    .frame(maxHeight: .infinity, alignment: .top).padding(.top, 7)
                StoatIcon("stoat", size: 28)
                Capsule().fill(Ink.accent.opacity(0.65)).frame(width: 16, height: 2)
                    .frame(maxHeight: .infinity, alignment: .bottom).padding(.bottom, 7)
            }
            .frame(width: 48, height: 88)
            .background(Ink.canvas, in: .rect(cornerRadius: 13).inset(by: -3))
        }
        .scaleEffect(compact ? 0.75 : 1)
        .frame(height: compact ? 96 : 128)
        .accessibilityHidden(true)
        .allowsHitTesting(false)
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: Spacing.controlGap) {
            HStack(spacing: 3) {
                ForEach(0..<3) { _ in Circle().frame(width: 5, height: 5) }
            }
            .foregroundStyle(Ink.muted.opacity(0.45))
            .padding(.leading, 6).padding(.vertical, 6)
            ForEach(["sliders", "terminal", "smartphone"], id: \.self) { icon in
                let active = icon == "smartphone"
                HStack(spacing: Spacing.detailGap) {
                    StoatIcon(icon, size: 12)
                    Capsule().frame(width: 20, height: 3).opacity(0.6)
                }
                .foregroundStyle(active ? Ink.accent : Ink.muted.opacity(0.5))
                .frame(width: 48, height: 18)
                .background(active ? Ink.selected : Color.clear, in: .rect(cornerRadius: 5))
            }
        }
        .padding(.leading, Spacing.controlGap)
    }
}
