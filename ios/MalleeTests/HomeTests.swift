import Foundation
import Testing
import UIKit
@testable import Mallee

// A connected chat on a host with a thread list, and what it sent.
@MainActor final class Phone {
    let wire = MemoryTransport()
    let chat: Chat
    private let suite = UUID().uuidString

    init(greeting: String = #"{"connect":1,"koala":1,"sessions":true,"home":1,"host":"MacBook"}"#) throws {
        let defaults = try #require(UserDefaults(suiteName: suite))
        let wire = wire
        chat = Chat(defaults: defaults) { wire }
        chat.connect(to: Machine(host: "test.invalid", user: "tester"))
        try receive(greeting, #"{"event":"opened"}"#, #"{"event":"koalas","koalas":[]}"#)
    }

    func close() {
        chat.suspend()
        UserDefaults.standard.removePersistentDomain(forName: suite)
    }

    func receive(_ lines: String...) throws {
        for line in lines { try chat.receive(packet(line)) }
    }

    struct Call: Decodable {
        struct Parameters: Decodable {
            var thread: String?
            var text: String?
            var steer: Bool?
            var target: KoalaTarget?
            var n: [Int]?
            var question: Question?
            var key: String?
            var version: String?
            var changes: Bool?
        }
        let id: Int
        let method: String
        let params: Parameters
    }

    func next() async throws -> Call {
        for await data in wire.outgoing.stream { return try JSONDecoder().decode(Call.self, from: data) }
        throw ConnectionError.closed
    }

    // The next call that isn't the greeting's own ping and watch.
    func call() async throws -> Call {
        while true {
            let call = try await next()
            if call.method != "ping" && call.method != "watch" { return call }
        }
    }

    func state(_ thread: String, target: String? = "%4", busy: Bool = false, more: String = "") -> String {
        let place = target.map { #","target":{"pane":"\#($0)","pid":42,"agent":"claude","conv":"c","machine":"box"}"# } ?? ""
        return #"{"event":"state","agent":"claude","busy":\#(busy),"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"c","pane":"\#(target ?? "")","model":"","effort":"","thread":"\#(thread)"\#(place)\#(more)}"#
    }
}

private func threads(_ json: String) throws -> [AgentThread] {
    try JSONDecoder().decode([AgentThread].self, from: Data(json.utf8))
}

@Test func homeGroupsThreadsAndShowsHelpersOnlyWhenTheyAsk() throws {
    let all = try threads(#"""
    [{"thread":"old","machine":"box","agent":"pi","title":"Old one","state":"idle","active":10},
     {"thread":"new","machine":"MacBook","agent":"pi","title":"New one","state":"failed","active":20},
     {"thread":"run","machine":"MacBook","project":"mallee","agent":"claude","title":"Build","state":"working","helpers":2,"active":5},
     {"thread":"quiet","parent":"run","machine":"MacBook","agent":"codex","name":"types","state":"working"},
     {"thread":"ask","parent":"run","machine":"MacBook","worktree":"arusha","agent":"agy","name":"factory-review","state":"asks","asks":"Stop the run?"},
     {"thread":"later","machine":"box","agent":"claude","title":"Read me","state":"unread","doing":"all tests pass","project":"mallee"},
     {"thread":"future","machine":"box","agent":"claude","title":"From a newer host","state":"dreaming"}]
    """#)
    let home = HomeSection.all(all)
    #expect(home.map(\.section) == [.asks, .working, .unread, .earlier])
    #expect(home.map { $0.threads.map(\.thread) } == [["ask"], ["run"], ["later"], ["new", "old", "future"]])
    let ask = try #require(home[0].threads.first)
    #expect(ask.headline == "Stop the run?" && ask.detail == "factory-review · arusha on MacBook")
    #expect(home[1].threads[0].detail == "mallee · MacBook · 2 helpers")
    #expect(home[2].threads[0].detail == "mallee · box · all tests pass")
    #expect(HomeSection.all(all, machine: "box").flatMap(\.threads).map(\.thread) == ["later", "old", "future"])
    #expect(HomeSection.all(all, query: "BUILD").flatMap(\.threads).map(\.thread) == ["run"])
}

@Test func aMachineSaysWhyItIsMissing() throws {
    guard case .threads(let list) = try packet(#"{"event":"home","host":"MacBook","machines":[{"name":"MacBook","state":"ok","said":""},{"name":"box","state":"offline","said":"box: No answer."},{"name":"fedora","state":"old","said":"its mallee is older"},{"name":"new","state":"asleep"}],"threads":[]}"#)
    else { Issue.record("Expected the thread list"); return }
    #expect(list.machines.map(\.trouble) == [nil, "box is offline. No answer.", "fedora needs a newer mallee.",
                                               "This app can’t tell how new is doing."])
}

@Test func anEmptyListNamesWhatHidesTheRest() {
    #expect(HomeSection.empty(machine: nil, query: "", onlyAsks: false) == "No threads yet")
    #expect(HomeSection.empty(machine: "box", query: "", onlyAsks: false) == "No threads on box")
    #expect(HomeSection.empty(machine: "box", query: "", onlyAsks: true) == "Nothing needs you on box")
    #expect(HomeSection.empty(machine: nil, query: "", onlyAsks: true) == "Nothing needs you")
    #expect(HomeSection.empty(machine: "box", query: "x", onlyAsks: false) == "Nothing on box matches “x”")
}

@Test func agesAreShortOnScreenAndWholeWordsForVoiceOver() {
    #expect([30, 370, 3700, 180_000].map(Age.short) == ["now", "6m", "1h", "2d"])
    #expect(Age.spoken(370).contains("6") && !Age.spoken(370).contains("6m"))
}

@MainActor @Test(.timeLimit(.minutes(1))) func openingAndReadingAThreadFollowsTheHost() async throws {
    let phone = try Phone()
    defer { phone.close() }
    #expect(phone.chat.onHome)
    #expect(try await phone.next().method == "ping")
    #expect(try await phone.next().method == "watch")
    try phone.receive(#"{"event":"home","host":"MacBook","machines":[],"threads":[{"thread":"a","machine":"box","agent":"claude","title":"A","state":"unread"}]}"#)
    phone.chat.open("a")
    let open = try await phone.call()
    #expect(open.method == "open" && open.params.thread == "a")
    #expect(phone.chat.thread == nil)
    try phone.receive(#"{"id":\#(open.id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a"))
    #expect(phone.chat.thread == "a" && !phone.chat.opening && !phone.chat.onHome)
    let read = try await phone.call()
    #expect(read.method == "read" && read.params.thread == "a")
    phone.chat.back()
    let home = try await phone.call()
    #expect(home.method == "home")
    try phone.receive(#"{"id":\#(home.id),"result":true}"#)
    #expect(phone.chat.onHome && phone.chat.thread == nil)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aRefusedOpenKeepsTheEarlierThreadAndItsTurns() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a"))
    phone.chat.open("helper", from: "a")
    let refused = try await phone.call()
    try phone.receive(#"{"event":"turn","turn":{"n":1,"kind":"said","text":"Still here","status":"","at":"","note":""}}"#, phone.state("a"))
    #expect(phone.chat.opening)
    try phone.receive(#"{"id":\#(refused.id),"error":"box went offline.","code":"gone"}"#)
    #expect(phone.chat.thread == "a" && !phone.chat.opening && phone.chat.notice == "box went offline.")
    #expect(phone.chat.transcript.turns.map(\.text) == ["Still here"])
    // A helper that does open goes back to its parent.
    phone.chat.open("helper", from: "a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("helper"))
    phone.chat.back()
    let back = try await phone.call()
    #expect(back.method == "open" && back.params.thread == "a")
}

@MainActor @Test(.timeLimit(.minutes(1))) func aThreadAtRestResumesWithItsIdAndAWorkingOneIsSteered() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("rest")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("rest", target: nil))
    phone.chat.draft = "Go on"
    phone.chat.send()
    let resume = try await phone.call()
    #expect(resume.method == "say" && resume.params.thread == "rest" && resume.params.target == nil && resume.params.steer == nil)
    // It became live since. The words come back as a draft and nothing is sent again.
    try phone.receive(#"{"id":\#(resume.id),"error":"That thread is running now.","code":"gone"}"#, phone.state("rest", busy: true))
    #expect(phone.chat.draft == "Go on" && phone.chat.thread == "rest" && phone.chat.sending == nil)
    phone.chat.send()
    let steer = try await phone.call()
    #expect(steer.params.steer == true && steer.params.target?.machine == "box" && steer.params.thread == "rest")
}

@MainActor @Test func anOlderHostKeepsItsKoalaListAndIsNeverSteered() throws {
    let phone = try Phone(greeting: #"{"connect":1,"koala":1,"sessions":true}"#)
    defer { phone.close() }
    #expect(!phone.chat.hasHome && phone.chat.onHome)
    phone.chat.open("a")
    #expect(!phone.chat.opening && phone.chat.canNavigate)
    let target = KoalaTarget(pane: "%4", pid: 42, agent: "claude", conv: "c")
    try phone.receive(#"{"event":"koalas","koalas":[{"target":{"pane":"%4","pid":42,"agent":"claude","conv":"c"},"model":"","effort":"","title":"","doing":"","busy":true,"waiting":false,"current":false}]}"#)
    phone.chat.select(target)
    #expect(phone.chat.opening)
    try phone.receive(#"{"id":2,"result":true}"#, #"{"event":"state","agent":"claude","busy":true,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"c","pane":"%4","model":"","effort":"","target":{"pane":"%4","pid":42,"agent":"claude","conv":"c"}}"#)
    #expect(phone.chat.working && !phone.chat.canSend)
}

@Test func stepsFoldIntoOneLine() {
    func step(_ name: String?, _ text: String) -> Turn {
        var turn = Turn(n: 1, kind: "tool", text: text, status: "ok", at: "", note: "")
        turn.name = name
        return turn
    }
    func summary(_ steps: Turn...) -> String { Exchange(id: "1", steps: steps).summary() }
    #expect(summary(step("Read", "a"), step("read", "b"), step("Read", "a"), step("apply_patch", "c")) == "Read 2 files, wrote 1")
    #expect(summary(step("Edit", "a"), step("Bash", "b"), step("Grep", "c")) == "Wrote 1 file, ran 1 command, 1 other step")
    #expect(summary(step(nil, "a"), step(nil, "b")) == "2 steps")
}

@Test func onlyWhatRanIsSaidToHaveRun() {
    func step(_ n: UInt64, _ status: String, _ name: String = "Bash") -> Turn {
        var turn = Turn(n: n, kind: "tool", text: name == "Bash" ? "Ran rm -rf build" : "Edited a.rs", status: status, at: "", note: "c\(n)")
        turn.name = name
        return turn
    }
    func summary(_ steps: [Turn], _ now: Exchange.Moment, _ agent: String = "claude", ended: [String: Exchange.Phase] = [:]) -> String {
        Exchange(id: "1", steps: steps).summary(now: now, agent: agent, ended: ended)
    }
    let two = [step(1, "ok"), step(2, "")]
    #expect(summary(two, .asking) == "Ran 1 command, wants to run 1 command")
    #expect(summary([step(2, "")], .asking) == "Wants to run 1 command")
    #expect(summary(two, .working) == "Ran 1 command, running 1 command")
    #expect(summary(two, .past) == "Ran 2 commands")
    #expect(summary([step(1, "ok"), step(2, "rejected")], .past) == "Ran 1 command, did not run 1 command")
    #expect(summary([step(1, "rejected", "Edit")], .past) == "Did not write 1 file")
    // Refused here, or refused or stopped somewhere else: claude writes the same for both.
    #expect(summary([step(1, "interrupted")], .past, ended: ["1": .refused]) == "Did not run 1 command")
    #expect(summary([step(1, "interrupted")], .past, ended: ["1": .stopped]) == "Stopped 1 command")
    #expect(summary([step(1, "interrupted", "Edit")], .past, ended: ["1": .stopped]) == "Stopped writing 1 file")
    #expect(summary([step(1, "interrupted")], .past) == "1 command refused or stopped")
    // A command that failed did run. Agents that never tell how a step ended have only their last one open.
    #expect(summary([step(1, "error")], .past) == "Ran 1 command")
    #expect(summary([step(1, ""), step(2, "")], .asking, "agy") == "Ran 1 command, wants to run 1 command")
    #expect(summary([step(1, ""), step(2, "")], .asking) == "Wants to run 2 commands")
    #expect([.done, .running, .wanted, .refused, .stopped, .unsure].map { step(1, "").title($0) }
        == ["Ran rm -rf build", "Running rm -rf build", "Wants to run rm -rf build", "Did not run rm -rf build", "rm -rf build", "rm -rf build"])
}

@Test func theCommandIsNotSaidTwiceAndNothingElseIsLost() throws {
    func heading(_ text: String, _ command: String) throws -> [String] {
        let json = try #require(String(data: JSONEncoder().encode([text, command]), encoding: .utf8)).dropFirst().dropLast()
        let parts = try JSONDecoder().decode([String].self, from: Data("[\(json)]".utf8))
        var asks = try JSONSerialization.jsonObject(with: Data(#"{"options":[],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true}"#.utf8)) as? [String: Any] ?? [:]
        (asks["text"], asks["command"]) = (parts[0], parts[1])
        let found = try JSONDecoder().decode(Question.self, from: JSONSerialization.data(withJSONObject: asks)).heading
        return [found.title, found.rest]
    }
    let box = "Bash command\n Do it\n\n rm -rf build\n\n Do you want to proceed?"
    #expect(try heading(box, "rm -rf build") == ["Do you want to proceed?", "Bash command\nDo it"])
    #expect(try heading(" Bash command\n cd a\n   ls\n Go?", "cd a\n  ls") == ["Go?", "Bash command"])
    // Not there whole, or not as rows of its own: the text as it is.
    for command in ["rm -rf build && ls", "rm -rf", "rm -rf build\nls", "", "rm -rf build\u{A0}"] { #expect(try heading(box, command) == [box, ""]) }
    #expect(try heading("rm -rf build", "rm -rf build") == ["rm -rf build", ""])
    // Said twice, only one goes. Hidden characters stay to be spelled out.
    #expect(try heading("ls\nls\nGo?\u{200B}", "ls") == ["Go?\u{200B}", "ls"])
}

private func question(_ fields: String, options: String = #""Yes","Yes, always","No""#) throws -> Question {
    try JSONDecoder().decode(Question.self, from: Data(#"{"text":"Run it?","options":[\#(options)],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null\#(fields)}"#.utf8))
}

@Test func runOnceNeedsEverythingTheHostKnows() throws {
    let full = #","request":"r","kind":"permission","command":"ls","whole":true"#
    #expect(try question(full + #","once":1,"deny":3"#).buttons == .run(once: 1, deny: 3, others: [2]))
    // An option that allows more is never taken for "once".
    #expect(try question(full + #","deny":3"#).buttons == .options([1, 2, 3]))
    #expect(try question(full + #","once":1"#).buttons == .options([1, 2, 3]))
    #expect(try question(full + #","once":1,"deny":1"#).buttons == .options([1, 2, 3]))
    #expect(try question(full + #","once":9,"deny":3"#).buttons == .options([1, 2, 3]))
    // Cut, unknown or unverifiable: nothing here approves, and refusing needs the host to know how.
    #expect(try question(#","request":"r","kind":"permission","command":"ls…","whole":false,"once":1,"deny":3"#).buttons == .elsewhere(deny: 3))
    #expect(try question(#","request":"r","kind":"permission","command":"ls","once":1,"deny":3"#).buttons == .elsewhere(deny: 3))
    #expect(try question(#","kind":"permission","command":"ls","whole":true,"once":1,"deny":3"#).buttons == .elsewhere(deny: nil))
    #expect(try question(#","request":"r","kind":"permission","whole":false"#).buttons == .elsewhere(deny: nil))
    #expect(try question(#","request":"r","kind":"permission","whole":false,"deny":9"#).buttons == .elsewhere(deny: nil))
    // A plain question, and a permission with no command, keep the agent's own words.
    #expect(try question(#","request":"r","kind":"question""#).buttons == .options([1, 2, 3]))
    #expect(try question(#","request":"r","kind":"permission","whole":true,"once":1,"deny":3"#).buttons == .options([1, 2, 3]))
}

@Test func hiddenCharactersInACommandAreSpelledOut() {
    #expect(Plain.string("ls -la\necho hi") == "ls -la\necho hi")
    #expect(Plain.string("a\u{202E}b\u{200B}c\u{1B}[2K\td\r") == "a<U+202E>b<U+200B>c<U+001B>[2K<U+0009>d<U+000D>")
    #expect(Plain.string("rm\u{A0}-rf\u{2028}x\u{E0041}\u{FEFF}") == "rm<U+00A0>-rf<U+2028>x<U+E0041><U+FEFF>")
    #expect(Plain.string("héllo 🐨 日本") == "héllo 🐨 日本")
    #expect(Plain.parts("a\u{202E}b").map(\.hidden) == [false, true, false])
    // Right-to-left letters stay in the order the machine reads them.
    #expect(String(Plain.shown("echo שלום x").characters).hasPrefix("\u{202D}"))
}

@MainActor @Test(.timeLimit(.minutes(1))) func aStaleAnswerSendsNothingAndACurrentOneEchoesTheQuestion() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    let asks = #","asks":{"text":"Run it?","options":["Yes","No"],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null,"request":"r1","kind":"permission","command":"ls","whole":true,"once":1,"deny":2}"#
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a", more: asks))
    let shown = try #require(phone.chat.session?.asks)
    let target = try #require(phone.chat.session?.target)
    try phone.receive(phone.state("a", more: asks.replacing("r1", with: "r2")))
    phone.chat.answer(shown, target: target, choices: [1])
    phone.chat.draft = "Not that"
    phone.chat.write(shown)
    #expect(!phone.chat.answering)
    let now = try #require(phone.chat.session?.asks)
    phone.chat.answer(now, target: target, choices: [1])
    let call = try await phone.call()
    #expect(call.method == "answer" && call.params.n == [1] && call.params.thread == "a" && call.params.question?.request == "r2")
    #expect(call.params.question?.command == "ls")
    try phone.receive(#"{"id":\#(call.id),"error":"The question changed.","code":"changed"}"#)
    #expect(!phone.chat.answering && phone.chat.notice == "The question changed." && phone.chat.thread == "a")
}

@MainActor @Test(.timeLimit(.minutes(1))) func aRepeatedStartKeepsItsKeyAndSpellsOutWhatIsNotChosen() async throws {
    let phone = try Phone()
    defer { phone.close() }
    let koala = NewThread(machine: "box", text: " Where are we? ", key: "k1")
    let data = try JSONEncoder().encode(koala)
    let written: [String: String?] = ["machine": "box", "project": nil, "worktree": "", "agent": "", "model": "", "effort": "",
                                      "text": "Where are we?", "key": "k1"]
    #expect(try JSONDecoder().decode([String: String?].self, from: data) == written)
    let fresh = NewThread(machine: "box", project: "p", tree: .new, agent: "codex", text: "Go", key: "k2")
    let tree = try JSONDecoder().decode([String: String?].self, from: JSONEncoder().encode(fresh))["worktree"]
    #expect(tree == .some(nil))
    async let first = phone.chat.call(.start, fresh)
    let sent = try await phone.call()
    #expect(sent.method == "start" && sent.params.key == "k2")
    try phone.receive(#"{"id":\#(sent.id),"result":{"thread":"t9"}}"#)
    guard case .started("t9") = try await first else { Issue.record("Expected the new thread"); return }
    // An answer this app can't read is told to the caller. The link stays up.
    async let odd = phone.chat.call(.places, [String: String]())
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":{"machines":7}}"#)
    guard case .unreadable = try await odd else { Issue.record("Expected an unreadable answer"); return }
    #expect(phone.chat.connected)
    // A lost link answers everyone who waits.
    async let lost = phone.chat.call(.start, fresh)
    _ = try await phone.call()
    phone.chat.suspend()
    do {
        _ = try await lost
        Issue.record("A lost link must not look like an answer")
    } catch let error as ConnectionError { #expect(error == .closed) }
}

@Test func aPlanKeepsItsOrderAndLosesNothing() throws {
    let plan = try JSONDecoder().decode(ThreadPlan.self, from: Data(#"""
    {"version":"v","title":"Save","markdown":"# Save\n\nWhy.\n\n1. One\n   more on one\n2. Two\n\nLeft out.","steps":[{"n":1,"line":"1. One","text":"One"},{"n":2,"line":"2. Two","text":"Two"},{"n":3,"line":"3. Gone","text":"Gone"}]}
    """#.utf8))
    #expect(plan.parts == [.prose("Why."), .step(plan.steps[0]), .prose("more on one"), .step(plan.steps[1]), .prose("Left out."), .step(plan.steps[2])])
}

@Test func aPlanWithoutStepsTakesACommentOnAnyLine() throws {
    let plan = try JSONDecoder().decode(ThreadPlan.self, from: Data(#"""
    {"version":"v","title":"Save","markdown":"# Save\r\n\n  Use a **temp** file.\n```\n# `run`\n```\n","steps":[]}
    """#.utf8))
    let steps = plan.parts.compactMap { if case .step(let step) = $0 { step } else { nil } }
    #expect(steps.map(\.line) == ["# Save", "  Use a **temp** file.", "```", "# `run`", "```"])
    #expect(steps.map(\.text) == ["Save", "Use a temp file.", "```", "# `run`", "```"])
    #expect(steps.allSatisfy { $0.n == nil })
}

@Test func onlyAMarkedQuestionStandsForThePlan() throws {
    let plain = #"{"text":"Would you like to proceed?","options":["Yes, manually approve edits"],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null}"#
    func decode(_ json: String) throws -> Question { try JSONDecoder().decode(Question.self, from: Data(json.utf8)) }
    #expect(try decode(plain).plan == nil)
    #expect(try decode(plain.replacing(#""multi""#, with: #""plan":true,"multi""#)).plan == true)
}

@MainActor @Test(.timeLimit(.minutes(1))) func plansAndReviewsKeepTheirVersionAndReason() async throws {
    let phone = try Phone()
    defer { phone.close() }
    async let start = phone.chat.call(.planStart, PlanStart(thread: "a", version: "v1"))
    let sent = try await phone.call()
    #expect(sent.method == "plan-start" && sent.params.version == "v1")
    try phone.receive(#"{"id":\#(sent.id),"error":"The plan changed.","code":"changed"}"#)
    do {
        _ = try await start
        Issue.record("A changed plan must not start")
    } catch let refused as Refused { #expect(refused.code == .changed) }
    async let review = phone.chat.call(.review, ThreadID(thread: "a"))
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":{"added":1,"removed":1,"files":1,"cut":true,"stops":[{"title":"T","why":"W","file":"a.rs","added":1,"removed":1,"rows":[{"kind":"del","old":3,"text":"\tx"}],"findings":[{"id":"f","by":"r","agent":"claude","severity":"Major","text":"t","line":3,"state":"resolved"}]}]}}"#)
    guard case .review(let found) = try await review else { Issue.record("Expected a review"); return }
    #expect(found.cut == true && found.stops[0].open.isEmpty)
    #expect(found.stops[0].rows[0].words == "Removed line 3:     x")
}

@MainActor @Test(.timeLimit(.minutes(1))) func aThreadThatGetsItsLastingIdKeepsItsDraftAndTrail() async throws {
    let phone = try Phone()
    defer { phone.close() }
    for id in ["pane:4", "helper"] {
        phone.chat.open(id, from: id == "helper" ? "pane:4" : nil)
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state(id))
        if id == "pane:4" { phone.chat.draft = "Half a thought" }
    }
    phone.chat.back()
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("pane:4"))
    #expect(phone.chat.draft == "Half a thought")
    try phone.receive(phone.state("claude:c", more: #","was":"pane:4""#))
    #expect(phone.chat.thread == "claude:c" && phone.chat.draft == "Half a thought")
    // Without `was` it is another thread, and changes nothing here.
    try phone.receive(phone.state("claude:other", busy: true))
    #expect(phone.chat.thread == "claude:c" && !phone.chat.working)
    phone.chat.send()
    #expect(try await phone.call().params.thread == "claude:c")
}

@Test func awayMachinesAreLastSeenAndLeftOutThreadsAreCounted() throws {
    let list = try JSONDecoder().decode(ThreadList.self, from: Data(#"""
    {"host":"MacBook","machines":[{"name":"MacBook","state":"ok","more":1},{"name":"box","state":"offline","more":12},{"name":"fedora","state":"old"}],
     "threads":[{"thread":"a","machine":"box","project":"mallee","agent":"claude","title":"Ask","state":"asks","asks":"Run it?","doing":"x"},
      {"thread":"b","machine":"fedora","agent":"claude","title":"Work","state":"working","doing":"tests"},
      {"thread":"c","machine":"box","agent":"claude","title":"New","state":"unread"},
      {"thread":"h","parent":"a","machine":"box","agent":"claude","name":"h","state":"asks","asks":"Me?"},
      {"thread":"d","machine":"MacBook","agent":"claude","title":"Here","state":"asks","asks":"Go?"}]}
    """#.utf8))
    let home = HomeSection.all(list.rows)
    #expect(home.map(\.section) == [.asks, .unread, .earlier])
    #expect(home.map { $0.threads.map(\.thread) } == [["d"], ["c"], ["a", "b"]])
    #expect(home[2].threads.map(\.headline) == ["Ask", "Work"])
    #expect(home[2].threads.map(\.detail) == ["mallee · box is offline", "fedora needs a newer mallee"])
    #expect(list.machines.map(\.left) == ["1 older thread on MacBook is not listed.", "12 older threads on box are not listed.", nil])
}

@MainActor @Test(.timeLimit(.minutes(1))) func aListTakesChangesAndAWholeOneReplacesIt() async throws {
    func home(_ rows: [(String, String)], _ more: String = "") -> String {
        let threads = rows.map { #"{"thread":"\#($0.0)","machine":"MacBook","agent":"claude","title":"\#($0.1)","state":"working"}"# }
        return #"{"event":"home","host":"MacBook","machines":[{"name":"MacBook","state":"ok"}],"threads":[\#(threads.joined(separator: ","))]\#(more)}"#
    }
    let phone = try Phone()
    defer { phone.close() }
    var titles: [String: String] { Dictionary(uniqueKeysWithValues: (phone.chat.list?.threads ?? []).map { ($0.thread, $0.title ?? "") }) }
    while true {
        let call = try await phone.next()
        if call.method == "watch" { #expect(call.params.changes == true); break }
    }
    try phone.receive(home([("x", "Too early")], #","changes":true"#))
    #expect(phone.chat.list == nil)
    try phone.receive(home([("a", "One"), ("b", "Two"), ("pane:4", "Three")]))
    try phone.receive(home([("b", "Second"), ("c", "New")], #","changes":true,"gone":["a"]"#))
    #expect(titles == ["b": "Second", "c": "New", "pane:4": "Three"])

    // The open thread gets its lasting id: the list may say so before the thread does.
    phone.chat.open("pane:4")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("pane:4"))
    try phone.receive(home([("claude:c", "Three")], #","changes":true,"gone":["pane:4"]"#))
    #expect(phone.chat.thread == "pane:4")
    try phone.receive(phone.state("claude:c", more: #","was":"pane:4""#))
    #expect(phone.chat.row?.title == "Three" && titles.count == 3)

    phone.chat.connect()
    try phone.receive(#"{"connect":1,"koala":1,"sessions":true,"home":1,"host":"MacBook"}"#, #"{"event":"opened"}"#, home([("z", "Only one")]))
    #expect(titles == ["z": "Only one"])
}

@MainActor @Test(.timeLimit(.minutes(1))) func wordsThatWereNotSentGoBackToTheirOwnThread() async throws {
    let phone = try Phone()
    defer { phone.close() }
    func open(_ id: String, _ state: String) async throws {
        phone.chat.open(id)
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, state)
    }
    try await open("rest", phone.state("rest", target: nil))
    phone.chat.draft = "Go on"
    phone.chat.send()
    let say = try await phone.call()
    #expect(say.method == "say" && say.params.target == nil)
    let starting = phone.state("rest", target: nil).replacing(#""starting":false"#, with: #""starting":true,"pending":"Go on""#)
    try phone.receive(#"{"id":\#(say.id),"result":{"through":0}}"#, starting)
    // It waits for its agent. A second message can't go, but the person can.
    phone.chat.draft = "And more"
    #expect(phone.chat.working && phone.chat.pending == "Go on" && !phone.chat.canSend && !phone.chat.canStop && phone.chat.canNavigate)
    phone.chat.draft = ""
    try await open("b", phone.state("b"))
    phone.chat.draft = "Mine"
    try phone.receive(#"{"event":"send_failed","thread":"rest","error":"Answer the startup question first."}"#)
    #expect(phone.chat.draft == "Mine" && phone.chat.notice?.hasSuffix("Answer the startup question first.") == true)
    try await open("rest", phone.state("rest", target: nil))
    #expect(phone.chat.draft == "Go on")

    phone.chat.send()
    try phone.receive(#"{"id":\#(try await phone.call().id),"error":"The connection to box was lost. Check the thread before you send it again."}"#)
    #expect(phone.chat.draft == "Go on" && phone.chat.notice != nil)
}

@MainActor @Test(.timeLimit(.minutes(1))) func goingBackDoesNotWaitForAThreadThatIsSlowToOpen() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("slow")
    let slow = try await phone.call()
    #expect(phone.chat.opening && phone.chat.canLeaveOpening)
    phone.chat.back()
    let home = try await phone.call()
    #expect(home.method == "home")
    try phone.receive(phone.state("slow"), #"{"id":\#(slow.id),"error":"Another thread was opened."}"#, #"{"id":\#(home.id),"result":true}"#)
    #expect(phone.chat.notice == nil && phone.chat.onHome && phone.chat.canNavigate)

    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a"))
    phone.chat.open("slow", from: "a")
    _ = try await phone.call()
    phone.chat.back()
    let again = try await phone.call()
    #expect(again.method == "open" && again.params.thread == "a" && phone.chat.thread == "a")
}

@Test func aFileWithoutCountsStillDecodesAndLeavesNoHalfTotal() throws {
    let files = try JSONDecoder().decode([FileChange].self, from: Data(#"[{"path":"a.rs","added":2,"removed":1},{"path":"b.bin"}]"#.utf8))
    #expect(files.map(\.name) == ["a.rs", "b.bin"] && Changes(files) == nil)
    #expect(Changes([files[0]])?.added == 2)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aThreadKeptElsewhereStillTakesWordsAnswersAndStop() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#,
                      phone.state("a", busy: true, more: #","transcript":false"#))
    #expect(phone.chat.session?.transcript == false && phone.chat.canStop && phone.chat.canSend)
    phone.chat.draft = "Go on"
    phone.chat.send()
    // No turn will ever show these words, so the reply is all there is to wait for.
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":{"through":0}}"#)
    #expect(phone.chat.pending == nil && phone.chat.draft.isEmpty)
}

@Test func theMainCheckoutIsNoBlankWorktree() throws {
    let project = try JSONDecoder().decode(Places.Project.self, from: Data(#"{"id":"p","name":"mallee","worktrees":[{"name":"","branch":"main"},{"name":"arusha"}]}"#.utf8))
    #expect(project.named.map(\.name) == ["arusha"])
}

@Test func anUnansweredStartStaysTheVerySameRequest() throws {
    func places(_ box: String) throws -> Places {
        try JSONDecoder().decode(Places.self, from: Data(#"""
        {"machines":[{"name":"MacBook","state":"ok","projects":[{"id":"m","name":"m"}],"agents":[{"name":"claude","installed":true,"models":[],"efforts":[]}]},
         {"name":"box","state":"\#(box)"\#(box == "ok" ? #","projects":[{"id":"b","name":"b"}],"agents":[{"name":"codex","installed":true,"models":[],"efforts":[]}]"# : "")}]}
        """#.utf8))
    }
    var draft = NewThread(machine: "box", project: "b", agent: "codex", text: "Go", key: "k")
    func change(_ edit: (inout NewThread) throws -> Void) rethrows {
        let old = draft
        try edit(&draft)
        draft.rekey(from: old)
    }
    change { $0.unanswered = true }
    try change { $0.settle(in: try places("connecting")) }
    #expect(draft.key == "k" && draft.machine == "box" && draft.agent == "codex" && draft.project == "b" && draft.unanswered)
    try change { $0.settle(in: try places("ok")) }
    #expect(draft.key == "k" && draft.unanswered)
    // Other words are other work.
    change { $0.text = "Go on" }
    #expect(draft.key != "k" && !draft.unanswered)
    // Nothing is on its way, so a machine that is away gives its place to one that is ready.
    let key = draft.key
    try change { $0.settle(in: try places("offline")) }
    #expect(draft.machine == "MacBook" && draft.agent.isEmpty && draft.project == nil && draft.key != key)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aNewThreadsWordsComeBackWhenItsAgentNeverGotThem() async throws {
    let phone = try Phone()
    defer { phone.close() }
    func start(_ id: String) async throws {
        async let started = phone.chat.call(.start, NewThread(machine: "box", text: " Paint it "))
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":{"thread":"\#(id)"}}"#)
        guard case .started(id) = try await started else { Issue.record("Expected the new thread"); return }
    }
    func open(_ id: String, _ turns: String..., more: String = "") async throws {
        phone.chat.open(id)
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":\#(turns.count)}"#)
        for turn in turns { try phone.receive(turn) }
        try phone.receive(phone.state(id, more: more))
    }
    let asked = #"{"event":"turn","turn":{"n":1,"kind":"asked","text":"Paint it","status":"","at":"","note":""}}"#
    let failed = #"{"event":"send_failed","thread":"ID","error":"Answer the startup question first."}"#
    // Before it is opened. The agent has named the conversation meanwhile.
    try await start("pane:7")
    try phone.receive(failed.replacing("ID", with: "pane:7"),
                      #"{"event":"home","host":"MacBook","machines":[],"threads":[{"thread":"claude:x","was":"pane:7","machine":"box","agent":"claude","state":"idle"}]}"#)
    try await open("claude:x")
    #expect(phone.chat.draft == "Paint it" && phone.chat.notice == "Answer the startup question first.")
    phone.chat.draft = ""
    // While it is open.
    try await start("b")
    try await open("b")
    #expect(phone.chat.draft.isEmpty && phone.chat.restorableDraft == nil && phone.chat.interruptedSend != nil)
    try phone.receive(failed.replacing("ID", with: "b"))
    #expect(phone.chat.draft == "Paint it" && phone.chat.interruptedSend == nil)
    phone.chat.draft = ""
    // Its turn is there: nothing is left to give back.
    try await start("c")
    try await open("c", asked)
    #expect(phone.chat.interruptedSend == nil && phone.chat.draft.isEmpty)
    // The link went before anyone knew.
    try await start("d")
    try await open("d")
    phone.chat.suspend()
    #expect(phone.chat.restorableDraft == "Paint it")
}

@MainActor @Test(.timeLimit(.minutes(1))) func wordsAnsweredWhileAwayAreNotUnconfirmed() async throws {
    let phone = try Phone()
    defer { phone.close() }
    func open(_ id: String, _ turns: String...) async throws {
        phone.chat.open(id)
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":\#(turns.count)}"#)
        for turn in turns { try phone.receive(turn) }
        try phone.receive(phone.state(id))
    }
    func turn(_ n: Int, _ kind: String, _ text: String) -> String {
        #"{"event":"turn","turn":{"n":\#(n),"kind":"\#(kind)","text":"\#(text)","status":"","at":"","note":""}}"#
    }
    try await open("a", turn(1, "asked", "Go on"), turn(2, "said", "Done"))
    phone.chat.draft = "Go on"
    phone.chat.send()
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":{"through":2}}"#)
    try await open("b")
    // The same words from before it was sent prove nothing.
    try await open("a", turn(1, "asked", "Go on"), turn(2, "said", "Done"))
    #expect(phone.chat.restorableDraft == "Go on")
    try await open("b")
    try await open("a", turn(1, "asked", "Go on"), turn(2, "said", "Done"), turn(3, "asked", "Go on"), turn(4, "said", "Done again"))
    #expect(phone.chat.interruptedSend == nil && phone.chat.draft.isEmpty)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aCommentTheAgentNeverGotGoesBackToThePlan() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a", target: nil))
    let comment = PlanComment(thread: "a", version: "v", line: "2. Two", text: "Which?")
    func send() async throws {
        async let sent = phone.chat.call(.planComment, comment)
        try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#)
        _ = try await sent
    }
    let failed = #"{"event":"send_failed","thread":"a","error":"No pane."}"#
    try await send()
    try phone.receive(failed)
    #expect(phone.chat.returned == .init(comment: comment, reason: "No pane.") && phone.chat.draft.isEmpty)
    phone.chat.returned = nil
    // Its turn came, so a later failure is not about it.
    try await send()
    try phone.receive(#"{"event":"turn","turn":{"n":1,"kind":"asked","text":"On the plan: Which?","status":"","at":"","note":""}}"#, failed)
    #expect(phone.chat.returned == nil)
    // Told after the person went home.
    try await send()
    phone.chat.back()
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, failed)
    #expect(phone.chat.returned?.comment == comment && phone.chat.notice?.contains("No pane.") == true)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aDraftFollowsAThreadNamedWhileOnHome() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("pane:4")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("pane:4"))
    phone.chat.draft = "Half a thought"
    phone.chat.back()
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#,
                      #"{"event":"home","host":"MacBook","machines":[],"threads":[{"thread":"claude:c","was":"pane:4","machine":"box","agent":"claude","state":"idle"}]}"#)
    phone.chat.open("claude:c")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("claude:c"))
    #expect(phone.chat.draft == "Half a thought")
}

@MainActor @Test(.timeLimit(.minutes(1))) func anOlderHostOnTheSameMachineShowsItsKoalas() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a"))
    phone.chat.connect()
    try phone.receive(#"{"connect":1,"koala":1,"sessions":true}"#, #"{"event":"opened"}"#, #"{"event":"koalas","koalas":[]}"#)
    #expect(phone.chat.thread == nil && !phone.chat.hasHome && phone.chat.onHome)
}

@MainActor @Test(.timeLimit(.minutes(1))) func aStepRefusedHereIsKnownNotToHaveRun() async throws {
    let phone = try Phone()
    defer { phone.close() }
    let asks = #","asks":{"text":"Run it?","options":["Yes","No"],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null,"request":"r1","kind":"permission","command":"ls","whole":true,"once":1,"deny":2}"#
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":1}"#,
                      #"{"event":"turn","turn":{"n":3,"kind":"tool","name":"Bash","text":"Ran ls","status":"","at":"","note":"ls"}}"#, phone.state("a", more: asks))
    #expect(phone.chat.moment == .asking)
    phone.chat.answer(try #require(phone.chat.session?.asks), target: try #require(phone.chat.session?.target), choices: [2])
    let call = try await phone.call()
    #expect(phone.chat.ended.isEmpty)
    try phone.receive(#"{"id":\#(call.id),"result":true}"#)
    #expect(phone.chat.ended == ["3": .refused])
}

@MainActor @Test(.timeLimit(.minutes(1))) func stopIsSaidOfTheStepItReachedAndARefusedStopSaysWhy() async throws {
    let phone = try Phone()
    defer { phone.close() }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":1}"#,
                      #"{"event":"turn","turn":{"n":3,"kind":"tool","name":"Bash","text":"Ran ls","status":"","at":"","note":"ls"}}"#,
                      phone.state("a", busy: true))
    phone.chat.stop()
    try phone.receive(#"{"id":\#(try await phone.call().id),"error":"It has stopped already."}"#)
    #expect(phone.chat.ended.isEmpty && phone.chat.notice == "It has stopped already.")
    phone.chat.stop()
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#)
    #expect(phone.chat.ended == ["3": .stopped])
}

private let homeFixture = URL(filePath: #filePath).deletingLastPathComponent().appending(path: "home.jsonl")

// The host's own test writes this file. Each of its lines must mean something to this app.
@Test(.enabled(if: FileManager.default.fileExists(atPath: homeFixture.path()))) func decodesTheRustThreadStream() throws {
    let packets = try String(contentsOf: homeFixture, encoding: .utf8).split(separator: "\n").map { try packet(String($0)) }
    #expect(packets.allSatisfy { if case .other = $0 { false } else { true } })
    let lists = packets.compactMap { if case .threads(let list) = $0 { list } else { nil } }
    #expect(lists.contains { !$0.threads.isEmpty && !HomeSection.all($0.rows).isEmpty })
}

@MainActor @Test func onlyAHostThatSaysSoMakesTheKeyOpen() throws {
    for (said, open) in [(#","only_mallee":false"#, true), (#","only_mallee":true"#, false), ("", false)] {
        let phone = try Phone(greeting: #"{"connect":1,"koala":1,"sessions":true"# + said + #","home":1,"host":"MacBook"}"#)
        #expect(phone.chat.showsOpenKey == open)
        // Put away for this machine, and only until the app starts again.
        phone.chat.openKeyLater = "other.invalid"
        #expect(phone.chat.showsOpenKey == open)
        phone.chat.openKeyLater = "test.invalid"
        #expect(!phone.chat.showsOpenKey)
        phone.chat.openKeyLater = nil
        phone.close()
        #expect(!phone.chat.showsOpenKey)
    }
}

@MainActor @Test(.timeLimit(.minutes(1))) func workingLineShowsAgentLogoOrKoala() async throws {
    #expect(WorkingLine.Mark.of(agent: "claude", koala: false) == .agent("claude"))
    #expect(WorkingLine.Mark.of(agent: "codex", koala: false) == .agent("codex"))
    #expect(WorkingLine.Mark.of(agent: "claude", koala: true) == .koala)
    #expect(WorkingLine.Mark.of(agent: "", koala: false) == .koala)
    #expect(WorkingLine.Mark.of(agent: "unknown", koala: false) == .koala)

    // Neither a new koala nor a new claude thread is in the host's list yet.
    let phone = try Phone()
    defer { phone.close() }
    func mark() -> WorkingLine.Mark { .of(agent: phone.chat.session?.agent, koala: phone.chat.isKoala) }
    try phone.receive(#"{"event":"agents","agents":[{"name":"claude","installed":true,"models":[],"efforts":[]}]}"#)
    #expect(phone.chat.start(NewKoala(agent: "claude", model: "", effort: "")))
    let new = try await phone.call()
    #expect(new.method == "new")
    try phone.receive(#"{"id":\#(new.id),"result":true}"#, #"{"event":"reset","count":0}"#,
                      #"{"event":"state","agent":"claude","busy":true,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"k","pane":"%9","model":"","effort":"","target":{"pane":"%9","pid":43,"agent":"claude","conv":"k"}}"#)
    #expect(phone.chat.working && phone.chat.row == nil && mark() == .koala)
    phone.chat.open("fresh")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("fresh", busy: true))
    #expect(phone.chat.working && phone.chat.row == nil && mark() == .agent("claude"))
}

@MainActor @Test func koalaStripsAreWholeFramesAndMatchSizeAndMotion() throws {
    #expect(KoalaMark.Strip.pick(size: 18, motion: .still) == .smallIdle)
    #expect(KoalaMark.Strip.pick(size: 34, motion: .still) == .smallIdle)
    #expect(KoalaMark.Strip.pick(size: 47, motion: .think) == .smallThink)
    #expect(KoalaMark.Strip.pick(size: 48, motion: .idle) == .smallIdle)
    #expect(KoalaMark.Strip.pick(size: 54, motion: .think) == .think)
    #expect(KoalaMark.Strip.pick(size: 64, motion: .still) == .idle)
    #expect(KoalaMark.Strip.pick(size: 80, motion: .idle) == .idle)

    for strip in KoalaMark.Strip.allCases {
        let image = try #require(UIImage(named: strip.rawValue)?.cgImage, "Missing strip \(strip.rawValue)")
        #expect(image.height == KoalaMark.frameSide * 2)
        #expect(image.width >= KoalaMark.frameSide && image.width % KoalaMark.frameSide == 0)
        let expected = image.width / KoalaMark.frameSide
        #expect(KoalaMark.frames(of: strip, dark: true).count == expected)
        #expect(KoalaMark.frames(of: strip, dark: false).count == expected)
    }
}
