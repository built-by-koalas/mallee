import Foundation

struct Markdown: Sendable {
    enum Block: Sendable {
        case text(AttributedString, Style)
        case code(String?, String, partial: Bool)
        case table([[AttributedString]])
        case pull(PullRequest)
        case rule
    }

    struct Style: Sendable {
        var heading = 0
        var quote = false
        var depth = 0
        var marker: String?

        init(_ parts: [PresentationIntent.IntentType] = []) {
            for part in parts {
                switch part.kind {
                case .header(let level): heading = level
                case .blockQuote: quote = true
                case .listItem(let ordinal):
                    depth += 1
                    if depth == 1 { marker = "\(ordinal)." }
                case .unorderedList where depth == 1: marker = "•"
                default: break
                }
            }
        }
    }

    var blocks: [Block] = []
    var shortened = false

    // A Home row opens the chat. Its short preview must not contain another tap target.
    static func preview(_ source: String) -> AttributedString {
        let input = String(decoding: source.utf8.prefix(720), as: UTF8.self)
        guard let doc = try? AttributedString(markdown: input) else { return AttributedString(input) }
        var text = inline(doc[doc.startIndex..<doc.endIndex])
        text.link = nil
        return text
    }

    // Limit the parser's work, including empty cells in very wide tables, before parsing.
    @concurrent static func read(_ source: String) async -> Markdown {
        var result = Markdown()
        let bytes = source.utf8.prefix(32_768)
        let input = String(decoding: bytes, as: UTF8.self)
        result.shortened = bytes.endIndex != source.utf8.endIndex
        let lines = input.utf8.split(separator: 10, omittingEmptySubsequences: false)
        guard lines.count <= 512, lines.allSatisfy({ line in
            line.count(where: { $0 == 124 || $0 == 62 }) <= 48
        }), let doc = try? AttributedString(markdown: input, options: .init(appliesSourcePositionAttributes: true)) else {
            result.blocks = [.text(AttributedString(input), Style())]
            return result
        }

        var table = [[AttributedString]]()
        var tableID: Int?
        var remaining = 512
        for (intent, range) in doc.runs[\.presentationIntent] {
            if Task.isCancelled { return Markdown() }
            let parts = intent?.components ?? []
            let part = doc[range]
            remaining -= part.runs.count
            guard remaining >= 0, result.blocks.count < 160 else {
                if result.blocks.isEmpty && table.isEmpty {
                    result.blocks.append(.text(AttributedString(String(part.characters)), Style()))
                }
                result.shortened = true
                break
            }
            if case .tableCell(let column) = parts.first?.kind, parts.count >= 3,
               case .table(let columns) = parts[2].kind {
                if tableID != parts[2].identity {
                    if !table.isEmpty { result.blocks.append(.table(table)) }
                    table = []
                    tableID = parts[2].identity
                }
                let row: Int
                if case .tableRow(let index) = parts[1].kind { row = index } else { row = 0 }
                guard row < 64, columns.count * (row + 1) <= 256, columns.indices.contains(column) else {
                    result.shortened = true
                    break
                }
                while table.count <= row {
                    table.append(Array(repeating: AttributedString(), count: columns.count))
                }
                table[row][column] = inline(part)
                continue
            }
            if !table.isEmpty {
                result.blocks.append(.table(table))
                table = []
            }
            switch parts.first?.kind {
            case .codeBlock(let language):
                var code = String(part.characters)
                // Foundation includes the fences in the source span, and one newline per code line.
                let cut = result.shortened && range.upperBound == doc.endIndex
                var partial = cut
                if let span = part.markdownSourcePosition, lines.indices.contains(span.startLine - 1) {
                    let start = lines[span.startLine - 1].dropFirst(max(0, span.startColumn - 1))
                    if start.starts(with: "```".utf8) || start.starts(with: "~~~".utf8) {
                        let cutLine = cut && span.endLine == lines.count && ![10, 13].contains(source.utf8[bytes.endIndex])
                        partial = span.endLine - span.startLine <= code.utf8.count(where: { $0 == 10 }) || cutLine
                    }
                }
                if code.last == "\n" { code.removeLast() }
                result.blocks.append(.code(language, code, partial: partial))
            case .thematicBreak: result.blocks.append(.rule)
            default:
                let text = inline(part)
                guard !text.characters.isEmpty else { continue }
                let style = Style(parts)
                if let pull = PullRequest(text) {
                    if let sentence = pull.sentence { result.blocks.append(.text(sentence, style)) }
                    result.blocks.append(.pull(pull))
                } else {
                    result.blocks.append(.text(text, style))
                }
            }
        }
        if !table.isEmpty { result.blocks.append(.table(table)) }
        if result.blocks.count > 160 {
            result.blocks.removeLast(result.blocks.count - 160)
            result.shortened = true
        }
        return result
    }

    static func webLink(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http",
              url.user == nil, url.password == nil, let host = url.host, !host.isEmpty else { return false }
        return url.absoluteString.utf8.count <= 2048
    }

    // Copy only plain characters, supported emphasis and web links. Images become their alt text.
    private static func inline(_ content: AttributedSubstring) -> AttributedString {
        var result = AttributedString()
        for run in content.runs {
            let style = run.inlinePresentationIntent ?? []
            if style.contains(.inlineHTML) || style.contains(.blockHTML) { continue }
            let line = style.contains(.softBreak) || style.contains(.lineBreak)
            var text = AttributedString(line ? "\n" : String(content[run.range].characters))
            text.inlinePresentationIntent = style.intersection([.emphasized, .stronglyEmphasized, .code, .strikethrough])
            if let url = run.link, run.imageURL == nil, !style.contains(.code), webLink(url) { text.link = url }
            result.append(text)
        }
        return result
    }
}

struct PullRequest: Sendable {
    let url: URL
    let number: String
    let title: String
    let detail: String
    let sentence: AttributedString?

    // Only a real link in the rendered paragraph can become a card.
    init?(_ text: AttributedString) {
        guard text.utf8.count <= 2048 else { return nil }
        let pattern = #/https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/pull\/([0-9]+)/#
        for (link, range) in text.runs[\.link] {
            guard let link, let match = link.absoluteString.wholeMatch(of: pattern) else { continue }
            url = link
            number = "#" + match.2
            let label = String(text[range].characters)
            let bare = label == link.absoluteString
            title = bare ? "Pull request \(number)" : label
            let suffix = String(text[range.upperBound...].characters)
            if range.lowerBound == text.startIndex && !text[range.upperBound...].runs.contains(where: { $0.link != nil })
                && (suffix.isEmpty || suffix.hasPrefix(" · ") && !suffix.contains("\n")) {
                detail = suffix.isEmpty ? String(match.1) : String(suffix.dropFirst(3))
                sentence = nil
            } else {
                detail = String(match.1)
                var context = text
                if bare { context.replaceSubrange(range, with: AttributedString(number)) }
                sentence = context
            }
            return
        }
        return nil
    }
}
