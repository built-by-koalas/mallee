import Foundation

// connect --koala interleaves full inbox snapshots with serve's incremental session events.
struct Greeting: Decodable {
    let connect: Int
    let koala: Int?
    let machines: [String]?
    let projects: [String]?
}

struct Worktree: Decodable {
    let name: String
    let windows: [Window]

    struct Window: Decodable {
        let pane: String?
        let machine: String?
        let since: TimeInterval?
        let agent: String
        let working: Bool
        let inbox: Inbox?

        var label: String {
            if let pane, !pane.isEmpty { return "s" + pane.drop(while: { $0 == "%" }) }
            return agent
        }
    }

    struct Inbox: Decodable {
        let question: String?
        let prompt: String?
        let write_in: Int?
        let options: [String]
        let notes: [String]
        let doing: String
        let sign_in: Bool
    }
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

    func written(_ text: String, selected: Set<Int>) -> Answer {
        Answer(question: self, text: text, ticked: multi ? options.indices.map { selected.contains($0 + 1) } : nil)
    }
}

struct SessionState: Decodable {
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

    var activePrompt: String? { unconfirmed == true ? nil : pending }
}

struct Turn: Decodable, Identifiable, Equatable {
    let n: UInt64
    let kind: String
    let text: String
    let status: String
    let at: String
    let note: String
    var answer: String?
    var question: UInt64?
    var before = false
    var previousIndex = 0

    private enum CodingKeys: String, CodingKey { case n, kind, text, status, at, note, answer, question }
    var id: String { before ? "previous-\(previousIndex)" : String(n) }
}

enum ReconnectFailure: String { case gone, occupied }

enum Packet: Decodable {
    case greeting(Greeting), inbox([Worktree]), opened, state(SessionState), reset(Int), turn(Turn)
    case reply(Int, String?, withdrawn: Bool = false, code: ReconnectFailure? = nil), failed(String), note(String), other

    private enum Key: CodingKey { case connect, event, id, result, withdrawn, error, code, turn, before, count, text }

    init(from decoder: Decoder) throws {
        if var array = try? decoder.unkeyedContainer() {
            var trees: [Worktree] = []
            while !array.isAtEnd { trees.append(try array.decode(Worktree.self)) }
            self = .inbox(trees)
            return
        }
        let fields = try decoder.container(keyedBy: Key.self)
        if fields.contains(.connect) {
            let greeting = try Greeting(from: decoder)
            guard greeting.connect == 1, greeting.koala == 1 else { throw ConnectionError.incompatible }
            self = .greeting(greeting)
        } else if let id = try fields.decodeIfPresent(Int.self, forKey: .id) {
            let result = try? fields.nestedContainer(keyedBy: Key.self, forKey: .result)
            self = .reply(id, try fields.decodeIfPresent(String.self, forKey: .error),
                          withdrawn: try result?.decodeIfPresent(Bool.self, forKey: .withdrawn) ?? false,
                          code: try fields.decodeIfPresent(String.self, forKey: .code).flatMap(ReconnectFailure.init))
        } else if fields.contains(.error) && !fields.contains(.event) {
            throw ConnectionError.remote(try fields.decode(String.self, forKey: .error))
        } else {
            switch try fields.decode(String.self, forKey: .event) {
            case "opened": self = .opened
            case "state": self = .state(try SessionState(from: decoder))
            case "reset": self = .reset(try fields.decode(Int.self, forKey: .count))
            case "turn":
                var turn = try fields.decode(Turn.self, forKey: .turn)
                turn.before = try fields.decodeIfPresent(Bool.self, forKey: .before) ?? false
                self = .turn(turn)
            case "send_failed": self = .failed(try fields.decode(String.self, forKey: .error))
            case "note": self = .note(try fields.decode(String.self, forKey: .text))
            default: self = .other
            }
        }
    }
}

struct Transcript {
    private(set) var turns: [Turn] = []
    private var snapshot: [Turn] = []
    private var remaining = 0
    var replaying: Bool { remaining > 0 }

    mutating func reset(_ count: Int) {
        snapshot = []
        remaining = count
        if count == 0 { turns = [] }
    }

    mutating func update(_ turn: Turn) {
        // Earlier threads arrive in order and can each start at turn one. Only live turns update by n.
        var turn = turn
        if turn.before { turn.previousIndex = replaying ? snapshot.count : turns.count }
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
    case say, answer, interrupt, reconnect, model, ping
    case inboxAnswer = "inbox-answer"
}

struct Request<Parameters: Encodable>: Encodable {
    let id: Int
    let method: Method
    let params: Parameters
}

struct Say: Encodable {
    let text: String
    let prompt = true
}

struct Answer: Encodable {
    let question: Question
    var n: [Int]?
    var text: String?
    var ticked: [Bool]?
}

struct InboxAnswer: Encodable, Equatable {
    let worktree: String
    let pane: String
    let prompt: String
    let n: Int
}
