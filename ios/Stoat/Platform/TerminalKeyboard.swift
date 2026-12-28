import SwiftUI
import UIKit

/// Keep marked text in UIKit until the input method has committed it.
struct TerminalKeyboard: View {
    @Binding var isFocused: Bool
    var onText: (String) -> Void
    @State private var pending: String?

    var body: some View {
        TerminalInput(isFocused: $isFocused) { value in
            if value.count > 1, value.contains(where: \.isNewline) {
                pending = value
            } else {
                onText(value)
            }
        }
        .frame(width: 1, height: 1)
        .alert("Paste into terminal?", isPresented: Binding(
            get: { pending != nil }, set: {
                if !$0 {
                    pending = nil
                }
            }
        ), presenting: pending) { value in
            Button("Cancel", role: .cancel) {}
            Button("Paste") {
                onText(value.replacingOccurrences(of: "\r\n", with: "\n")
                    .replacingOccurrences(of: "\n", with: "\r"))
            }
        } message: { _ in
            Text("The terminal may run several commands immediately.")
        }
    }
}

struct TerminalInput: UIViewRepresentable {
    @Binding var isFocused: Bool
    let onText: (String) -> Void

    final class Input: UITextView, UITextViewDelegate {
        var output: ((String) -> Void)?
        var focusChanged: ((Bool) -> Void)?
        var wantsKeyboard = false

        override func didMoveToWindow() {
            super.didMoveToWindow()
            if window != nil, wantsKeyboard {
                becomeFirstResponder()
            }
        }

        override func unmarkText() {
            super.unmarkText()
            textViewDidChange(self)
        }

        override func deleteBackward() {
            if markedTextRange != nil || !text.isEmpty {
                super.deleteBackward()
            } else {
                output?("\u{7f}")
            }
        }

        override var keyCommands: [UIKeyCommand]? {
            [UIKeyCommand.inputUpArrow, UIKeyCommand.inputDownArrow,
             UIKeyCommand.inputLeftArrow, UIKeyCommand.inputRightArrow,
             UIKeyCommand.inputEscape, "\t"].map { key in
                let command = UIKeyCommand(input: key, modifierFlags: [], action: #selector(special(_:)))
                command.wantsPriorityOverSystemBehavior = markedTextRange == nil
                return command
            }
        }

        @objc private func special(_ command: UIKeyCommand) {
            guard markedTextRange == nil else { return }
            let codes = [UIKeyCommand.inputUpArrow: "\u{1b}[A", UIKeyCommand.inputDownArrow: "\u{1b}[B",
                         UIKeyCommand.inputRightArrow: "\u{1b}[C", UIKeyCommand.inputLeftArrow: "\u{1b}[D",
                         UIKeyCommand.inputEscape: "\u{1b}", "\t": "\t"]
            if let value = codes[command.input ?? ""] {
                output?(value)
            }
        }

        func textViewDidChange(_ textView: UITextView) {
            guard markedTextRange == nil, let input = text, !input.isEmpty else { return }
            text = ""
            let safe = input.replacingOccurrences(of: "\u{1b}", with: "")
                .replacingOccurrences(of: "\0", with: "")
            if !safe.isEmpty {
                output?(safe == "\n" ? "\r" : safe)
            }
        }

        func textViewDidBeginEditing(_ textView: UITextView) {
            focusChanged?(true)
        }

        func textViewDidEndEditing(_ textView: UITextView) {
            focusChanged?(false)
        }
    }

    func makeUIView(context: Context) -> Input {
        let view = Input()
        view.delegate = view
        view.backgroundColor = .clear
        view.textColor = .clear
        view.tintColor = .clear
        view.autocorrectionType = .no
        view.spellCheckingType = .no
        view.autocapitalizationType = .none
        view.smartQuotesType = .no
        view.smartDashesType = .no
        view.smartInsertDeleteType = .no
        view.textContainerInset = .zero
        view.returnKeyType = .default
        view.accessibilityIdentifier = "terminal.input"
        return view
    }

    func updateUIView(_ view: Input, context: Context) {
        view.output = onText
        view.focusChanged = { focused in
            DispatchQueue.main.async {
                if isFocused != focused {
                    isFocused = focused
                }
            }
        }
        view.wantsKeyboard = isFocused
        guard view.window != nil else { return }
        if isFocused, !view.isFirstResponder {
            view.becomeFirstResponder()
        }
        if !isFocused, view.isFirstResponder {
            view.resignFirstResponder()
        }
    }

    static func dismantleUIView(_ uiView: Input, coordinator: ()) {
        uiView.focusChanged = nil
        uiView.output = nil
        uiView.resignFirstResponder()
    }
}
