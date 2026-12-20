import Foundation

struct Exchange: Identifiable {
    let id: String
    var prompt: String?
    var output: String?
    var steps: [Turn] = []
    var replies: [Turn] = []

    func showsPreview(_ writing: String) -> Bool {
        guard let text = replies.last?.text else { return false }
        // The terminal strips the backticks around inline code in the saved reply.
        return text == writing || text.lazy.filter { $0 != "`" }.elementsEqual(writing)
    }
}

extension Turn {
    func stepDetail(in windows: [Worktree.Window]) -> String? {
        guard note.hasPrefix("mallee sub ") else { return name }
        var words = String(decoding: note.utf8.prefix(512), as: UTF8.self).split(whereSeparator: \.isWhitespace)
        if note.utf8.count > 512 { words.removeLast() } // Never match a truncated name.
        guard words.count >= 4 else { return name }
        let label: String?
        let machine: String?
        if words[2] == "start" {
            func flag(_ key: Substring) -> String? {
                guard let i = words.firstIndex(of: key), i + 1 < words.count else { return nil }
                return String(words[i + 1])
            }
            label = flag("--name")
            machine = flag("--on")
        } else {
            let ref = String(words[3])
            let matches = windows.filter { $0.pane == ref || $0.id == ref || $0.name == ref }
            guard matches.count == 1, let window = matches.first else { return name }
            // A released name may now belong to a pane that did not exist at this step.
            if let since = window.since {
                guard let date = try? Date.ISO8601FormatStyle().parse(at), date.timeIntervalSince1970 >= since else { return name }
            }
            label = window.label
            machine = window.machine
        }
        let parts = [label, machine.map { "@" + $0 }].compactMap { $0 }
        return parts.isEmpty ? name : parts.joined(separator: " ")
    }
}

extension Transcript {
    var exchanges: [Exchange] {
        var result: [Exchange] = []
        for turn in turns {
            switch turn.kind {
            case "asked", "command":
                let output = turn.kind == "command" && !turn.note.isEmpty ? turn.note : nil
                result.append(Exchange(id: turn.id, prompt: turn.text, output: output))
            case "said", "question", "answer", "tool", "sub", "did", "commit":
                if result.isEmpty { result.append(Exchange(id: turn.id)) }
                let last = result.count - 1
                if let question = turn.question, turn.kind == "answer",
                   let index = result[last].replies.lastIndex(where: { $0.kind == "question" && $0.n == question && $0.before == turn.before }) {
                    result[last].replies.insert(turn, at: index + 1)
                } else if turn.kind == "said" || turn.kind == "answer" || turn.kind == "question" {
                    result[last].replies.append(turn)
                } else {
                    result[last].steps.append(turn)
                }
            default: continue
            }
        }
        return result
    }
}
