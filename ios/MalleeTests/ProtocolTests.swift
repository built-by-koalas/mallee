import Foundation
import Testing
@testable import Mallee

@Test func trustsOnlyTheConfirmedHost() throws {
    let publicKey = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIGh2AGoc/0lgho6NeV2TRpxluNcW1zxAsUFXzF5zo2lV"
    let fingerprint = "SHA256:z53rvefBJA/Li0ZG9wFS4bmz3usohJpguqln0KQTGkM"
    var machine = Machine(host: "box", user: "test")
    #expect(throws: ConnectionError.verify(fingerprint)) { try machine.verify(.init(openSSHPublicKey: publicKey)) }
    machine.fingerprint = fingerprint
    try machine.verify(.init(openSSHPublicKey: publicKey))
    machine.fingerprint = "another host"
    #expect(throws: ConnectionError.hostChanged) { try machine.verify(.init(openSSHPublicKey: publicKey)) }
}

@Test func loginShellOnlyReceivesBase64ForHostileProjectPaths() throws {
    for path in [#"~/a\'; echo bad # !:1"#, "team's !* ($HOME) \"🐨\" \\ end", "/tmp/!foo;&", "-", "~", ""] {
        let machine = Machine(host: "100.64.0.1", user: "kim", project: path)
        #expect(machine.valid)
        let command = machine.command(new: true, effort: .medium)
        let pieces = command.components(separatedBy: "' mallee ")
        #expect(pieces.count == 2)
        let encoded = try #require(pieces.last)
        #expect(encoded.wholeMatch(of: #/[a-zA-Z0-9+/]+=*/#) != nil)
        let data = try #require(Data(base64Encoded: encoded))
        let home = path.hasPrefix("~/") || path == "~"
        let directory = home ? String(path.dropFirst()) : path
        let expected = directory.hasPrefix("/") ? directory : home ? "/" : "./" + directory
        #expect(String(decoding: data, as: UTF8.self) == expected)
        let cd = home ? #""$HOME$dir""# : #""$dir""#
        #expect(pieces.first == #"exec sh -c 'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; dir=$(printf %s "$1" | base64 -d) || exit 1; cd -- \#(cd) || exit 1; exec mallee connect --koala --agent claude --model opus --effort medium --new"#)
    }
    #expect(!Machine(host: "box", user: "kim", port: 0).valid)
    #expect(!Machine(host: "box", user: "kim ").valid)
    #expect(!Machine(host: "box", user: "kim", project: "a\nb").valid)
    let message = "What's new?\n$HOME; 🐨"
    let bytes = try JSONEncoder().encode(Request(id: 1, method: .say, params: Say(text: message)))
    #expect(!bytes.contains(10))
    struct Read: Decodable { struct Body: Decodable { let text: String; let prompt: Bool }; let params: Body }
    let sent = try JSONDecoder().decode(Read.self, from: bytes)
    #expect(sent.params.text == message && sent.params.prompt)
}

@Test func splitUTF8AndPartialLastRecord() throws {
    var lines = Lines()
    var result: [String] = []
    let bytes = Array("a🐨\nsecond\npartial".utf8)
    for fragment in [bytes[..<2], bytes[2...]] {
        try lines.read(.init(bytes: fragment)) { result.append(String(decoding: $0, as: UTF8.self)) }
    }
    #expect(result == ["a🐨", "second"])
}

func packet(_ string: String) throws -> Packet {
    try JSONDecoder().decode(Packet.self, from: Data(string.utf8))
}

private final class TestResources {}

