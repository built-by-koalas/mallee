import Foundation

struct Greeting: Decodable {
    let connect: Int
    let koala: Int?
    let sessions: Bool?
    // Missing on a host from before the thread list. It keeps the koala list and chat.
    var home: Int?
    var host: String?
    // Whether the key this phone came with can run only mallee. Missing on an older host, or where it isn't known.
    var only_mallee: Bool?
}

// Every thread the host can see, on each of its machines. The first list on a link is whole. A later one can hold
// only the threads that changed, and the ids no longer listed.
struct ThreadList: Decodable {
    let host: String
    let machines: [Host]
    private(set) var threads: [AgentThread]
    private var changes: Bool?
    private var gone: [String]?

    // The whole list after this event. A change to a list that never came says too little to show.
    func applied(to old: ThreadList?) -> ThreadList? {
        guard changes == true else { return self }
        guard let old else { return nil }
        let replaced = Set(threads.map(\.thread)).union(gone ?? [])
        var whole = self
        whole.threads = old.threads.filter { !replaced.contains($0.thread) } + threads
        whole.changes = nil
        whole.gone = nil
        return whole
    }

    // Threads of a machine that is away are the last ones seen. None of them works or asks as far as anyone knows.
    var rows: [AgentThread] {
        let away = Dictionary(machines.map { ($0.name, $0.away) }) { first, _ in first }
        return threads.map { item in
            guard let reason = away[item.machine] ?? nil else { return item }
            var item = item
            item.away = reason
            if item.state != .unread { item.state = .idle }
            return item
        }
    }
}

struct Host: Decodable, Equatable, Identifiable {
    enum State: String, Decodable {
        case ok, connecting, offline, old, unknown

        init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .unknown
        }
    }
    let name: String
    let state: State
    var said: String?
    // Threads at rest that the host left out, to keep the list small.
    var more: Int?
    var id: String { name }

    var left: String? {
        guard let more, more > 0 else { return nil }
        return more == 1 ? "1 older thread on \(name) is not listed." : "\(more) older threads on \(name) are not listed."
    }

    // What to say of a thread there, instead of what it was doing when the machine was last seen.
    var away: String? {
        switch state {
        case .ok: nil
        case .connecting: "connecting to \(name)"
        case .offline: "\(name) is offline"
        case .old: "\(name) needs a newer mallee"
        case .unknown: "\(name) can’t be read"
        }
    }

    var trouble: String? {
        // The host often starts with the name, which the line already has.
        let words = said.map { $0.hasPrefix(name + ": ") ? String($0.dropFirst(name.count + 2)) : $0 } ?? ""
        let reason = words.isEmpty ? "" : " " + words
        return switch state {
        case .ok: nil
        case .connecting: "Connecting to \(name)…"
        case .offline: "\(name) is offline." + reason
        case .old: "\(name) needs a newer mallee."
        case .unknown: "This app can’t tell how \(name) is doing." + reason
        }
    }
}

struct AgentThread: Decodable, Identifiable, Equatable {
    enum State: String, Decodable {
        case asks, working, unread, idle, failed

        init(from decoder: Decoder) throws {
            self = Self(rawValue: try decoder.singleValueContainer().decode(String.self)) ?? .idle
        }
    }
    let thread: String
    var was: String? // the id it was listed under before its agent named the conversation
    var parent: String?
    let machine: String
    var project: String?
    var worktree: String?
    var branch: String?
    let agent: String
    var model: String?
    var effort: String?
    var name: String?
    var title: String?
    var state: State
    var doing: String?
    var asks: String?
    var since: TimeInterval?
    var active: TimeInterval?
    var koala: Bool?
    var current: Bool?
    var live: Bool?
    var helpers: Int?
    var away: String? // set here, never sent
    var id: String { thread }
}

// Older streams can send window metadata for a sub command in the transcript.
// These are never selectable chats or destinations for an answer.
struct Worktree: Decodable {
    let windows: [Window]

