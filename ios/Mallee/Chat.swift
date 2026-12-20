import Foundation
import Observation

@MainActor @Observable
final class Chat {
    private(set) var machine: Machine?
    private(set) var verification: String?
    private(set) var connecting = false
    private(set) var connected = false
    private(set) var session: SessionState?
    private(set) var transcript = Transcript()
    private(set) var worktrees: [Worktree] = []
    private(set) var machines: [String] = []
    private(set) var projects: [String] = []
    private(set) var effort: Effort = .medium
    private(set) var sending: String?
    private(set) var answering = false
    var draft = ""
    var notice: String?

    private var link: SSH?
    private var listener: Task<Void, Never>?
    private var requestID = 0
    private var requests: [Int: Method] = [:]
    private var writtenAnswer: String?
    private var greeted = false
    private var rejoining = false
    private var fresh = false
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        if let data = defaults.data(forKey: "machine") {
            machine = try? JSONDecoder().decode(Machine.self, from: data)
        }
    }

    var working: Bool {
        guard connected, session?.asks == nil, session?.sign_in != true else { return false }
        return sending != nil || session?.starting == true || session?.busy == true || session?.pending != nil
    }

    var pending: String? { sending ?? session?.pending }
    var empty: Bool { transcript.turns.isEmpty && pending == nil && !working && session?.asks == nil }
    var windows: [Worktree.Window] { worktrees.flatMap(\.windows) }
    var mentions: [String] {
        let names = windows.map(\.label) + machines + worktrees.map(\.name) + projects.map { URL(filePath: $0).lastPathComponent }
        return Set(names).sorted()
    }

    func connect(to target: Machine? = nil, new: Bool = false) {
        guard var chosen = target ?? machine, chosen.valid else { return }
        if chosen.host == machine?.host && chosen.port == machine?.port {
            chosen.fingerprint = machine?.fingerprint
        } else {
            chosen.fingerprint = nil
        }
        let changed = chosen != machine
        suspend()
        if changed || new {
            transcript = Transcript()
            worktrees = []
            machines = []
            projects = []
            defaults.removeObject(forKey: "conversation")
            fresh = new
        }
        machine = chosen
        connecting = true
        greeted = false
        notice = nil
        verification = nil
        rejoining = defaults.dictionary(forKey: "conversation") != nil
        let connection = SSH()
        link = connection
        let command = chosen.command(new: fresh || rejoining, effort: effort)
        listener = Task { [weak self] in
            do {
                try await connection.run(chosen, command: command) { data in
                    guard let self, self.link === connection else { throw CancellationError() }
                    try self.receive(JSONDecoder().decode(Packet.self, from: data))
                }
            } catch {
                guard let self, self.link === connection else { return }
                self.suspend()
                if case ConnectionError.verify(let fingerprint) = error {
                    self.verification = fingerprint
                } else {
                    self.notice = error.localizedDescription
                }
            }
        }
    }

    func confirmHost() {
        guard let verification else { return }
        machine?.fingerprint = verification
        connect()
    }

    func suspend() {
        link = nil
        listener?.cancel()
        listener = nil
        connecting = false
        connected = false
        verification = nil
        session = nil
        requests.removeAll()
        writtenAnswer = nil
        answering = false
        recoverDraft()
    }

    func forget() {
        suspend()
        machine = nil
        defaults.removeObject(forKey: "machine")
        defaults.removeObject(forKey: "conversation")
        transcript = Transcript()
        worktrees = []
        machines = []
        projects = []
        notice = nil
        fresh = false
    }

    private func recoverDraft() {
        if let sending {
            draft = draft.isEmpty ? sending : sending + "\n" + draft
            self.sending = nil
        }
    }

    func receive(_ packet: Packet) throws {
        if case .greeting(let hello) = packet, !greeted {
            machines = hello.machines ?? []
            projects = hello.projects ?? []
            greeted = true
            return
        }
        guard greeted else { throw ConnectionError.incompatible }
        switch packet {
        case .opened:
            if let machine { defaults.set(try JSONEncoder().encode(machine), forKey: "machine") }
            if rejoining, let target = defaults.dictionary(forKey: "conversation") as? [String: String] {
                request(.reconnect, target)
            }
        case .state(let state):
            if rejoining && state.conv.isEmpty { return }
            rejoining = false
            connecting = false
            connected = true
            let previous = session
            session = state
            if previous?.pending != nil && state.pending == nil { sending = nil }
            if let selected = Effort(rawValue: state.effort) { effort = selected }
            if !state.conv.isEmpty && !state.pane.isEmpty && (state.conv != previous?.conv || state.pane != previous?.pane) {
                defaults.set(["id": state.conv, "pane": state.pane], forKey: "conversation")
                fresh = false
            }
            if state.interrupted { sending = nil }
        case .reset(let count):
            transcript.reset(count)
        case .turn(let turn):
            transcript.update(turn)
            if turn.kind == "asked" && turn.text == sending { sending = nil }
        case .inbox(let worktrees):
            self.worktrees = worktrees
        case .reply(let id, let error):
            let method = requests.removeValue(forKey: id)
            if method == .answer || method == .inboxAnswer { answering = false }
            if let error {
                if method == .say { recoverDraft() }
                if method == .reconnect { throw ConnectionError.remote(error) }
                notice = error
            } else if method == .interrupt || (method == .say && sending?.first == "/") {
                sending = nil
            } else if method == .answer && draft == writtenAnswer {
                draft = ""
            }
            if method == .answer { writtenAnswer = nil }
        case .failed(let message):
            recoverDraft()
            notice = message
        case .note(let text):
            if !text.isEmpty && !text.hasPrefix("starting ") { notice = text }
        case .greeting, .other: break
        }
    }

    func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard connected, !text.isEmpty, !working, !answering, session?.sign_in != true else { return }
        if let question = session?.asks {
            guard question.custom else {
                notice = "Choose an answer first."
                return
            }
            answering = true
            writtenAnswer = draft
            request(.answer, Answer(question: question, text: text))
        } else {
            sending = text
            draft = ""
            request(.say, Say(text: text))
        }
    }

    func answer(_ question: Question, choices: [Int]) {
        guard connected, !answering, session?.asks == question else { return }
        answering = true
        request(.answer, Answer(question: question, n: choices))
    }

    func answer(_ choice: InboxAnswer) {
        guard connected, !answering else { return }
        answering = true
        request(.inboxAnswer, choice)
    }

    func stop() {
        guard working, session?.stopping != true else { return }
        request(.interrupt, [String: String]())
    }

    func setEffort(_ value: Effort) {
        guard !working, session?.asks == nil else { return }
        effort = value
        if connected && session?.pane.isEmpty == false {
            request(.model, ["model": "opus", "effort": value.rawValue])
        } else if connected {
            fresh = true
            connect()
        }
    }

    private func request(_ method: Method, _ params: some Encodable) {
        guard let connection = link else { return }
        notice = nil
        requestID += 1
        let message = Request(id: requestID, method: method, params: params)
        requests[requestID] = method
        Task {
            guard link === connection else { return }
            do {
                try await connection.send(JSONEncoder().encode(message))
            } catch {
                guard link === connection else { return }
                suspend()
                notice = error.localizedDescription
            }
        }
    }
}
