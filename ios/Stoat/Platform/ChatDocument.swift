import Foundation

/// Foundation combines inlines belonging to a paragraph into one presentation
/// intent. Keep those runs together so that labels, links and emphasis wrap
/// and select as normal prose, including in table cells.
struct ChatDocument {
    struct Paragraph {
        var content: AttributedString
        var heading = 0
        var quote = false
        var marker = ""
        var indent = 0
    }

    struct Table {
        let columns: [PresentationIntent.TableColumn]
        var rows: [[AttributedString]] = []
    }

    enum Block {
        case paragraph(Paragraph)
        case rule
        case code(String, language: String)
        case table(Table)
    }

    var blocks: [Block] = []

    init(_ text: String) {
        guard var body = try? AttributedString(markdown: text), !body.characters.isEmpty else {
            blocks.append(.paragraph(Paragraph(content: AttributedString(text))))
            return
        }

        // Agent output is untrusted. Never hand off to another app via a
        // custom scheme, or open a path on the phone for a file on the host.
        for (url, range) in body.runs[\.link] {
            if let url, !Self.webLink(url) {
                body[range].link = nil
            }
        }

        for (style, range) in body.runs[\.inlinePresentationIntent].reversed()
            where style?.contains(.softBreak) == true {
            body.characters.replaceSubrange(range, with: "\n")
        }

        var table: Table?
        var tableID: Int?
        var listItems = Set<Int>()
        for (intent, range) in body.runs[\.presentationIntent] {
            let components = intent?.components ?? []
            var content = AttributedString(body[range])
            content.presentationIntent = nil
            if let parent = components.first(where: { if case .table = $0.kind { true } else { false } }),
               case let .table(columns) = parent.kind,
               case let .tableCell(column) = components.first?.kind,
               columns.indices.contains(column), components.count > 1 {
                if parent.identity != tableID {
                    if let table { blocks.append(.table(table)) }
                    table = Table(columns: columns)
                    tableID = parent.identity
                }
                let row: Int
                switch components[1].kind {
                case .tableHeaderRow: row = 0
                case let .tableRow(index): row = index
                default: continue
                }
                // The parser omits runs for empty cells.
                while let count = table?.rows.count, count <= row {
                    table?.rows.append(Array(repeating: AttributedString(), count: columns.count))
                }
                table?.rows[row][column] = content
                continue
            }
            if let current = table {
                blocks.append(.table(current))
                table = nil
                tableID = nil
            }
            switch components.first?.kind {
            case let .codeBlock(language):
                blocks.append(.code(String(content.characters), language: language ?? ""))
            case .thematicBreak:
                blocks.append(.rule)
            default:
                var paragraph = Paragraph(content: content)
                var numbered: Int?
                for component in components {
                    switch component.kind {
                    case let .header(level): paragraph.heading = level
                    case .blockQuote: paragraph.quote = true
                    case let .listItem(ordinal):
                        if paragraph.indent == 0, listItems.insert(component.identity).inserted {
                            numbered = ordinal
                        }
                        paragraph.indent += 1
                    case .orderedList, .unorderedList:
                        if let ordinal = numbered {
                            if case .orderedList = component.kind {
                                paragraph.marker = "\(ordinal)."
                            } else {
                                paragraph.marker = "•"
                            }
                            numbered = nil
                        }
                    default: break
                    }
                }
                blocks.append(.paragraph(paragraph))
            }
        }
        if let table { blocks.append(.table(table)) }
    }

    private static func webLink(_ url: URL) -> Bool {
        ["https", "http"].contains(url.scheme?.lowercased() ?? "") &&
            url.host?.isEmpty == false && url.user == nil && url.password == nil
    }
}