    struct Window: Decodable, Equatable {
        let name: String?
        let agent: String
        let pane: String?
        let machine: String?
        let since: TimeInterval?

        var id: String? { pane.flatMap { $0.isEmpty ? nil : "s" + $0.drop(while: { $0 == "%" }) } }
        var label: String { name.flatMap { $0.isEmpty ? nil : $0 } ?? id ?? agent }
    }
}

struct KoalaTarget: Codable, Hashable {
    let pane: String
    let pid: UInt32
    let agent: String
    let conv: String
    var machine: String?

    // Drafts of an opened thread are kept under its own id. It can be at rest, with no pane.
    static func thread(_ id: String) -> Self { Self(pane: "", pid: 0, agent: "", conv: id) }

    func samePane(as other: Self) -> Bool {
        machine == other.machine && pane == other.pane && pid == other.pid && agent == other.agent
    }
}

struct Koala: Decodable, Identifiable {
    let target: KoalaTarget
    let model: String
    let effort: String
    let title: String
    let doing: String
    let busy: Bool
    let waiting: Bool
    let current: Bool
    var id: String { target.pane }
    var displayTitle: String { title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "koala" : title }
}

struct Agent: Decodable, Identifiable {
    struct Model: Decodable, Identifiable {
        let id: String
        let label: String
    }
    let name: String
    let installed: Bool
    let models: [Model]
    let efforts: [String]
    var id: String { name }

    func label(_ model: String) -> String {
        let name = models.first(where: { $0.id == model })?.label ?? ""
        return name.isEmpty ? (model.isEmpty ? "Default" : model) : name
    }
}

struct NewKoala: Encodable {
    let agent: String
    let model: String
    let effort: String
}

struct Selection: Encodable {
    let target: KoalaTarget
    var thread: String?
}

struct ThreadID: Encodable {
    let thread: String
}

struct Question: Codable, Hashable {
    struct Tab: Codable, Hashable {
        let name: String
        let done: Bool
    }
    let text: String
    let options: [String]
    let notes: [String]
    let multi: Bool
    let ticked: [Bool]
    let tabs: [Tab]
    let tab: Int
    let custom: Bool
    let write_in: Int?
    var request: String?
    var prompt: String?
    var kind: String?
    // The full text to run. `whole` is true only when the host has all of it, not what fitted on a screen.
    var command: String?
    var whole: Bool?
    var asked_by: Asker?
    var machine: String?
    var cwd: String?
    // One-based options the host knows to mean "this one time" and "refuse".
    var once: Int?
    var deny: Int?
    var plan: Bool? // This question is the approval of the thread's plan. Absent, it is a question like any other.

    var title: String {
        guard !tabs.isEmpty else { return "koala asks" }
        let page = tabs.indices.contains(tab) ? tabs[tab].name : "Review"
        return "koala asks · \(page)"
    }

    func written(_ text: String, selected: Set<Int>, target: KoalaTarget) -> Answer {
        Answer(target: target, question: self, text: text, ticked: multi ? options.indices.map { selected.contains($0 + 1) } : nil)
    }
}

struct SessionState: Decodable {
    let target: KoalaTarget?
    let agent: String
    let busy: Bool
    let starting: Bool
    let stopping: Bool
    let interrupted: Bool
    let sign_in: Bool
    let pending: String?
    let unconfirmed: Bool?
    let writing: String
    let doing: String
    let asks: Question?
    let conv: String
    let pane: String
    let model: String
    let effort: String
    var thread: String?
    // The id this thread was opened by, once its agent has given it a lasting one.
    var was: String?
    var title: String?
    var machine: String?
    var project: String?
    var worktree: String?
    var cwd: String?
    var since: TimeInterval?
    var helpers: [AgentThread]?
    // Only what this thread changed. Absent when the host can't tell it from the rest of the checkout.
    var files: [FileChange]?
    var plan: Bool?
    var review: Bool?
    // False when the conversation is kept on the machine it runs on, and only its state comes here.
    var transcript: Bool?

