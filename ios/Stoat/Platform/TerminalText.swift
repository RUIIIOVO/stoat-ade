import CoreText
import SwiftUI
import UIKit

/// Coordinates from the VT parser are half-open UTF-16 ranges, including
/// spaces and scrollback. Do not trim or normalize the terminal's text.
struct TerminalText: UIViewRepresentable {
    let text: String
    let runs: [TerminalRun]
    let cursor: Int
    let prefs: MobilePreferences
    @Environment(\.colorScheme) private var scheme

    static func font(_ prefs: MobilePreferences) -> UIFont {
        let size = CGFloat(prefs.terminalSize)
        let base = UIFont(name: "JetBrainsMono-Regular", size: size) ?? .monospacedSystemFont(ofSize: size, weight: .regular)
        // JetBrains Mono draws programming ligatures with OpenType calt.
        let features: [[UIFontDescriptor.FeatureKey: Int]] = [
            [.type: kContextualAlternatesType,
             .selector: prefs.ligatures ? kContextualAlternatesOnSelector : kContextualAlternatesOffSelector],
            [.type: kLigaturesType,
             .selector: prefs.ligatures ? kCommonLigaturesOnSelector : kCommonLigaturesOffSelector],
        ]
        return UIFont(descriptor: base.fontDescriptor.addingAttributes([.featureSettings: features]), size: size)
    }

    static func height(_ prefs: MobilePreferences) -> CGFloat {
        max(1, CGFloat(prefs.terminalSize) * CGFloat(prefs.lineHeight))
    }

    private static func color(_ value: Int, default fallback: UIColor) -> UIColor {
        guard (0 ... 0xFFFFFF).contains(value) else { return fallback }
        return UIColor(red: CGFloat(value >> 16) / 255, green: CGFloat((value >> 8) & 255) / 255,
                       blue: CGFloat(value & 255) / 255, alpha: 1)
    }

    func styled(dark: Bool) -> NSAttributedString {
        let font = Self.font(prefs)
        let ink = Self.color(dark ? ThemeColors.ink.dark : ThemeColors.ink.light, default: .label)
        let canvas = Self.color(dark ? ThemeColors.canvas.dark : ThemeColors.canvas.light, default: .systemBackground)
        let accent = Self.color(dark ? ThemeColors.accent.dark : ThemeColors.accent.light, default: .systemBlue)
        let paragraph = NSMutableParagraphStyle()
        paragraph.minimumLineHeight = Self.height(prefs)
        paragraph.maximumLineHeight = Self.height(prefs)
        paragraph.lineBreakMode = .byCharWrapping
        let body = NSMutableAttributedString(string: text, attributes: [
            .font: font, .foregroundColor: ink, .paragraphStyle: paragraph,
            .ligature: prefs.ligatures ? 1 : 0,
            .baselineOffset: (Self.height(prefs) - font.lineHeight) / 2,
        ])
        for run in runs {
            guard run.start >= 0, run.start < run.end, run.end <= body.length else { continue }
            let range = NSRange(location: run.start, length: run.end - run.start)
            var fg = Self.color(run.fg, default: ink)
            var bg = Self.color(run.bg, default: canvas)
            if run.fg >= 0, run.bg < 0 {
                var red: CGFloat = 0, green: CGFloat = 0, blue: CGFloat = 0
                fg.getRed(&red, green: &green, blue: &blue, alpha: nil)
                let contrast = red * 0.2126 + green * 0.7152 + blue * 0.0722
                if (dark && contrast < 0.32) || (!dark && contrast > 0.82) {
                    fg = ink
                }
            }
            if run.inverse {
                swap(&fg, &bg)
            }
            var attrs: [NSAttributedString.Key: Any] = [.foregroundColor: fg, .backgroundColor: bg]
            if run.underline {
                attrs[.underlineStyle] = NSUnderlineStyle.single.rawValue
            }
            if run.bold {
                attrs[.strokeWidth] = -2.6
            }
            if run.italic {
                attrs[.obliqueness] = 0.16
            }
            body.addAttributes(attrs, range: range)
        }
        if cursor >= 0, cursor < body.length {
            let range = (text as NSString).rangeOfComposedCharacterSequence(at: cursor)
            switch prefs.cursor {
            case "bar": break
            case "underline":
                body.addAttributes([.underlineStyle: NSUnderlineStyle.thick.rawValue, .underlineColor: accent], range: range)
            default:
                body.addAttributes([.backgroundColor: accent, .foregroundColor: canvas], range: range)
            }
        }
        return body
    }

    final class Surface: UITextView {
        private let bar = CALayer()
        var offset: Int? {
            didSet { setNeedsLayout() }
        }

        func setup() {
            textContainerInset = .zero
            textContainer.lineFragmentPadding = 0
            isEditable = false
            isSelectable = true
            isScrollEnabled = false
            backgroundColor = .clear
            bar.isHidden = true
            layer.addSublayer(bar)
            accessibilityIdentifier = "terminal.screen"
        }

        override func layoutSubviews() {
            super.layoutSubviews()
            guard let offset, offset >= 0, offset <= attributedText.length,
                  let start = position(from: beginningOfDocument, offset: offset)
            else {
                bar.isHidden = true
                return
            }
            let caret = caretRect(for: start)
            CATransaction.begin()
            CATransaction.setDisableActions(true)
            bar.frame = CGRect(x: caret.minX, y: caret.minY, width: 2, height: caret.height)
            bar.backgroundColor = tintColor.cgColor
            bar.isHidden = false
            CATransaction.commit()
        }
    }

    func makeUIView(context: Context) -> Surface {
        let surface = Surface()
        surface.setup()
        return surface
    }

    func updateUIView(_ view: Surface, context: Context) {
        let selection = view.selectedRange
        view.attributedText = styled(dark: scheme == .dark)
        if selection.location != NSNotFound && NSMaxRange(selection) <= view.attributedText.length {
            view.selectedRange = selection
        }
        view.offset = prefs.cursor == "bar" && cursor >= 0 ? cursor : nil
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: Surface, context: Context) -> CGSize? {
        guard let width = proposal.width, width > 0 else { return nil }
        let fit = uiView.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude))
        return CGSize(width: width, height: ceil(fit.height))
    }
}
