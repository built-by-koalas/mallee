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
    // What the thread does right now. In one that is past every step has ended.
    enum Moment { case past, working, asking }
    // An older claude says the same of a command that was refused and of one stopped halfway: `unsure`.
    enum Phase: CaseIterable { case done, running, wanted, stopped, unsure, refused }

    func phase(of step: Turn, now: Moment, agent: String, ended: [String: Phase] = [:]) -> Phase {
        switch step.status {
        case "rejected": return .refused
        case "interrupted": return ended[step.id] ?? .unsure
        case "error": return ended[step.id] == .refused ? .refused : .done
        case "ok": return .done
        default:
            // Only claude tells of every step how it ended. Of the others a step that something came after has.
            guard now != .past, step.output?.isEmpty != false, agent == "claude" || step.id == steps.last?.id else { return .done }
            return now == .asking ? .wanted : .running
        }
    }

    // "Read 4 files, wrote 1, ran 2 commands, wants to run 1 command". Only what ran is said to have run.
    func summary(now: Moment = .past, agent: String = "", ended: [String: Phase] = [:]) -> String {
        func count(_ n: Int, _ noun: String) -> String { n == 1 ? "1 \(noun)" : "\(n) \(noun)s" }
        let phases = Dictionary(grouping: steps) { phase(of: $0, now: now, agent: agent, ended: ended) }
        var parts: [String] = []
        for phase in Phase.allCases {
            let steps = phases[phase] ?? []
            for act in Turn.Act.allCases {
                let same = steps.filter { $0.act == act }
                guard !same.isEmpty else { continue }
                let files = act == .read || act == .write
                let n = files ? Set(same.map { $0.note.isEmpty ? $0.text : $0.note }).count : same.count
                let read = phase == .done && act == .write && steps.contains { $0.act == .read }
                let what = read ? String(n) : count(n, files ? "file" : act == .run ? "command" : parts.isEmpty ? "step" : "other step")
                parts.append(phase == .unsure ? what + " refused or stopped" : [act.words(phase), what].filter { !$0.isEmpty }.joined(separator: " "))
            }
        }
        let text = parts.joined(separator: ", ")
        return text.prefix(1).uppercased() + text.dropFirst()
    }
}

extension Turn {
    // The agents name the same tools differently.
    enum Act: CaseIterable {
        case read, write, run, other

        func words(_ phase: Exchange.Phase) -> String {
            let (past, now, plain) = switch self {
            case .read: ("read", "reading", "read")
            case .write: ("wrote", "writing", "write")
            case .run: ("ran", "running", "run")
            case .other: ("", "", "take")
            }
            return switch phase {
            case .done, .unsure: past
            case .running: now
            case .stopped: now.isEmpty || self == .run ? "stopped" : "stopped " + now
            case .wanted: "wants to " + plain
            case .refused: "did not " + plain
            }
        }
    }

    var act: Act {
        switch name?.lowercased() {
        case "read", "view", "view_file", "read_file": .read
        case "write", "edit", "multiedit", "notebookedit", "apply_patch", "write_to_file", "write_file", "edited": .write
        case "bash", "shell", "exec_command", "shell_command", "run_command": .run
        default: .other
        }
    }

    // The host tells every step as done: "Ran cargo test". One that is not says what it is instead.
    func title(_ phase: Exchange.Phase) -> String {
        let told = text.isEmpty ? subject ?? name ?? kind : text
        guard phase != .done, let space = told.firstIndex(of: " "),
              ["Ran", "Read", "Edited", "Wrote", "Updated", "Created"].contains(told[..<space]) else { return told }
        let rest = String(told[told.index(after: space)...])
        guard phase != .stopped, phase != .unsure, act != .other else { return rest }
        let words = act.words(phase)
        return words.prefix(1).uppercased() + words.dropFirst() + " " + rest
    }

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