    var activePrompt: String? { unconfirmed == true ? nil : pending }
}

struct FileChange: Decodable, Hashable {
    let path: String
    // Absent when the host can't tell.
    let added: Int?
    let removed: Int?
    var name: String { path.split(separator: "/").last.map(String.init) ?? path }
}

struct Turn: Decodable, Identifiable, Equatable {
    let n: UInt64
    let kind: String
    let text: String
    let status: String
    let at: String
    let note: String
    var name: String?
    var output: String?
    var options: [String]?
    var subject: String?
    var answer: String?
    var question: UInt64?
    var before = false
    var previousIndex = 0

    private enum CodingKeys: String, CodingKey { case n, kind, text, status, at, note, name, output, options, subject, answer, question }
    var id: String { before ? "previous-\(previousIndex)" : String(n) }
}

enum Refusal: String { case gone, occupied, changed, unsupported }

struct Refused: LocalizedError {
    let message: String
    let code: Refusal?
    var errorDescription: String? { message }
}

// A reply that carries more than "done".
enum Outcome {
    case done, unreadable, places(Places), started(String), plan(ThreadPlan), review(ThreadReview)
}

enum Packet: Decodable {
    case greeting(Greeting), agents([Agent]), koalas([Koala]), opened, state(SessionState), reset(Int), turn(Turn)
    case windows([Worktree.Window]), threads(ThreadList)
    case reply(Int, String?, withdrawn: Bool = false, code: Refusal? = nil, through: UInt64? = nil), failed(String, thread: String? = nil), note(String), other
    case result(Int, Outcome)

    fileprivate enum Key: CodingKey { case connect, event, agents, koalas, id, result, withdrawn, through, error, code, turn, before, count, text, thread }
    fileprivate enum ResultKey: CodingKey { case machines, thread, markdown, stops }

    init(from decoder: Decoder) throws {
        if var array = try? decoder.unkeyedContainer() {
            var windows: [Worktree.Window] = []
            while !array.isAtEnd { windows += try array.decode(Worktree.self).windows }
            self = .windows(windows)
            return
        }
        let fields = try decoder.container(keyedBy: Key.self)
        if fields.contains(.connect) {
            let greeting = try Greeting(from: decoder)
            guard greeting.connect == 1, greeting.koala == 1, greeting.sessions == true else { throw ConnectionError.incompatible }
            self = .greeting(greeting)
        } else if let id = try fields.decodeIfPresent(Int.self, forKey: .id) {
            let result = try? fields.nestedContainer(keyedBy: Key.self, forKey: .result)
            if let keys = try? fields.nestedContainer(keyedBy: ResultKey.self, forKey: .result), let outcome = Self.outcome(keys, fields) {
                self = .result(id, outcome)
                return
            }
            self = .reply(id, try fields.decodeIfPresent(String.self, forKey: .error),
                          withdrawn: try result?.decodeIfPresent(Bool.self, forKey: .withdrawn) ?? false,
                          code: try fields.decodeIfPresent(String.self, forKey: .code).flatMap(Refusal.init),
                          through: try result?.decodeIfPresent(UInt64.self, forKey: .through))
        } else if fields.contains(.error) && !fields.contains(.event) {
            throw ConnectionError.remote(try fields.decode(String.self, forKey: .error))
        } else {
            switch try fields.decode(String.self, forKey: .event) {
            case "agents": self = .agents(try fields.decode([Agent].self, forKey: .agents))
            case "koalas": self = .koalas(try fields.decode([Koala].self, forKey: .koalas))
            case "home": self = .threads(try ThreadList(from: decoder))
            case "opened": self = .opened
            case "state": self = .state(try SessionState(from: decoder))
            case "reset": self = .reset(try fields.decode(Int.self, forKey: .count))
            case "turn":
                var turn = try fields.decode(Turn.self, forKey: .turn)
                turn.before = try fields.decodeIfPresent(Bool.self, forKey: .before) ?? false
                self = .turn(turn)
            case "send_failed":
                self = .failed(try fields.decode(String.self, forKey: .error), thread: try fields.decodeIfPresent(String.self, forKey: .thread))
            case "note": self = .note(try fields.decode(String.self, forKey: .text))
            default: self = .other
            }
        }
    }
}

