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

    func checkedMachines(_ count: Int) -> String? {
        guard steps.contains(where: { $0.status == "ok" && ($0.note.contains("mallee machine list") || $0.note.contains("mallee machine check")) })
        else { return nil }
        return count == 1 ? "Checked 1 machine" : "Checked \(count) machines"
    }
}

extension Turn {
    func machine(in windows: [Worktree.Window]) -> String? {
        let words = note.split(whereSeparator: \.isWhitespace)
        guard words.starts(with: ["mallee", "sub"]), words.count >= 4 else { return nil }
        if words[2] == "start", let flag = words.firstIndex(of: "--on"), flag + 1 < words.count {
            return String(words[flag + 1])
        }
        return windows.first { $0.label == words[3] }?.machine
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
            case "said", "question", "answer", "tool", "sub", "did":
                if turn.kind == "question" && turn.answer == nil { continue }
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

struct PullRequest: Equatable {
    let url: URL
    let number: String
    let title: String
    let detail: String
    let sentence: String?

    // Keep koala's surrounding sentence. Only a GitHub pull URL can become a card.
    init?(_ line: String) {
        guard line.utf8.count <= 2048, line.contains("https://github.com/") else { return nil }
        let pattern = #/(?:\[([^\[\]]+)\]\()?(https:\/\/github\.com\/([\w.-]+\/[\w.-]+)\/pull\/([0-9]+))\)?(?=$|[\s,.!?])(?: · (.+))?/#
        guard let match = line.firstMatch(of: pattern), let url = URL(string: String(match.2)) else { return nil }
        self.url = url
        number = "#" + match.4
        title = match.1.map(String.init) ?? "Pull request \(number)"
        detail = String(match.5 ?? match.3)
        let context = line.replacingCharacters(in: match.range, with: "").trimmingCharacters(in: .whitespaces)
        sentence = ["", "-", "*", "•"].contains(context) ? nil
            : line.replacingCharacters(in: match.range, with: match.1.map(String.init) ?? number)
    }
}
