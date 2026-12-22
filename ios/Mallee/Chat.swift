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
    private(set) var session: SessionState?
    private(set) var transcript = Transcript()
    private var windows: [Worktree.Window] = []
    private(set) var koalas: [Koala] = []
    private(set) var agents: [Agent] = []
    private(set) var hasHome = false
    // The host said that this phone's key can still run any command there.
    private(set) var openKey = false
    // The host whose open key the person put away for later: until the app starts again.
    var openKeyLater: String?
    var showsOpenKey: Bool { connected && openKey && machine?.host != openKeyLater }
    private(set) var list: ThreadList?
    // The thread on screen, and the ones it was opened from. Both outlive a dropped link, so reconnecting returns here.
    private(set) var thread: String?
    private var trail: [String] = []
    // Asked for, not yet answered. Until the host agrees the earlier thread stays open and its events still count.
    private var wanted: (thread: String, trail: [String])?
    var watched = true
    // Called after the thread list or the open thread changed.
    @ObservationIgnored var heard: (() -> Void)?
    var choosing = false
    private var chooseOnConnect = false
    private(set) var loadingList = false
    private(set) var opening = false
    private var expected: KoalaTarget?
    private var editor: KoalaTarget?
    private struct WriteIn: Equatable {
        let request: String
        let text: String
    }
    private struct Edit {
        let draft: String
        let writeIn: WriteIn?
        let interrupted: InterruptedSend?
        let sentAfter: UInt64?
        var notice: String?     // why these words came back, said once the thread is open
    }
    private var edits: [KoalaTarget: Edit] = [:]
    private(set) var sending: String?
    private var sentAfterTurn: UInt64?
    // `started` are the first words of a new thread. The host tells if they could not be typed, so nothing is asked of the
    // person until the link is lost.
    enum InterruptedSend { case unconfirmed, accepted(String), unassigned(String), started(String) }
    var interruptedSend: InterruptedSend?
    private var message = ""
    private var writeIn: WriteIn?
    private var stopAfterSend = false
    var draft: String {
        get {
            guard let ask = session?.asks else { return message }
            return ask.request == writeIn?.request ? writeIn?.text ?? "" : ""
        }
        set {
            if let ask = session?.asks {
                guard ask.custom, let request = ask.request else { return }
                writeIn = newValue.isEmpty ? nil : WriteIn(request: request, text: newValue)
            } else { message = newValue }
        }
    }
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
    private var waiting: [Int: CheckedContinuation<Outcome, any Error>] = [:]
    // Sent with a request of the pages, kept until it is known that the agent has them.
    private var beginnings: [Int: String] = [:]
    private var comments: [Int: PlanComment] = [:]
    private var commented: PlanComment?
    // A comment the agent never got. The Plan page takes the words back.
    struct Returned: Equatable {
        let comment: PlanComment
        let reason: String
    }
    var returned: Returned?
    // Steps the person refused or stopped from here.
    private(set) var ended: [String: Exchange.Phase] = [:]
    private var refusing: String?
    private var halting: [String] = []
    private var writtenAnswer: WriteIn?
    private var answeredQuestion: Question?
    private var greeted = false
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
        return pending != nil || session?.starting == true || session?.busy == true
    }

    var moment: Exchange.Moment {
        if let asks = session?.asks { return asks.kind == "question" ? .working : .asking }
        return working ? .working : .past
    }
    var pending: String? { sending ?? session?.activePrompt }
    var answering: Bool {
        answeredQuestion != nil || requests.values.contains(.answer)
    }
    var empty: Bool {
        transcript.turns.isEmpty && pending == nil && !working && session?.asks == nil && session?.sign_in != true
    }
    var onHome: Bool {
        if hasHome && thread == nil && !opening && session?.target == nil { return true }
        return connected && !opening && !loadingList && thread == nil && session?.target == nil
    }
    var navigating: Bool {
        requests.values.contains { $0 == .new || $0 == .select || $0 == .home || $0 == .open }
            || (thread == nil && session?.starting == true)
    }
    var canNavigate: Bool {
        connected && !loadingList && !navigating && !requests.values.contains(.say)
            && !requests.values.contains(.answer) && !requests.values.contains(.interrupt)
    }
    // A machine that does not answer can hold an open for a while. Going back does not wait for it.
    var canLeaveOpening: Bool { connected && requests.values.contains(.open) }
    var canSend: Bool {
        connected && session?.starting != true && !loadingList && (session?.target != nil || thread != nil) && !opening && !navigating && !transcript.replaying
            && (!working || (hasHome && pending == nil)) && !answering && session?.sign_in != true
    }

    func connect(to target: Machine? = nil, newKoala: Bool = false) {
        guard var chosen = target ?? machine, chosen.valid else { return }
        if chosen.host == machine?.host && chosen.port == machine?.port {
            chosen.fingerprint = machine?.fingerprint
        } else {
            chosen.fingerprint = nil
        }
        if target != nil || newKoala { chooseOnConnect = newKoala }
        open(chosen)
    }

    func confirmHost() {
        guard let verification else { return }
        open(verification)
    }

    private func open(_ chosen: Machine) {
        suspend()
        connectingTo = chosen
        notice = nil
        let connection = makeTransport()
        link = connection
        listener = Task { [weak self] in
            do {
                try Task.checkCancellation()
                try await connection.run(chosen, command: chosen.command) { data in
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
                    self.notice = ConnectionError.words(for: error, host: chosen.host)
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
        if case .started(let text) = interruptedSend { interruptedSend = .accepted(text) }
        for (key, edit) in edits {
            guard case .started(let text) = edit.interrupted else { continue }
            edits[key] = Edit(draft: edit.draft, writeIn: edit.writeIn, interrupted: .accepted(text), sentAfter: edit.sentAfter, notice: edit.notice)
        }
        beginnings = [:]
        comments = [:]
        refusing = nil
        halting = []
        link = nil
        listener?.cancel()
        listener = nil
        heartbeat?.cancel()
        heartbeat = nil
        retry?.cancel()
        retry = nil
        retries = 0
        expected = nil
        wanted = nil
        opening = false
        loadingList = false
        write?.cancel()
        write = nil
        connectingTo = nil
        connected = false
        choosing = false
        verification = nil
        session = nil
        requests.removeAll()
        let unanswered = waiting.values
        waiting = [:]
        for caller in unanswered { caller.resume(throwing: ConnectionError.closed) }
        stopAfterSend = false
        writtenAnswer = nil
        answeredQuestion = nil
        windows = []
        koalas = []
        agents = []
        greeted = false
        openKey = false
    }

    func forget() {
        suspend()
        machine = nil
        chooseOnConnect = false
        hasHome = false
        list = nil
        thread = nil
        trail = []
        interruptedSend = nil
        message = ""
        writeIn = nil
        defaults.removeObject(forKey: "machine")
        defaults.removeObject(forKey: "conversation")
        transcript = Transcript()
        editor = nil
        edits = [:]
        commented = nil
        returned = nil
        notice = nil
    }

    var restorableDraft: String? {
        switch interruptedSend {
        case .accepted(let text), .unassigned(let text): text
        default: nil
        }
    }

    func restoreDraft() {
        guard let text = restorableDraft else { return }
        message = message.isEmpty ? text : text + "\n" + message
        interruptedSend = nil
    }

    private func recoverDraft() {
        guard let sending else { return }
        message = message.isEmpty ? sending : sending + "\n" + message
        self.sending = nil
    }

    // Words that left here and may have reached the agent.
    private var sent: String? {
        if let sending { return sending }
        return interruptedSend?.words
    }

    // The conversation shows them: nothing is left to restore. A reopened thread's turns come before its state, and only
    // that brings its words back.
    private func confirm(_ turn: Turn? = nil) {
        guard let expected = sent?.split(whereSeparator: \.isWhitespace), !transcript.replaying, !requests.values.contains(.say),
              turn != nil || sentAfterTurn != nil else { return }
        let after = sentAfterTurn ?? 0
        guard (turn.map { [$0] } ?? transcript.turns).contains(where: {
            !$0.before && $0.kind == "asked" && $0.n > after && $0.text.split(whereSeparator: \.isWhitespace) == expected
        }) else { return }
        sending = nil
        interruptedSend = nil
    }

    // Keep unsent text in memory and only offer it again in its original conversation.
    private func moveEditor(to target: KoalaTarget?) {
        guard editor != target else { return }
        if let old = editor, let target, old.samePane(as: target), old.conv.isEmpty, sending != nil, message.isEmpty {
            editor = target
            return
        }
        if let editor {
            if !message.isEmpty || writeIn != nil || interruptedSend != nil || sending != nil {
                edits[editor] = Edit(draft: message, writeIn: writeIn, interrupted: sending.map(InterruptedSend.accepted) ?? interruptedSend,
                                     sentAfter: sentAfterTurn)
            }
            message = ""
            writeIn = nil
            interruptedSend = nil
            sending = nil
        }
        editor = target
        guard let target else { return }
        let unnamed = KoalaTarget(pane: target.pane, pid: target.pid, agent: target.agent, conv: "")
        if !target.conv.isEmpty, let edit = edits.removeValue(forKey: target) {
            message = edit.draft
            writeIn = edit.writeIn
            interruptedSend = edit.interrupted
            sentAfterTurn = edit.sentAfter
            if let reason = edit.notice { notice = reason }
        } else if let edit = edits.removeValue(forKey: unnamed) {
            // The same process may have resumed another chat. Write-ins also check the prompt ID.
            writeIn = edit.writeIn
            sentAfterTurn = edit.sentAfter
            interruptedSend = edit.draft.isEmpty ? edit.interrupted : .unassigned(edit.draft)
        }
    }

    var row: AgentThread? { list?.rows.first { $0.thread == thread } }

    // Every other thread is opened by its id, also before the list names it. A new koala has none.
    var isKoala: Bool { !hasHome || thread == nil || row?.koala == true }

    func open(_ id: String, from parent: String? = nil) {
        guard hasHome, canNavigate, id != thread else { return }
        show(id, trail: parent.map { trail + [$0] } ?? [])
    }

    private func show(_ id: String, trail: [String]) {
        expected = nil
        wanted = (id, trail)
        opening = true
        request(.open, ThreadID(thread: id))
    }

    // Where a notification leads. Without a link it is what opens once there is one. Nowhere is home.
    func visit(_ id: String?) {
        guard id != thread else { return }
        if connected { return id.map { open($0) } ?? home() }
        leave()
        thread = id
    }

    // A helper goes back to the thread it was opened from.
    func back() {
        if canLeaveOpening, let wanted {
            // The host drops the earlier open. Whatever it still answers to it means nothing here.
            requests = requests.filter { $0.value != .open }
            self.wanted = nil
            opening = false
            if let thread, thread != wanted.thread { return show(thread, trail: trail) }
        }
        if let parent = trail.last, canNavigate { show(parent, trail: trail.dropLast()) }
        else if canNavigate { home() }
        else if !connected && !connecting { leave() } // Nothing to let go of. The last list stays readable.
    }

    // Words kept under the id a thread had before its agent gave it a lasting one, also when that came with nothing open.
    private func adopt() {
        for row in list?.threads ?? [] {
            guard let was = row.was, was != row.thread, let old = edits.removeValue(forKey: .thread(was)) else { continue }
            let new = edits[.thread(row.thread)]
            edits[.thread(row.thread)] = Edit(draft: [old.draft, new?.draft ?? ""].filter { !$0.isEmpty }.joined(separator: "\n"),
                                              writeIn: new?.writeIn ?? old.writeIn, interrupted: new?.interrupted ?? old.interrupted,
                                              sentAfter: new?.sentAfter ?? old.sentAfter, notice: new?.notice ?? old.notice)
        }
    }

    // The same thread under its lasting id. Everything kept under the first one moves along.
    private func rename(_ old: String, to new: String) {
        thread = new
        trail = trail.map { $0 == old ? new : $0 }
        if editor == .thread(old) { editor = .thread(new) }
        if let edit = edits.removeValue(forKey: .thread(old)) { edits[.thread(new)] = edit }
    }

    private func leave() {
        thread = nil
        trail = []
        moveEditor(to: nil)
        transcript = Transcript()
    }

    private func markRead() {
        guard watched, let thread, list?.threads.contains(where: { $0.thread == thread && $0.state == .unread }) == true,
              !requests.values.contains(.read) else { return }
        request(.read, ThreadID(thread: thread))
    }

    func home() {
        guard canNavigate else { return }
        retry?.cancel()
        expected = nil
        request(.home, [String: String]())
    }

    func select(_ target: KoalaTarget) {
        guard canNavigate, target != session?.target, koalas.contains(where: { $0.target == target }) else { return }
        retries = 0
        expected = target
        opening = true
        request(.select, Selection(target: target))
    }

    func canStart(_ choice: NewKoala) -> Bool {
        guard canNavigate, !opening, let agent = agents.first(where: { $0.installed && $0.name == choice.agent }) else { return false }
        return (choice.model.isEmpty || agent.models.contains(where: { $0.id == choice.model }))
            && (choice.effort.isEmpty || agent.efforts.contains(choice.effort))
    }

    func start(_ choice: NewKoala) -> Bool {
        guard canStart(choice), request(.new, choice) != nil else { return false }
        expected = nil
        opening = true
        return true
    }

    // Reuse the authenticated link long enough for a disconnected phone's lease to expire.
    private func retryOccupied() -> Bool {
        guard let link, let expected, retries < 8 else { return false }
        let delay = 1 << min(retries, 3)
        retries += 1
        notice = "Waiting for the other phone connection to close…"
        retry = Task { [weak self] in
            try? await Task.sleep(for: .seconds(delay))
            guard !Task.isCancelled, let self, self.link === link, self.expected == expected else { return }
            self.request(.select, Selection(target: expected))
        }
        return true
    }

    func receive(_ packet: Packet) throws {
        if case .greeting(let hello) = packet, !greeted {
            greeted = true
            hasHome = hello.home != nil
            openKey = hello.only_mallee == false
            if !hasHome {
                // An older mallee knows no threads. Its koalas are the way in, and drafts wait for a newer one.
                moveEditor(to: nil)
                thread = nil
                trail = []
                list = nil
            }
            if let link {
                request(.ping, [String: String]())
                heartbeat = Task { [weak self, pingInterval] in
                    var late = false
                    while !Task.isCancelled {
                        try? await Task.sleep(for: pingInterval)
                        guard !Task.isCancelled, let self, self.link === link else { return }
                        if self.requests.values.contains(.ping) {
                            // The host answers in turn, and typing to a slow agent takes it up to 20 seconds.
                            if !late && self.requests.values.contains(where: { $0 != .ping }) {
                                late = true
                                continue
                            }
                            self.suspend()
                            self.notice = ConnectionError.closed.localizedDescription
                            return
                        }
                        late = false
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
                if let machine, machine != connectingTo {
                    edits = [:]
                    editor = nil
                    message = ""
                    writeIn = nil
                    interruptedSend = nil
                    list = nil
                    thread = nil
                    trail = []
                    commented = nil
                    returned = nil
                    defaults.removeObject(forKey: "conversation")
                }
                defaults.set(try JSONEncoder().encode(connectingTo), forKey: "machine")
                machine = connectingTo
            }
            transcript = Transcript()
            connectingTo = nil
            connected = true
            loadingList = true
            if hasHome { request(.watch, ["changes": true]) }
        case .threads(let threads):
            list = threads.applied(to: list)
            adopt()
            markRead()
            heard?()
        case .windows(let list):
            windows = list
            transcript.bind(list)
        case .agents(let list):
            var seen = Set<String>()
            agents = list.filter { !$0.name.isEmpty && seen.insert($0.name).inserted }
        case .koalas(let list):
            var seen = Set<String>()
            koalas = list.filter { !$0.target.pane.isEmpty && $0.target.pid > 0 && seen.insert($0.id).inserted }
            guard loadingList else { return }
            loadingList = false
            if chooseOnConnect {
                chooseOnConnect = false
                moveEditor(to: nil)
                choosing = true
                return
            }
            if hasHome {
                if let thread { show(thread, trail: trail) } else { moveEditor(to: nil) }
                return
            }
            let saved = defaults.data(forKey: "conversation").flatMap { try? JSONDecoder().decode(KoalaTarget.self, from: $0) }
            if let active = koalas.first(where: \.current) ?? koalas.first(where: { $0.target == saved }) {
                select(active.target)
            } else {
                moveEditor(to: nil)
                defaults.removeObject(forKey: "conversation")
            }
        case .state(let state):
            // A thread whose opening was left behind can still send a few lines on the way home.
            if thread == nil && state.thread != nil && requests.values.contains(.home) { return }
            let previous = session
            if let opened = thread {
                guard let thread = state.thread, thread == opened || state.was == opened else { return }
                if thread != opened { rename(opened, to: thread) }
                if let target = state.target {
                    guard target.pid > 0, !target.pane.isEmpty else { throw ConnectionError.incompatible }
                }
                if wanted == nil {
                    if opening { notice = nil }
                    opening = false
                }
                adopt()
                moveEditor(to: .thread(thread))
                confirm()
            } else if let target = state.target {
                guard target.pane == state.pane, target.agent == state.agent, target.conv == state.conv,
                      target.pid > 0, !target.pane.isEmpty else { throw ConnectionError.incompatible }
                if let expected, !requests.values.contains(.select) {
                    guard expected.samePane(as: target) else { throw ConnectionError.incompatible }
                    if target.conv.isEmpty && !expected.conv.isEmpty { return }
                    guard expected.conv.isEmpty || target.conv == expected.conv else { throw ConnectionError.incompatible }
                }
                if !navigating || previous?.starting == true {
                    if opening { notice = nil }
                    opening = false
                    expected = nil
                    moveEditor(to: target)
                    if target != previous?.target {
                        defaults.set(try JSONEncoder().encode(target), forKey: "conversation")
                    }
                }
            } else if !state.starting && previous?.starting == true {
                // The process started but its pane could not be claimed.
                opening = false
            } else if !state.starting && !navigating && previous?.target != nil {
                moveEditor(to: nil)
                defaults.removeObject(forKey: "conversation")
                transcript = Transcript()
                notice = "This koala has ended. Choose another or start a new one."
            }
            session = state
            if previous?.asks != state.asks {
                let ticks = state.asks?.ticked ?? []
                selected = Set(ticks.indices.filter { ticks[$0] && $0 + 1 != state.asks?.write_in }.map { $0 + 1 })
            }
            if state.asks != answeredQuestion { answeredQuestion = nil }
            heard?()
            if let sending, state.activePrompt == nil && !state.starting && !requests.values.contains(.say)
                && (state.interrupted || !state.busy) {
                // An idle agent (including Stop) need not have recorded the prompt yet.
                interruptedSend = .accepted(sending)
                self.sending = nil
            }
        case .reset(let count):
            transcript.reset(count)
        case .turn(let turn):
            let replay = transcript.replaying
            transcript.update(turn, windows: windows)
            // The host acknowledges a successful say before forwarding its turns.
            if requests.values.contains(.say) {
                if !turn.before { sentAfterTurn = max(sentAfterTurn ?? 0, turn.n) }
                return
            }
            guard !transcript.replaying else { return }
            if !replay && turn.kind == "asked" && commented?.thread == thread { commented = nil }
            guard sent != nil else { return }
            if replay && sentAfterTurn == nil {
                // The first batch for an existing chat can arrive after the write acknowledgement.
                sentAfterTurn = transcript.turns.last(where: { !$0.before })?.n ?? 0
                return
            }
            confirm(replay ? nil : turn)
        case .result(let id, let outcome):
            if case .started(let thread) = outcome, let text = beginnings.removeValue(forKey: id), edits[.thread(thread)] == nil {
                edits[.thread(thread)] = Edit(draft: "", writeIn: nil, interrupted: .started(text), sentAfter: 0)
            }
            requests[id] = nil
            waiting.removeValue(forKey: id)?.resume(returning: outcome)
        case .reply(let id, let error, let withdrawn, let code, let through):
            if let caller = waiting.removeValue(forKey: id) {
                requests[id] = nil
                beginnings[id] = nil
                if let comment = comments.removeValue(forKey: id), error == nil { commented = comment }
                if let error { caller.resume(throwing: Refused(message: error, code: code)) } else { caller.resume(returning: .done) }
                return
            }
            guard let method = requests.removeValue(forKey: id) else { return }
            if method == .read || method == .watch { return }
            if let error {
                if method == .say { recoverDraft() }
                if method == .answer { answeredQuestion = nil }
                if method == .select && code == .occupied && retryOccupied() { return }
                if method == .select || method == .new {
                    expected = nil
                    opening = false
                }
                if method == .open {
                    wanted = nil
                    opening = false
                    if session == nil { leave() } // A fresh link has no earlier thread to stay on.
                }
                if code == .gone && thread == nil && method != .open {
                    defaults.removeObject(forKey: "conversation")
                    if method != .select { home() }
                }
                notice = error
            } else if method == .home || method == .select || method == .new || method == .open {
                if method != .select || editor != expected || editor?.conv.isEmpty == true { moveEditor(to: nil) }
                session = nil
                selected = []
                answeredQuestion = nil
                transcript = Transcript()
                ended = [:]
                thread = method == .open ? wanted?.thread : nil
                trail = method == .open ? wanted?.trail ?? [] : []
                wanted = nil
                opening = method != .home
                // Going home after a refusal keeps the reason on screen.
                if method != .home { notice = nil }
                if method != .select { defaults.removeObject(forKey: "conversation") }
                markRead()
            } else if method == .interrupt && withdrawn {
                recoverDraft()
            } else if method == .say {
                // Neither shows up as a turn that could confirm it.
                if sending?.first == "/" || session?.transcript == false { sending = nil }
                if let through { sentAfterTurn = max(sentAfterTurn ?? 0, through) }
            } else if method == .answer && writeIn == writtenAnswer {
                writeIn = nil
            }
            if method == .answer {
                writtenAnswer = nil
                if error == nil, let step = refusing { ended[step] = .refused }
                refusing = nil
            }
            if method == .interrupt {
                if error == nil { for step in halting { ended[step] = .stopped } }
                halting = []
            }
            if method == .say && stopAfterSend {
                stopAfterSend = false
                if error == nil { stop() }
            }
        case .failed(let message, let told):
            let id = list?.threads.first { $0.was != nil && $0.was == told }?.thread ?? told
            // A comment's words go back to the plan they were written under.
            func giveBack(_ id: String?) -> String {
                guard let comment = commented, comment.thread == id else { return "" }
                commented = nil
                returned = Returned(comment: comment, reason: message)
                return " Your comment waits in the plan."
            }
            if let id, id != thread, told != thread, id != session?.was {
                // It was sent in a thread that is no longer open. The words wait there as its draft.
                var place = ""
                if let edit = edits[.thread(id)], let text = edit.interrupted?.words {
                    edits[.thread(id)] = Edit(draft: edit.draft.isEmpty ? text : text + "\n" + edit.draft, writeIn: edit.writeIn,
                                              interrupted: nil, sentAfter: edit.sentAfter, notice: message)
                } else { place = giveBack(id) }
                let title = list?.threads.first { $0.thread == id }?.label ?? "another thread"
                notice = "Not sent in “\(title)”: \(message)\(place)"
                return
            }
            stopAfterSend = false
            opening = false
            notice = message
            if sending != nil { recoverDraft() }
            else if let text = interruptedSend?.words {
                interruptedSend = .accepted(text)
                restoreDraft()
            } else { notice = message + giveBack(thread) }
        case .note(let text):
            if text == "Interrupted" && interruptedSend != nil { return }
            if !text.isEmpty && !text.hasPrefix("starting ") {
                if opening && expected == nil && session == nil && !navigating { opening = false }
                notice = text
            }
        case .greeting, .other: break
        }
    }

    func send() {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend, !text.isEmpty else { return }
        let target = session?.target
        if let question = session?.asks {
            guard !hasHome else { return write(question) }
            guard let target, question.request != nil, question.custom else {
                notice = "Choose an answer first."
                return
            }
            answeredQuestion = question
            writtenAnswer = writeIn
            request(.answer, question.written(text, selected: selected, target: target))
        } else {
            let steering = hasHome && working
            interruptedSend = nil
            if commented?.thread == thread { commented = nil }
            sentAfterTurn = transcript.turns.lazy.filter { !$0.before }.map(\.n).max()
            if let target, target.conv.isEmpty { sentAfterTurn = 0 }
            sending = text
            draft = ""
            request(.say, Say(target: target, thread: thread, text: text, steer: steering ? true : nil))
        }
    }

    func answer(_ question: Question, target: KoalaTarget, choices: [Int]) {
        guard canSend, target == session?.target, question.request != nil, session?.asks == question else { return }
        answeredQuestion = question
        // The host can't always tell a refused command from one that was stopped. This one is known.
        if question.kind == "permission", let deny = question.deny, choices == [deny],
           let step = transcript.exchanges.last?.steps.last, step.status.isEmpty { refusing = step.id }
        request(.answer, Answer(target: target, question: question, n: choices, thread: thread))
    }

    // Words instead of a choice, only for the question they were typed under.
    func write(_ question: Question) {
        let text = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard canSend, !text.isEmpty, question.custom, question.request != nil, session?.asks == question,
              let target = session?.target else { return }
        var answer = question.written(text, selected: selected, target: target)
        answer.thread = thread
        answeredQuestion = question
        writtenAnswer = writeIn
        request(.answer, answer)
    }

    var canStop: Bool {
        working && session?.starting != true && !opening && !navigating && !stopAfterSend && session?.stopping != true && !requests.values.contains(.interrupt)
    }

    func stop() {
        guard canStop, let target = session?.target else { return }
        // A rejected send must never interrupt a turn the desktop started in the meantime.
        if requests.values.contains(.say) {
            stopAfterSend = true
            return
        }
        halting = (transcript.exchanges.last?.steps ?? []).filter(\.status.isEmpty).map(\.id)
        request(.interrupt, Selection(target: target, thread: thread))
    }

    // Ask for something and wait. A lost link answers every caller, so none waits forever.
    func call(_ method: Method, _ params: some Encodable) async throws -> Outcome {
        guard hasHome, connected else { throw ConnectionError.closed }
        return try await withCheckedThrowingContinuation { caller in
            guard let id = request(method, params) else { return caller.resume(throwing: ConnectionError.closed) }
            if let new = params as? NewThread { beginnings[id] = new.text.trimmingCharacters(in: .whitespacesAndNewlines) }
            if let comment = params as? PlanComment { comments[id] = comment }
            waiting[id] = caller
        }
    }

    @discardableResult
    private func request(_ method: Method, _ params: some Encodable) -> Int? {
        guard let connection = link else { return nil }
        if ![.ping, .select, .watch, .read].contains(method) { notice = nil }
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

private extension Chat.InterruptedSend {
    // What the agent may have got. Unassigned words were never sent.
    var words: String? {
        switch self {
        case .accepted(let text), .started(let text): text
        case .unconfirmed, .unassigned: nil
        }
    }
}