private extension Packet {
    // One answer this app can't read must not take the whole connection down with it.
    static func outcome(_ result: KeyedDecodingContainer<ResultKey>, _ fields: KeyedDecodingContainer<Key>) -> Outcome? {
        if result.contains(.machines) { return (try? fields.decode(Places.self, forKey: .result)).map(Outcome.places) ?? .unreadable }
        if result.contains(.markdown) { return (try? fields.decode(ThreadPlan.self, forKey: .result)).map(Outcome.plan) ?? .unreadable }
        if result.contains(.stops) { return (try? fields.decode(ThreadReview.self, forKey: .result)).map(Outcome.review) ?? .unreadable }
        if result.contains(.thread) { return (try? result.decode(String.self, forKey: .thread)).map(Outcome.started) ?? .unreadable }
        return nil
    }
}

struct Transcript {
    private(set) var turns: [Turn] = []
    private var snapshot: [Turn] = []

    // An old sub command keeps the label and machine it had when first resolved.
    // A later packet can reuse that name for a different, already running pane.
    private var details: [String: (at: String, note: String, label: String)] = [:]

    func detail(for turn: Turn) -> String? {
        guard let saved = details[turn.id], saved.at == turn.at, saved.note == turn.note else { return turn.name }
        return saved.label
    }

    private mutating func remember(_ turn: Turn, in windows: [Worktree.Window]) {
        guard turn.note.hasPrefix("mallee sub ") else { return }
        if let saved = details[turn.id], saved.at == turn.at, saved.note == turn.note { return }
        if let label = turn.stepDetail(in: windows) { details[turn.id] = (turn.at, turn.note, label) }
    }

    mutating func bind(_ windows: [Worktree.Window]) {
        for turn in turns { remember(turn, in: windows) }
        for turn in snapshot { remember(turn, in: windows) }
    }

    private var remaining = 0
    var replaying: Bool { remaining > 0 }

    mutating func reset(_ count: Int) {
        snapshot = []
        remaining = count
        if count == 0 { turns = [] }
    }

    mutating func update(_ turn: Turn, windows: [Worktree.Window] = []) {
        // Earlier threads arrive in order and can each start at turn one. Only live turns update by n.
        var turn = turn
        if turn.before { turn.previousIndex = replaying ? snapshot.count : turns.count }
        remember(turn, in: windows)
        if remaining > 0 {
            snapshot.append(turn)
            remaining -= 1
            if remaining == 0 {
                turns = snapshot
                snapshot = []
            }
        } else if !turn.before, let i = turns.lastIndex(where: { !$0.before && $0.n == turn.n }) {
            turns[i] = turn
        } else {
            turns.append(turn)
        }
    }
}

enum Method: String, Encodable {
    case say, answer, interrupt, select, home, new, ping, watch, read, open, places, start, plan, review, fix
    case planComment = "plan-comment", planStart = "plan-start"
}

struct Request<Parameters: Encodable>: Encodable {
    let id: Int
    let method: Method
    let params: Parameters
}

struct Say: Encodable {
    // Absent for a thread at rest, which has no pane until the host resumes it.
    let target: KoalaTarget?
    var thread: String?
    let text: String
    let prompt = true
    // Only while the agent works, and only to a host with a thread list. An older one refuses a busy agent.
    var steer: Bool?
}

struct Answer: Encodable {
    let target: KoalaTarget
    let question: Question
    var n: [Int]?
    var text: String?
    var ticked: [Bool]?
    var thread: String?
}