@Test func decodesTheRustConnectStream() throws {
    let url = try #require(Bundle(for: TestResources.self).url(forResource: "koala", withExtension: "jsonl"))
    let rows = try String(contentsOf: url, encoding: .utf8).split(separator: "\n").map { try packet(String($0)) }
    guard rows.count == 9, case .greeting(let hello) = rows[0], case .opened = rows[1],
          case .reset(2) = rows[2], case .turn(let earlier) = rows[3], case .turn(let live) = rows[4],
          case .state(let session) = rows[5], case .inbox(let trees) = rows[6],
          case .reply(3, .some, false, .occupied) = rows[7], case .reply(4, .some, false, .gone) = rows[8] else {
        Issue.record("Unexpected connect --koala stream")
        return
    }
    #expect(hello.machines == ["lab"] && hello.projects == ["/shop"])
    #expect(earlier.before && !live.before && live.text == "Ready 🐨")
    #expect(session.pane == "%2" && session.conv == "chat" && session.writing == "Checking")
    #expect(session.unconfirmed == false)
    #expect(session.asks?.ticked == [true, false] && session.asks?.tabs.first?.name == "Build")
    let window = try #require(trees.first?.windows.first)
    #expect(window.pane == "%7" && window.since == 120 && window.working)
    #expect(window.inbox?.prompt == "nonce" && window.inbox?.options == ["Yes", "No"])
}

@Test func rejectsReadOnlyAndUnsupportedStreams() throws {
    for line in [#"{"connect":1}"#, #"{"connect":2,"koala":1}"#, #"{"connect":1,"koala":2}"#] {
        #expect(throws: ConnectionError.incompatible) { try packet(line) }
    }
    guard case .greeting(let hello) = try packet(#"{"connect":1,"koala":1,"machines":["box"]}"#) else {
        Issue.record("Missing greeting")
        return
    }
    #expect(hello.machines == ["box"])
}

@Test func updatesReplaceByNumberAndResetIsAtomic() throws {
    var transcript = Transcript()
    func turn(_ text: String, before: Bool = false) -> Turn {
        Turn(n: 1, kind: "tool", text: text, status: "", at: "", note: "", before: before)
    }
    transcript.update(turn("running"))
    transcript.update(turn("finished"))
    #expect(transcript.turns == [turn("finished")])
    transcript.reset(2)
    transcript.update(turn("previous", before: true))
    #expect(transcript.turns == [turn("finished")])
    transcript.update(turn("next"))
    transcript.update(turn("changed"))
    #expect(transcript.turns == [turn("previous", before: true), turn("changed")])
    transcript.reset(0)
    #expect(transcript.turns.isEmpty)
}

@Test func handoffsCanReuseTurnNumbersAndSwitchBands() {
    var transcript = Transcript()
    transcript.reset(5)
    for name in ["First", "Second"] {
        transcript.update(Turn(n: 0, kind: "switch", text: "", status: "", at: "", note: "", before: true))
        transcript.update(Turn(n: 1, kind: "asked", text: name, status: "", at: "", note: "", before: true))
    }
    transcript.update(Turn(n: 1, kind: "asked", text: "Live", status: "", at: "", note: ""))
    transcript.update(Turn(n: 1, kind: "asked", text: "Changed", status: "", at: "", note: ""))
    #expect(Set(transcript.turns.map(\.id)).count == 5)
    #expect(Set(transcript.exchanges.map(\.id)).count == 3)
    #expect(transcript.exchanges.compactMap(\.prompt) == ["First", "Second", "Changed"])
}

