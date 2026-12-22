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

extension Exchange {
    // "Read 4 files, wrote 1, ran 2 commands". The agents name the same tools differently.
    var summary: String {
        var read = Set<String>(), wrote = Set<String>()
        var ran = 0, other = 0
        for step in steps {
            let what = step.note.isEmpty ? step.text : step.note
            switch step.name?.lowercased() {
            case "read", "view", "view_file", "read_file": read.insert(what)
            case "write", "edit", "multiedit", "notebookedit", "apply_patch", "write_to_file", "write_file", "edited": wrote.insert(what)
            case "bash", "shell", "exec_command", "shell_command", "run_command": ran += 1
            default: other += 1
            }
        }
        func count(_ n: Int, _ noun: String) -> String { n == 1 ? "1 \(noun)" : "\(n) \(noun)s" }
        var parts: [String] = []
        if !read.isEmpty { parts.append("read " + count(read.count, "file")) }
        if !wrote.isEmpty { parts.append("wrote " + (read.isEmpty ? count(wrote.count, "file") : String(wrote.count))) }
        if ran > 0 { parts.append("ran " + count(ran, "command")) }
        if other > 0 { parts.append(count(other, parts.isEmpty ? "step" : "other step")) }
        let text = parts.joined(separator: ", ")
        return text.prefix(1).uppercased() + text.dropFirst()
    }
}

extension Turn {
    func stepDetail(in windows: [Worktree.Window]) -> String? {
        guard note.hasPrefix("mallee sub ") else { return nil }
        var words = String(decoding: note.utf8.prefix(512), as: UTF8.self).split(whereSeparator: \.isWhitespace)
        if note.utf8.count > 512 { words.removeLast() } // Never match a truncated name.
        guard words.count >= 4 else { return nil }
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
            guard matches.count == 1, let window = matches.first else { return nil }
            // A released name may now belong to a pane that did not exist at this step.
            if let since = window.since {
                guard let date = try? Date.ISO8601FormatStyle().parse(at), date.timeIntervalSince1970 >= since else { return nil }
            }
            label = window.label
            machine = window.machine
        }
        let parts = [label, machine.map { "@" + $0 }].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " ")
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
