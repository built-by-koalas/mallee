import Foundation
import Observation

@MainActor protocol ChatTransport: AnyObject {
    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws
    func send(_ bytes: Data) async throws
}

@MainActor @Observable
final class Chat {
    private(set) var machine: Machine?
    private(set) var verification: Machine?
    private(set) var connectingTo: Machine?
    var connecting: Bool { connectingTo != nil }
    private(set) var connected = false
    private(set) var conversationGone = false
    private(set) var session: SessionState?
    private(set) var transcript = Transcript()
    private(set) var worktrees: [Worktree] = []
    private(set) var machines: [String] = []
    private(set) var projects: [String] = []
    private(set) var effort: Effort = .medium
    private(set) var sending: String?
    private var sentAfterTurn: UInt64 = 0
    enum InterruptedSend { case unconfirmed, accepted(String) }
    var interruptedSend: InterruptedSend?
    private var answeredInbox: [Int: InboxAnswer] = [:]
    var draft = ""
    var selected: Set<Int> = []
    var notice: String?

    private let makeTransport: () -> any ChatTransport
    private let pingInterval: Duration
    private var link: (any ChatTransport)?
    private var listener: Task<Void, Never>?
    private var heartbeat: Task<Void, Never>?
    private var write: Task<Void, Never>?
    private var requestID = 0
    private var requests: [Int: Method] = [:]
    private var writtenAnswer: String?
    private var answeredQuestion: Question?
    private var greeted = false
    private var rejoining: [String: String]?
    private var retry: Task<Void, Never>?
    private var retries = 0
    private let defaults: UserDefaults

    init(defaults: UserDefaults = .standard, pingInterval: Duration = .seconds(15),
         makeTransport: @escaping () -> any ChatTransport = { SSH() }) {
        self.defaults = defaults
        self.pingInterval = pingInterval
        self.makeTransport = makeTransport
        if let data = defaults.data(forKey: "machine") {
            machine = try? JSONDecoder().decode(Machine.self, from: data)
        }
    }

    var working: Bool {
        guard connected, session?.asks == nil, session?.sign_in != true else { return false }
        return sending != nil || session?.starting == true || session?.busy == true || session?.pending != nil
    }