@Test func sendsTheQuestionThatWasShown() throws {
    let question = try JSONDecoder().decode(Question.self, from: Data(#"{"text":"Which one?","options":["iOS","Both"],"notes":["",""],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":false,"write_in":null}"#.utf8))
    let request = Request(id: 4, method: .answer, params: Answer(question: question, n: [2]))
    struct Reply: Decodable { struct Body: Decodable { let question: Question; let n: [Int] }; let params: Body }
    let reply = try JSONDecoder().decode(Reply.self, from: JSONEncoder().encode(request))
    #expect(reply.params.question == question)
    #expect(reply.params.n == [2])
    #expect(question.written("Other", selected: []).ticked == nil)
}

@MainActor @Test func aWriteInKeepsTheFinalChoicesAndEchoesTheOriginalQuestion() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    let state = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium","asks":{"text":"Tests?","options":["Core","Bench","Other"],"notes":[],"multi":true,"ticked":[true,false,false],"tabs":[],"tab":0,"custom":true,"write_in":3}}"#)
    try chat.receive(state)
    #expect(chat.selected == [1])
    chat.selected = [2]
    try chat.receive(state)
    let question = try #require(chat.session?.asks)
    let reply = question.written("Also test SSH", selected: chat.selected)
    #expect(reply.ticked == [false, true, false])
    #expect(reply.question.ticked == [true, false, false])
    #expect(reply.text == "Also test SSH" && reply.n == nil)
}

@MainActor @Test func aDisconnectedChatNeverSendsAndRestoresAnUnconfirmedDraft() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.draft = "Work 🐨"
    chat.send()
    #expect(chat.draft == "Work 🐨" && chat.sending == nil)
    #expect(throws: ConnectionError.incompatible) { try chat.receive(.opened) }
    try chat.receive(packet(#"{"connect":1,"koala":1,"machines":["box","fedora"],"projects":["/home/demo"]}"#))
    try chat.receive(.opened)
    try chat.receive(packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#))
    try chat.receive(packet(#"[{"name":"client","windows":[{"agent":"claude","pane":"%42","working":false,"inbox":{"question":"Ready?","prompt":"abc","options":["Yes","No"],"notes":[],"doing":"","sign_in":false}}]}]"#))
    #expect(chat.mentions == ["box", "client", "demo", "fedora", "s42"])
    #expect(chat.windows.first?.inbox?.prompt == "abc")
    chat.send()
    #expect(chat.working && chat.draft.isEmpty)
    chat.draft = "Next"
    chat.suspend()
    #expect(!chat.connected && chat.sending == nil)
    #expect(chat.draft == "Work 🐨\nNext")
    chat.send()
    #expect(chat.sending == nil)
}

@Test func aLongHistoryIsLimitedPerLineNotByTurnCount() throws {
    var lines = Lines()
    var count = 0
    let history = String(repeating: "{\"event\":\"turn\"}\n", count: 7_120)
    try lines.read(.init(string: history)) { _ in count += 1 }
    #expect(count == 7_120)
    try lines.read(.init(string: String(repeating: "x", count: 8 * 1024 * 1024))) { _ in
        Issue.record("Split a line without a terminator")
    }
    #expect(throws: ConnectionError.tooLong) {
        try lines.read(.init(string: "x\n")) { _ in }
    }
}

@Test func recordedReplyReplacesItsPlainTerminalPreview() {
    let reply = Turn(n: 2, kind: "said", text: "I start agents with `mallee sub`.", status: "", at: "", note: "")
    let exchange = Exchange(id: "1", replies: [reply])
    #expect(exchange.showsPreview("I start agents with mallee sub."))
    #expect(exchange.showsPreview(reply.text))
    #expect(!exchange.showsPreview("I start agents with more context."))
}

@Test func transcriptFoldsToolsAndKeepsTheQuestionWithItsAnswer() throws {
    var transcript = Transcript()
    func append(_ n: UInt64, _ kind: String, _ text: String, _ note: String = "", answer: String? = nil) {
        transcript.update(Turn(n: n, kind: kind, text: text, status: "ok", at: "", note: note, answer: answer))
    }
    append(1, "asked", "Where are we?")
    append(2, "tool", "Checked", "mallee machine list")
    append(3, "tool", "Started", "mallee sub start claude --worktree review --on box task")
    append(4, "thought", "Private reasoning")
    append(5, "said", "One question")
    append(6, "question", "Which platform?")
    #expect(transcript.exchanges.first?.replies.map(\.text) == ["One question"])
    append(6, "question", "Which platform?", answer: "iOS")
    append(7, "answer", "iOS")
    append(8, "asked", "What’s next?")
    let exchanges = transcript.exchanges
    #expect(exchanges.map(\.prompt) == ["Where are we?", "What’s next?"])
    #expect(exchanges[0].checkedMachines(3) == "Checked 3 machines")
    #expect(exchanges[0].steps.map(\.text) == ["Checked", "Started"])
    #expect(exchanges[0].steps.last?.machine(in: []) == "box")
    #expect(exchanges[0].replies.map(\.text) == ["One question", "Which platform?", "iOS"])
    #expect(exchanges[1].steps.isEmpty)
}

@Test func githubPullCardsRetainTheSurroundingText() throws {
    let url = "https://github.com/built-by-koalas/mallee/pull/50"
    let pull = try #require(PullRequest("[Plans](\(url)) · CI passed"))
    #expect(pull.title == "Plans" && pull.detail == "CI passed" && pull.number == "#50")
    #expect(pull.url.absoluteString == url && pull.sentence == nil)
    #expect(PullRequest("Review \(url) today.")?.sentence == "Review #50 today.")
    #expect(PullRequest("See [the fix](\(url)).")?.sentence == "See the fix.")
    #expect(PullRequest("https://github.com.invalid/a/b/pull/50") == nil)
    #expect(PullRequest(url + "foo") == nil)
    #expect(PullRequest("file:///tmp/review") == nil)
    #expect(PullRequest(String(repeating: "[", count: 2048) + url) == nil)
    #expect(PullRequest(String(repeating: "🐨", count: 512) + url) == nil)
    #expect(PullRequest("[noise [Plans](\(url))")?.title == "Plans")
}

@Test func simultaneousQuestionsPairByNumberAndCommandsKeepTheirOutput() throws {
    var transcript = Transcript()
    for (n, kind, text, question) in [(1, "question", "Platform?", 0), (2, "question", "Style?", 0),
                                      (3, "answer", "iOS", 1), (4, "answer", "Plain", 2)] {
        let line = #"{"event":"turn","turn":{"n":\#(n),"kind":"\#(kind)","text":"\#(text)","at":"","note":"","status":"","question":\#(question),"answer":"chosen"}}"#
        if case .turn(let turn) = try packet(line) { transcript.update(turn) }
    }
    transcript.update(Turn(n: 5, kind: "command", text: "/model", status: "", at: "", note: "Using Opus"))
    #expect(transcript.exchanges.first?.replies.map(\.text) == ["Platform?", "iOS", "Style?", "Plain"])
    #expect(transcript.exchanges.last?.output == "Using Opus")
}

@MainActor @Test func staleInboxChoicesAndWriteInsNeverGoToTheTerminal() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    defer { chat.suspend() }
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    try chat.receive(.reply(1, nil)) // ping
    try chat.receive(packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#))
    try chat.receive(packet(#"[{"name":"shop","windows":[{"agent":"claude","pane":"%2","machine":"lab","since":123,"working":false,"inbox":{"question":"Which?","prompt":"new","options":["iOS","Other"],"write_in":2,"notes":[],"doing":"","sign_in":false}}]}]"#))
    func choice(_ n: Int, _ prompt: String = "new") -> InboxAnswer {
        InboxAnswer(worktree: "shop", pane: "%2", prompt: prompt, n: n)
    }
    chat.answer(choice(1, "stale"))
    chat.answer(choice(2))
    chat.answer(choice(3))
    #expect(!chat.answered(pane: "%2"))
    chat.answer(choice(1))
    #expect(chat.answered(pane: "%2"))
    try chat.receive(.reply(2, nil))
    #expect(chat.windows.first?.machine == "lab" && chat.windows.first?.since == 123)
    let second = InboxAnswer(worktree: "shop", pane: "%3", prompt: "q", n: 1)
    let window = Worktree.Window(pane: "%3", machine: nil, since: nil, agent: "claude", working: false,
        inbox: .init(question: "OK?", prompt: "q", write_in: nil, options: ["Yes"], notes: [], doing: "", sign_in: false))
    try chat.receive(.inbox([Worktree(name: "shop", windows: chat.windows + [window])]))
    chat.answer(second)
    #expect(chat.answered(pane: "%2") && chat.answered(pane: "%3"))
    try chat.receive(.inbox([Worktree(name: "shop", windows: [window])]))
    #expect(!chat.answered(pane: "%2") && chat.answered(pane: "%3"))
    try chat.receive(.reply(3, "Question changed"))
    #expect(!chat.answered(pane: "%3") && chat.notice == "Question changed")
}

@MainActor @Test func cancelledPairingKeepsThePreviousHostAndConversation() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let saved = Machine(host: "test.invalid", user: "tester", fingerprint: "trusted")
    let address = ["id": "session", "pane": "%3"]
    // The host starts unpaired. Override the test launch argument in this suite only.
    defaults.setVolatileDomain(["machine": try JSONEncoder().encode(saved)], forName: UserDefaults.argumentDomain)
    defaults.set(address, forKey: "conversation")
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester", port: 42424))
    chat.suspend()
    #expect(chat.machine == saved)
    #expect(defaults.dictionary(forKey: "conversation") as? [String: String] == address)
    chat.connect(new: true)
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    #expect(defaults.object(forKey: "conversation") == nil)
    chat.suspend()
}

@MainActor @Test func withdrawalRestoresOnlyThePromptThatNeverReachedKoala() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    defer { chat.suspend() }
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    try chat.receive(.reply(1, nil)) // ping
    let idle = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#)
    try chat.receive(idle)
    chat.draft = "Original"
    chat.send()
    chat.stop()
    try chat.receive(packet(#"{"id":2,"result":true}"#))
    chat.draft = "Next"
    try chat.receive(packet(#"{"id":3,"result":{"withdrawn":true}}"#))
    try chat.receive(idle)
    #expect(chat.draft == "Original\nNext" && !chat.working)
    chat.send()
    try chat.receive(.reply(4, nil))
    try chat.receive(.failed("Write refused"))
    #expect(chat.draft == "Original\nNext" && chat.notice == "Write refused")
    chat.send()
    try chat.receive(.reply(5, nil))
    try chat.receive(.turn(Turn(n: 1, kind: "asked", text: "Original Next", status: "", at: "", note: "")))
    #expect(chat.sending == nil)
    try chat.receive(packet(#"{"event":"state","busy":true,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#))
    chat.stop()
    try chat.receive(.reply(6, nil))
    try chat.receive(idle)
    #expect(chat.draft.isEmpty && !chat.working)
    chat.draft = "Queued"
    chat.send()
    try chat.receive(.reply(7, nil))
    chat.suspend()
    #expect(chat.draft.isEmpty)
    chat.restoreAccepted()
    #expect(chat.draft == "Queued")
}

@MainActor @Test func stoppingBeforeTheTranscriptEchoOffersRestoreWithoutResending() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    defer { chat.suspend() }
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    try chat.receive(.reply(1, nil))
    func state(_ stopped: Bool) throws -> Packet {
        try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":\#(stopped),"sign_in":false,"writing":"","doing":"","conv":"live","pane":"%4","model":"opus","effort":"medium"}"#)
    }
    try chat.receive(state(false))
    chat.draft = "Keep me"
    chat.send()
    try chat.receive(.reply(2, nil))
    chat.stop()
    try chat.receive(.reply(3, nil))
    try chat.receive(state(true))
    try chat.receive(.note("Interrupted"))
    #expect(chat.draft.isEmpty && !chat.working && chat.notice == nil)
    chat.draft = "Next"
    chat.restoreAccepted()
    #expect(chat.draft == "Keep me\nNext")
}

@MainActor @Test func idleTerminalWithoutAReceiptOffersRecoveryWithoutSendingAgain() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    func state(pending: Bool, unconfirmed: Bool = false) throws -> Packet {
        let text = pending ? #""Keep me""# : "null"
        return try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"%4","model":"opus","effort":"medium","pending":\#(text),"unconfirmed":\#(unconfirmed)}"#)
    }
    try chat.receive(state(pending: false))
    chat.draft = "Keep me"
    chat.send()
    try chat.receive(.reply(2, nil))
    try chat.receive(state(pending: true))
    #expect(chat.working && chat.pending == "Keep me" && chat.interruptedSend == nil)
    try chat.receive(state(pending: true, unconfirmed: true))
    #expect(!chat.working && chat.pending == nil && chat.interruptedSend != nil)
    chat.restoreAccepted()
    #expect(chat.draft == "Keep me" && chat.sending == nil)
}

@MainActor @Test func onlyANewerEchoConfirmsASendAndRestoreStaysWithThatConversation() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    let state = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"live","pane":"%4","model":"opus","effort":"medium"}"#)
    func join(new: Bool = false) throws {
        chat.connect(to: Machine(host: "test.invalid", user: "tester"), new: new)
        try chat.receive(packet(#"{"connect":1,"koala":1}"#))
        try chat.receive(.opened)
    }
    func asked(_ n: UInt64, _ text: String, before: Bool = false) -> Packet {
        .turn(Turn(n: n, kind: "asked", text: text, status: "", at: "", note: "", before: before))
    }
    try join()
    try chat.receive(state)
    try chat.receive(asked(1, "Repeat"))
    chat.draft = "Repeat"
    chat.send()
    try chat.receive(.reply(2, nil))
    try chat.receive(.reset(3))
    try chat.receive(asked(90, "Repeat", before: true))
    try chat.receive(asked(1, "Repeat"))
    try chat.receive(asked(2, "Unrelated"))
    #expect(chat.sending == "Repeat")
    try chat.receive(asked(1, "Repeat"))
    #expect(chat.sending == "Repeat")
    chat.suspend()
    #expect(chat.interruptedSend != nil && chat.draft.isEmpty)
    try join()
    try chat.receive(state)
    try chat.receive(.reset(3))
    try chat.receive(asked(1, "Repeat"))
    try chat.receive(asked(2, "Unrelated"))
    #expect(chat.interruptedSend != nil)
    try chat.receive(asked(3, "Repeat"))
    #expect(chat.interruptedSend == nil)
    chat.draft = "Other"
    chat.send()
    try chat.receive(.reply(5, nil))
    chat.suspend()
    #expect(chat.interruptedSend != nil)
    try join(new: true)
    #expect(chat.interruptedSend == nil && chat.draft.isEmpty)
}

@MainActor @Test func reconnectRequiresTheSavedConversationAndPaneBeforeEnablingSend() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    func opened() throws {
        chat.connect(to: Machine(host: "test.invalid", user: "tester"))
        try chat.receive(packet(#"{"connect":1,"koala":1}"#))
        try chat.receive(.opened)
    }
    func state(_ conversation: String, _ pane: String) throws -> Packet {
        try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"\#(conversation)","pane":"\#(pane)","model":"opus","effort":"medium"}"#)
    }
    try opened()
    try chat.receive(state("original", "%42"))
    try opened()
    try chat.receive(state("", ""))
    #expect(!chat.connected && chat.connecting)
    #expect(throws: ConnectionError.remote("Busy")) { try chat.receive(.reply(3, "Busy")) }
    #expect(defaults.object(forKey: "conversation") != nil)
    try opened()
    try chat.receive(state("original", "%42"))
    #expect(chat.connected && !chat.connecting)
    try opened()
    try chat.receive(state("other", "%42"))
    #expect(!chat.connected && defaults.object(forKey: "conversation") == nil)
    try opened()
    try chat.receive(state("original", "%42"))
    try opened()
    try chat.receive(state("original", "%8"))
    #expect(!chat.connected && defaults.object(forKey: "conversation") == nil)
}

@MainActor @Test(.timeLimit(.minutes(1))) func occupiedRetriesTheExactConversationOnOneLinkAndGoneAllowsANewChat() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let saved = Machine(host: "test.invalid", user: "tester", fingerprint: "trusted")
    let address = ["id": "session", "pane": "%3"]
    defaults.setVolatileDomain(["machine": try JSONEncoder().encode(saved)], forName: UserDefaults.argumentDomain)
    defaults.set(address, forKey: "conversation")
    let wire = MemoryTransport()
    var connections = 0
    let chat = Chat(defaults: defaults) { connections += 1; return wire }
    defer { chat.suspend() }
    chat.connect()
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next())
    try chat.receive(.reply(1, nil))
    for id in 2...3 {
        let bytes = try #require(await reader.next())
        let object = try JSONSerialization.jsonObject(with: bytes)
        let sorted = try JSONSerialization.data(withJSONObject: object, options: .sortedKeys)
        #expect(String(decoding: sorted, as: UTF8.self) == #"{"id":\#(id),"method":"reconnect","params":{"id":"session","pane":"%3"}}"#)
        #expect(connections == 1 && chat.connecting && !chat.connected)
        #expect(defaults.dictionary(forKey: "conversation") as? [String: String] == address)
        if id == 2 { try chat.receive(packet(#"{"id":2,"error":"Waiting","code":"occupied"}"#)) }
    }
    try chat.receive(packet(#"{"id":3,"error":"Missing","code":"gone"}"#))
    #expect(chat.conversationGone && !chat.connecting && !chat.connected && chat.notice == "Missing")
    #expect(defaults.object(forKey: "conversation") == nil && chat.machine == saved)
    chat.connect()
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    try chat.receive(packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#))
    #expect(chat.connected && !chat.conversationGone && chat.empty && chat.notice == nil)
}

@MainActor private final class MemoryTransport: ChatTransport {
    let incoming = AsyncStream<Data>.makeStream()
    let outgoing = AsyncStream<Data>.makeStream()
    var holdFirstWrite = false
    let gate = AsyncStream<Void>.makeStream()

    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws {
        for await data in incoming.stream { try receive(data) }
    }

    func send(_ bytes: Data) async throws {
        if holdFirstWrite {
            holdFirstWrite = false
            for await _ in gate.stream { break }
        }
        outgoing.continuation.yield(bytes)
    }
}

@MainActor @Test(.timeLimit(.minutes(1))) func outgoingRequestsKeepWireOrderEvenIfTheFirstWriteStalls() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    wire.holdFirstWrite = true
    let chat = Chat(defaults: defaults) { wire }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1}"#))
    try chat.receive(.opened)
    try chat.receive(packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","conv":"","pane":"","model":"opus","effort":"medium"}"#))
    chat.setEffort(.high)
    try #require(chat.connected && !chat.connecting)
    chat.draft = "Hello\n🐨"
    chat.send()
    chat.stop()
    await Task.yield()
    wire.gate.continuation.finish()
    var reader = wire.outgoing.stream.makeAsyncIterator()
    for expected in [
        #"{"id":1,"method":"ping","params":{}}"#,
        #"{"id":2,"method":"model","params":{"effort":"high","model":"opus"}}"#,
        #"{"id":3,"method":"say","params":{"prompt":true,"text":"Hello\n🐨"}}"#,
        #"{"id":4,"method":"interrupt","params":{}}"#
    ] {
        let bytes = try #require(await reader.next())
        let object = try JSONSerialization.jsonObject(with: bytes)
        let sorted = try JSONSerialization.data(withJSONObject: object, options: .sortedKeys)
        #expect(String(decoding: sorted, as: UTF8.self) == expected)
    }
}

@MainActor @Test(.timeLimit(.minutes(1))) func missingHeartbeatClosesOnlyTheUnresponsiveTransport() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    let chat = Chat(defaults: defaults, pingInterval: .milliseconds(50)) { wire }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    wire.incoming.continuation.yield(Data(#"{"connect":1,"koala":1}"#.utf8))
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next())
    wire.incoming.continuation.yield(Data(#"{"id":1,"result":true}"#.utf8))
    let next = try #require(await reader.next())
    #expect(String(decoding: next, as: UTF8.self).contains("\"ping\""))
    for _ in 0..<100 where chat.connecting { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!chat.connecting && !chat.connected)
    #expect(chat.notice == ConnectionError.closed.localizedDescription)
}
