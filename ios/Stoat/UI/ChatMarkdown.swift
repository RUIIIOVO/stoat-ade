import SwiftUI

struct ChatMarkdown: View, Equatable {
    let text: String
    let points: CGFloat

    var body: some View {
        let blocks = ChatDocument(text).blocks
        VStack(alignment: .leading, spacing: Spacing.itemGap) {
            ForEach(blocks.indices, id: \.self) { index in
                switch blocks[index] {
                case let .paragraph(value):
                    paragraph(value)
                case .rule:
                    Divider()
                case let .code(code, language):
                    CodeBlock(code: code, language: language, isDiff: language.lowercased() == "diff")
                case let .table(data):
                    table(data)
                }
            }
        }
        .textSelection(.enabled)
        .tint(Ink.accent)
    }

    private func inline(_ source: AttributedString) -> AttributedString {
        var styled = source
        for (style, range) in source.runs[\.inlinePresentationIntent] where style?.contains(.code) == true {
            styled[range].backgroundColor = Ink.line
        }
        return styled
    }

    private func paragraph(_ block: ChatDocument.Paragraph) -> some View {
        let level = block.heading
        let size = level > 0 ? points + max(1, 8 - CGFloat(level) * 2) : points
        return HStack(alignment: .firstTextBaseline, spacing: Spacing.controlGap) {
            if block.indent > 0 {
                Text(verbatim: block.marker).stoatFont(points)
                    .frame(minWidth: 16, alignment: .trailing)
            }
            Text(inline(block.content)).stoatFont(size, level > 0 ? .semibold : .regular)
                .lineSpacing(size * 0.3)
                .fixedSize(horizontal: false, vertical: true)
        }
        .padding(.leading, CGFloat(min(6, max(0, block.indent - 1))) * Spacing.blockGap + (block.quote ? Spacing.itemGap : 0))
        .padding(.top, level == 0 ? 0 : Spacing.detailGap)
        .foregroundStyle(block.quote ? Ink.muted : Ink.text)
        .overlay(alignment: .leading) {
            if block.quote { Capsule().fill(Ink.outline).frame(width: 3) }
        }
    }

    private func table(_ data: ChatDocument.Table) -> some View {
        ScrollView(.horizontal) {
            Grid(alignment: .topLeading, horizontalSpacing: 20, verticalSpacing: 0) {
                ForEach(data.rows.indices, id: \.self) { row in
                    if row > 0 { Divider().gridCellUnsizedAxes(.horizontal) }
                    GridRow {
                        ForEach(data.columns.indices, id: \.self) { column in
                            let position = data.columns[column].alignment
                            let right = position == .right
                            let center = position == .center
                            Text(inline(data.rows[row][column]))
                                .stoatFont(points - 1, row == 0 ? .semibold : .regular)
                                .lineSpacing(3)
                                .multilineTextAlignment(right ? .trailing : center ? .center : .leading)
                                .frame(maxWidth: 240, alignment: right ? .trailing : center ? .center : .leading)
                                .fixedSize(horizontal: false, vertical: true)
                                .gridColumnAlignment(right ? .trailing : center ? .center : .leading)
                                .padding(.vertical, Spacing.controlGap)
                        }
                    }
                }
            }
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    }
}

struct CopyText: View {
    let text: String
    let title: String
    @State private var copied = false

    var body: some View {
        ActionIcon(copied ? "check" : "copy", title, "chat.copy", size: 16) {
            UIPasteboard.general.string = text
            copied = true
        }
        .task(id: copied) {
            guard copied else { return }
            try? await Task.sleep(for: .seconds(1.5))
            copied = false
        }
    }
}

struct CodeBlock: View {
    @EnvironmentObject private var store: MobileStore
    let code: String
    let language: String
    let isDiff: Bool

    private var content: AttributedString {
        guard isDiff else { return AttributedString(code) }
        var styled = AttributedString()
        for (index, line) in code.split(separator: "\n", omittingEmptySubsequences: false).enumerated() {
            if index > 0 { styled += AttributedString("\n") }
            var span = AttributedString(String(line))
            if line.hasPrefix("+") {
                span.foregroundColor = Ink.positive
            } else if line.hasPrefix("-") {
                span.foregroundColor = Ink.error
            }
            styled += span
        }
        return styled
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(verbatim: language).stoatFont(12, .medium).foregroundStyle(Ink.muted).lineLimit(1)
                Spacer()
                CopyText(text: code, title: store.state.t("复制内容", "Copy contents"))
            }.padding(.leading, Spacing.itemGap)
            ScrollView(.horizontal) {
                Text(content)
                    .font(.custom("JetBrainsMono-Regular", size: 13, relativeTo: .body))
                    .lineSpacing(4).textSelection(.enabled)
                    .padding(.horizontal, Spacing.itemGap).padding(.bottom, Spacing.itemGap)
            }
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        }
        .background(Ink.panel, in: .rect(cornerRadius: 12))
    }
}