    var pending: String? { sending ?? session?.pending }
    var answering: Bool {
        answeredQuestion != nil || requests.values.contains(.answer) || requests.values.contains(.inboxAnswer)
    }
    var empty: Bool {
        transcript.turns.isEmpty && pending == nil && !working && session?.asks == nil && session?.sign_in != true
    }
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
        open(chosen, new: new)
    }

    func confirmHost() {
        guard let verification else { return }
        open(verification, new: false)
    }

    private func open(_ chosen: Machine, new: Bool) {
        suspend()
        connectingTo = chosen
        conversationGone = false
        notice = nil
        rejoining = !new && chosen == machine ? defaults.dictionary(forKey: "conversation") as? [String: String] : nil
        let connection = makeTransport()
        link = connection
        // Only first pairing may join a free pane. A saved account must resume exactly or start clean.
        let paired = chosen.host == machine?.host && chosen.port == machine?.port && chosen.user == machine?.user
        let command = chosen.command(new: new || paired, effort: effort)
        listener = Task { [weak self] in
            do {
                try Task.checkCancellation()
                try await connection.run(chosen, command: command) { data in
                    guard let self, self.link === connection else { throw CancellationError() }
                    try self.receive(JSONDecoder().decode(Packet.self, from: data))
                }
            } catch {
                guard let self, self.link === connection else { return }
                self.suspend()
                if case ConnectionError.verify(let fingerprint) = error {
                    self.verification = chosen
                    self.verification?.fingerprint = fingerprint
                } else {
                    self.notice = error.localizedDescription
                }
            }
        }
    }

    func suspend() {
        if let sending {
            if link != nil && !requests.values.contains(.say) {
                // Mallee queued the prompt, but its conversation hasn't confirmed delivery.
                interruptedSend = .accepted(sending)
                self.sending = nil
            } else {
                interruptedSend = .unconfirmed
                recoverDraft()
            }
        }
        link = nil
        listener?.cancel()
        listener = nil
        heartbeat?.cancel()
        heartbeat = nil
        retry?.cancel()
        retry = nil
        retries = 0
        rejoining = nil
        write?.cancel()
        write = nil
        connectingTo = nil
        connected = false
        verification = nil
        session = nil
        requests.removeAll()
        writtenAnswer = nil
        answeredQuestion = nil
        answeredInbox.removeAll()
        greeted = false
    }

    func forget() {
        suspend()
        conversationGone = false
        machine = nil
        interruptedSend = nil
        draft = ""
        defaults.removeObject(forKey: "machine")
        defaults.removeObject(forKey: "conversation")
        transcript = Transcript()
        worktrees = []
        machines = []
        projects = []
        notice = nil
    }

    func restoreAccepted() {
        guard case .accepted(let text) = interruptedSend else { return }
        draft = draft.isEmpty ? text : text + "\n" + draft
        interruptedSend = nil
    }

    private func recoverDraft() {
        guard let sending else { return }
        draft = draft.isEmpty ? sending : sending + "\n" + draft
        self.sending = nil
    }

    private func gone(_ message: String) {
        suspend()
        defaults.removeObject(forKey: "conversation")
        conversationGone = true
        notice = message
    }

    // Reuse the authenticated link for 47 seconds, long enough for the old follower to expire.
    private func retryOccupied(_ message: String) throws {
        guard let link, let rejoining, retries < 8 else { throw ConnectionError.remote(message) }
        let delay = 1 << min(retries, 3)
        retries += 1
        notice = "Waiting for the other connection to close…"
        retry = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled, let self, self.link === link, self.rejoining == rejoining else { return }
            self.request(.reconnect, rejoining)
        }
    }

    func receive(_ packet: Packet) throws {
        if case .greeting(let hello) = packet, !greeted {
            machines = hello.machines ?? []
            projects = hello.projects ?? []
            greeted = true
            if let link {
                request(.ping, [String: String]())
                heartbeat = Task { [weak self, pingInterval] in
                    while !Task.isCancelled {
                        try? await Task.sleep(for: pingInterval)
                        guard !Task.isCancelled, let self, self.link === link else { return }
                        if self.requests.values.contains(.ping) {
                            self.suspend()
                            self.notice = ConnectionError.closed.localizedDescription
                            return
                        }
                        self.request(.ping, [String: String]())
                    }
                }
            }
            return
        }
        guard greeted else { throw ConnectionError.incompatible }
        switch packet {
        case .opened:
            if let connectingTo {
                if rejoining == nil {
                    transcript = Transcript()
                    worktrees = []
                    interruptedSend = nil
                    defaults.removeObject(forKey: "conversation")
                }
                defaults.set(try JSONEncoder().encode(connectingTo), forKey: "machine")
                machine = connectingTo
            }
            if let rejoining { request(.reconnect, rejoining) }
        case .state(let state):
            if let rejoining {
                if state.conv.isEmpty { return }
                guard state.conv == rejoining["id"], state.pane == rejoining["pane"] else {
                    return gone("The saved conversation changed.")
                }
                retry?.cancel()
                notice = nil
                self.rejoining = nil
            }
            connectingTo = nil
            connected = true
            let previous = session
            session = state
            if previous?.asks != state.asks {
                let ticks = state.asks?.ticked ?? []
                selected = Set(ticks.indices.filter { ticks[$0] && $0 + 1 != state.asks?.write_in }.map { $0 + 1 })
            }
            if state.asks != answeredQuestion { answeredQuestion = nil }
            if let sending, state.pending == nil && !state.starting && !requests.values.contains(.say)
                && (state.interrupted || !state.busy) {
                // An idle agent (including Stop) need not have recorded the prompt yet.
                interruptedSend = .accepted(sending)
                self.sending = nil
            }
            if let selected = Effort(rawValue: state.effort) { effort = selected }
            if !state.conv.isEmpty && !state.pane.isEmpty && (state.conv != previous?.conv || state.pane != previous?.pane) {
                defaults.set(["id": state.conv, "pane": state.pane], forKey: "conversation")
            }
        case .reset(let count):
            transcript.reset(count)
        case .turn(let turn):
            let replay = transcript.replaying
            transcript.update(turn)
            guard !transcript.replaying else { return }
            let expected: String
            if let sending { expected = sending }
            else if case .accepted(let text) = interruptedSend { expected = text }
            else { return }
            func confirms(_ t: Turn) -> Bool {
                !t.before && t.kind == "asked" && t.n > sentAfterTurn
                    && t.text.split(whereSeparator: \.isWhitespace) == expected.split(whereSeparator: \.isWhitespace)
            }
            if replay ? transcript.turns.contains(where: confirms) : confirms(turn) {
                sending = nil
                interruptedSend = nil
            }
        case .inbox(let worktrees):
            self.worktrees = worktrees
            answeredInbox = answeredInbox.filter { current($0.value) }
        case .reply(let id, let error, let withdrawn, let code):
            let method = requests.removeValue(forKey: id)
            if let error {
                if method == .say { recoverDraft() }
                if method == .answer { answeredQuestion = nil }
                if method == .inboxAnswer { answeredInbox[id] = nil }
                if method == .reconnect {
                    switch code {
                    case .gone: return gone(error)
                    case .occupied: return try retryOccupied(error)
                    case nil: throw ConnectionError.remote(error)
                    }
                }
                notice = error
            } else if method == .interrupt && withdrawn {
                recoverDraft()
            } else if method == .say && sending?.first == "/" {
                sending = nil
            } else if method == .answer && draft == writtenAnswer {
                draft = ""
            }
            if method == .answer { writtenAnswer = nil }
        case .failed(let message):
            recoverDraft()
            notice = message
        case .note(let text):
            if text == "Interrupted" && interruptedSend != nil { return }
            if !text.isEmpty && !text.hasPrefix("starting ") { notice = text }
        case .greeting, .other: break
        }
    }

    func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard connected, !transcript.replaying, !text.isEmpty, !working, !answering, session?.sign_in != true else { return }
        if let question = session?.asks {
            guard question.custom else {
                notice = "Choose an answer first."
                return
            }
            answeredQuestion = question
            writtenAnswer = draft
            request(.answer, question.written(text, selected: selected))
        } else {
            interruptedSend = nil
            sentAfterTurn = transcript.turns.lazy.filter { !$0.before }.map(\.n).max() ?? 0
            sending = text
            draft = ""
            request(.say, Say(text: text))
        }
    }

    func answer(_ question: Question, choices: [Int]) {
        guard connected, !answering, session?.asks == question else { return }
        answeredQuestion = question
        request(.answer, Answer(question: question, n: choices))
    }

    func answer(_ choice: InboxAnswer) {
        guard connected, !answering, !answered(pane: choice.pane), current(choice) else { return }
        if let id = request(.inboxAnswer, choice) { answeredInbox[id] = choice }
    }

    func answered(pane: String) -> Bool {
        answeredInbox.values.contains { $0.pane == pane }
    }

    private func current(_ choice: InboxAnswer) -> Bool {
        let tree = worktrees.first { $0.name == choice.worktree }
        let item = tree?.windows.first { $0.pane == choice.pane }?.inbox
        return item?.prompt == choice.prompt && item?.write_in != choice.n && choice.n > 0 && choice.n <= (item?.options.count ?? 0)
    }

    func stop() {
        guard working, session?.stopping != true, !requests.values.contains(.interrupt) else { return }
        request(.interrupt, [String: String]())
    }

    func setEffort(_ value: Effort) {
        guard !working, session?.asks == nil else { return }
        effort = value
        if connected && session?.pane.isEmpty == false {
            request(.model, ["model": "opus", "effort": value.rawValue])
        } else if connected {
            connect(new: true)
        }
    }

    @discardableResult
    private func request(_ method: Method, _ params: some Encodable) -> Int? {
        guard let connection = link else { return nil }
        if method != .ping && method != .reconnect { notice = nil }
        requestID += 1
        let message = Request(id: requestID, method: method, params: params)
        requests[requestID] = method
        let previous = write
        write = Task {
            await previous?.value
            guard !Task.isCancelled, link === connection else { return }
            do {
                try await connection.send(JSONEncoder().encode(message))
            } catch {
                guard link === connection else { return }
                suspend()
                notice = error.localizedDescription
            }
        }
        return requestID
    }
}
