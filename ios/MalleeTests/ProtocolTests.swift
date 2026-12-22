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
        let command = machine.command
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
        #expect(pieces.first == #"exec sh -c 'export PATH="$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"; dir=$(printf %s "$1" | base64 -d) || exit 1; cd -- \#(cd) || exit 1; exec mallee connect --koala --sessions"#)
    }
    #expect(!Machine(host: "box", user: "kim", port: 0).valid)
    #expect(!Machine(host: "box", user: "kim ").valid)
    #expect(!Machine(host: "box", user: "kim", project: "a\nb").valid)
    let message = "What's new?\n$HOME; 🐨"
    let bytes = try JSONEncoder().encode(Request(id: 1, method: .say, params: Say(target: live, text: message)))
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

private let live = KoalaTarget(pane: "%4", pid: 42, agent: "claude", conv: "live")
private let other = KoalaTarget(pane: "%5", pid: 43, agent: "pi", conv: "other")

private func row(_ target: KoalaTarget, current: Bool = false) -> Koala {
    Koala(target: target, model: "", effort: "", title: "", doing: "", busy: false, waiting: false, current: current)
}

private func stateOf(_ target: KoalaTarget, busy: Bool = false, asks: Question? = nil) -> Packet {
    .state(SessionState(target: target, agent: target.agent, busy: busy, starting: false, stopping: false,
                        interrupted: false, sign_in: false, pending: nil, unconfirmed: false, writing: "",
                        doing: "", asks: asks, conv: target.conv, pane: target.pane, model: "", effort: ""))
}

@Test func helperMetadataAcceptsExactNamesAndLegacyPaneIDsOnly() throws {
    let old = #"[{"name":"repo","windows":[{"agent":"codex","machine":"box","pane":"%42","working":true,"inbox":{"prompt":"old","options":["Allow"]}}]}]"#
    let named = #"[{"windows":[{"name":"relay-tests","agent":"codex","machine":"box","since":100,"pane":"%42"}]}]"#
    let changed = #"[{"windows":[{"name":"relay-qa","agent":"codex","machine":"box","since":100,"pane":"%42"},{"name":"relay-tests","agent":"pi","machine":"fedora","since":300,"pane":"%84"}]}]"#
    guard case .windows(let older) = try packet(old), case .windows(let first) = try packet(named),
          case .windows(let later) = try packet(changed) else { Issue.record("Expected step metadata"); return }
    func step(_ key: String, at: String = "1970-01-01T00:03:20Z") -> Turn {
        Turn(n: 1, kind: "tool", text: "Check", status: "ok", at: at, note: "mallee sub wait " + key)
    }
    #expect(older.first?.label == "s42")
    #expect(first.first?.label == "relay-tests")
    #expect(step("s42").stepDetail(in: older) == "s42 @box")
    for key in ["relay-tests", "s42", "%42"] {
        #expect(step(key).stepDetail(in: first) == "relay-tests @box")
    }
    #expect(step("relay").stepDetail(in: first) == nil)
    #expect(step("relay-tests").stepDetail(in: first + later) == nil)
    #expect(step("relay-tests").stepDetail(in: later) == nil)
    #expect(step("s42").stepDetail(in: later) == "relay-qa @box")
    #expect(step("relay-tests", at: "1970-01-01T00:06:40.100Z").stepDetail(in: later) == "relay-tests @fedora")
    let start = Turn(n: 1, kind: "tool", text: "Start", status: "", at: "", note: "mallee sub start codex --name relay-tests --on box task")
    #expect(start.stepDetail(in: []) == "relay-tests @box")
}

@MainActor @Test(.timeLimit(.minutes(1))) func renamingCannotRouteAnAnswerByName() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    let chat = Chat(defaults: defaults) { wire }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true), row(other)]))
    try chat.receive(.reply(2, nil))
    let ask = Question(text: "Which?", options: ["A","B"], notes: [], multi: false, ticked: [],
                       tabs: [], tab: 0, custom: false, write_in: nil, request: "request-7")
    try chat.receive(stateOf(live, asks: ask))
    let first = Turn(n: 1, kind: "tool", text: "Waiting", status: "", at: "1970-01-01T00:03:20Z", note: "mallee sub wait relay-tests")
    let next = Turn(n: 2, kind: "tool", text: "Waiting", status: "", at: "1970-01-01T00:04:20Z", note: first.note)
    try chat.receive(.turn(first))
    try chat.receive(packet(#"[{"windows":[{"name":"relay-tests","pane":"%4","agent":"claude","machine":"box","since":100},{"name":"other","pane":"%5","agent":"pi","machine":"fedora","since":100}]}]"#))
    try chat.receive(packet(#"[{"windows":[{"name":"relay-qa","pane":"%4","agent":"claude","machine":"box","since":100},{"name":"relay-tests","pane":"%5","agent":"pi","machine":"fedora","since":100}]}]"#))
    try chat.receive(.reset(2))
    try chat.receive(.turn(first))
    try chat.receive(.turn(next))
    #expect(chat.transcript.detail(for: first) == "relay-tests @box")
    #expect(chat.transcript.detail(for: next) == "relay-tests @fedora")
    #expect(chat.koalas.map(\.target) == [live, other])
    var stale = ask
    stale.request = "request-6"
    chat.answer(stale, target: live, choices: [1])
    chat.answer(ask, target: other, choices: [1])
    #expect(!chat.answering)
    chat.answer(ask, target: live, choices: [2])
    #expect(chat.answering)
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next()) // ping
    _ = try #require(await reader.next()) // select
    let reply = try #require(await reader.next())
    try assertJSON(reply, #"{"id":3,"method":"answer","params":{"n":[2],"question":{"custom":false,"multi":false,"notes":[],"options":["A","B"],"request":"request-7","tab":0,"tabs":[],"text":"Which?","ticked":[]},"target":{"agent":"claude","conv":"live","pane":"%4","pid":42}}}"#)
}

@Test func conversationTitlesArePresentationOnly() throws {
    #expect(row(live).displayTitle == "koala")
    func named(_ title: String, _ target: KoalaTarget) -> Koala {
        Koala(target: target, model: "", effort: "", title: title, doing: "", busy: false, waiting: false, current: false)
    }
    let before = named("Fix search", live)
    let renamed = named("Check release", live)
    let reused = named("Fix search", other)
    #expect(before.displayTitle == reused.displayTitle)
    #expect(before.id == renamed.id && before.id != reused.id)
    #expect(before.target == renamed.target && before.target != reused.target)
    let data = try JSONEncoder().encode(Selection(target: before.target))
    #expect(!String(decoding: data, as: UTF8.self).contains("Fix search"))
}

@Test func decodesTheRustConnectStream() throws {
    let url = try #require(Bundle(for: TestResources.self).url(forResource: "koala", withExtension: "jsonl"))
    let rows = try String(contentsOf: url, encoding: .utf8).split(separator: "\n").map { try packet(String($0)) }
    guard rows.count == 11, case .greeting(let hello) = rows[0], case .opened = rows[1],
          case .reset(2) = rows[2], case .turn(let earlier) = rows[3], case .turn(let reply) = rows[4],
          case .state(let session) = rows[5], case .agents(let agents) = rows[6], case .koalas(let koalas) = rows[7],
          case .reply(3, .some, false, .occupied, nil) = rows[8], case .reply(4, .some, false, .gone, nil) = rows[9],
          case .reply(5, nil, false, nil, 1) = rows[10] else {
        Issue.record("Unexpected connect --koala --sessions stream")
        return
    }
    #expect(hello.sessions == true)
    #expect(earlier.before && !reply.before && reply.text == "Ready 🐨")
    #expect(session.pane == "%2" && session.conv == "chat" && session.writing == "Checking")
    #expect(session.unconfirmed == false)
    #expect(session.asks?.ticked == [true, false] && session.asks?.tabs.first?.name == "Build")
    #expect(agents.first?.label("opus") == "Opus" && agents.first?.efforts == ["medium"])
    #expect(koalas.first?.target == session.target && session.target?.pid == 17)
    #expect(koalas.first?.waiting == true && koalas.first?.current == true)
}

@Test func rejectsReadOnlyAndUnsupportedStreams() throws {
    for line in [#"{"connect":1}"#, #"{"connect":2,"koala":1,"sessions":true}"#,
                 #"{"connect":1,"koala":2}"#, #"{"connect":1,"koala":1}"#] {
        #expect(throws: ConnectionError.incompatible) { try packet(line) }
    }
}

@Test func sixRealAgentReadersPreserveToolsQuestionsAndPRs() async throws {
    struct Sample: Decodable { let agent: String; let turns: [Turn] }
    let url = try #require(Bundle(for: TestResources.self).url(forResource: "agents", withExtension: "json"))
    let samples = try JSONDecoder().decode([Sample].self, from: Data(contentsOf: url))
    #expect(Set(samples.map(\.agent)) == ["claude", "codex", "agy", "opencode", "pi", "grok"])
    for sample in samples {
        var transcript = Transcript()
        transcript.reset(sample.turns.count)
        for turn in sample.turns { transcript.update(turn) }
        let exchange = try #require(transcript.exchanges.first)
        #expect(exchange.prompt == "How is the build?")
        #expect(exchange.steps.map(\.kind) == ["tool"])
        let reply = try #require(exchange.replies.first { $0.kind == "said" })
        let markdown = await Markdown.read(reply.text)
        #expect(markdown.blocks.contains { block in
            if case .pull(let pr) = block { return pr.number == "#51" }
            return false
        })
        if sample.agent == "claude" {
            #expect(exchange.replies.map(\.kind) == ["said", "question", "answer"])
            #expect(exchange.replies.last?.question == exchange.replies[1].n)
        }
    }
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
    let question = try JSONDecoder().decode(Question.self, from: Data(#"{"request":"nonce","text":"Which one?","options":["iOS","Both"],"notes":["",""],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":false,"write_in":null}"#.utf8))
    let request = Request(id: 4, method: .answer, params: Answer(target: live, question: question, n: [2]))
    struct Reply: Decodable { struct Body: Decodable { let question: Question; let n: [Int] }; let params: Body }
    let reply = try JSONDecoder().decode(Reply.self, from: JSONEncoder().encode(request))
    #expect(reply.params.question == question)
    #expect(reply.params.n == [2])
    #expect(question.written("Other", selected: [], target: live).ticked == nil)
}

@MainActor @Test func aWriteInKeepsTheFinalChoicesAndEchoesTheOriginalQuestion() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    let state = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium","asks":{"request":"nonce","text":"Tests?","options":["Core","Bench","Other"],"notes":[],"multi":true,"ticked":[true,false,false],"tabs":[],"tab":0,"custom":true,"write_in":3}}"#)
    try chat.receive(state)
    #expect(chat.selected == [1])
    chat.selected = [2]
    try chat.receive(state)
    let question = try #require(chat.session?.asks)
    let reply = question.written("Also test SSH", selected: chat.selected, target: live)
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
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    try chat.receive(packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium"}"#))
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
    #expect(transcript.exchanges.first?.replies.map(\.text) == ["One question", "Which platform?"])
    append(6, "question", "Which platform?", answer: "iOS")
    append(7, "answer", "iOS")
    append(8, "asked", "What’s next?")
    let exchanges = transcript.exchanges
    #expect(exchanges.map(\.prompt) == ["Where are we?", "What’s next?"])
    #expect(exchanges[0].steps.map(\.text) == ["Checked", "Started"])
    #expect(exchanges[0].replies.map(\.text) == ["One question", "Which platform?", "iOS"])
    #expect(exchanges[1].steps.isEmpty)
}

@Test func githubPullCardsRetainTheSurroundingText() throws {
    func card(_ line: String) -> PullRequest? {
        guard let parsed = try? AttributedString(markdown: line) else { return nil }
        return PullRequest(parsed)
    }
    let url = "https://github.com/built-by-koalas/mallee/pull/50"
    let pull = try #require(card("[Plans](\(url)) · CI passed"))
    #expect(pull.title == "Plans" && pull.detail == "CI passed" && pull.number == "#50")
    #expect(pull.url.absoluteString == url && pull.sentence == nil)
    #expect(card("Review \(url) today.")?.sentence.map { String($0.characters) } == "Review #50 today.")
    #expect(card("See [the fix](\(url)).")?.sentence.map { String($0.characters) } == "See the fix.")
    #expect(card("https://github.com.invalid/a/b/pull/50") == nil)
    #expect(card(url + "foo") == nil)
    #expect(card("file:///tmp/review") == nil)
    #expect(card(String(repeating: "[", count: 2048) + url) == nil)
    #expect(card(String(repeating: "🐨", count: 512) + url) == nil)
    #expect(card("[noise [Plans](\(url))")?.title == "Plans")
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
    chat.connect()
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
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
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    try chat.receive(.reply(1, nil)) // ping
    let idle = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium"}"#)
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
    try chat.receive(packet(#"{"event":"state","busy":true,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium"}"#))
    chat.stop()
    try chat.receive(.reply(6, nil))
    try chat.receive(idle)
    #expect(chat.draft.isEmpty && !chat.working)
    chat.draft = "Queued"
    chat.send()
    try chat.receive(.reply(7, nil))
    chat.suspend()
    #expect(chat.draft.isEmpty)
    chat.restoreDraft()
    #expect(chat.draft == "Queued")
}

@MainActor @Test func stoppingBeforeTheTranscriptEchoOffersRestoreWithoutResending() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    defer { chat.suspend() }
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    try chat.receive(.reply(1, nil))
    func state(_ stopped: Bool) throws -> Packet {
        try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":\#(stopped),"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium"}"#)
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
    chat.restoreDraft()
    #expect(chat.draft == "Keep me\nNext")
}

@MainActor @Test func idleTerminalWithoutAReceiptOffersRecoveryWithoutSendingAgain() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    func state(pending: Bool, unconfirmed: Bool = false) throws -> Packet {
        let text = pending ? #""Keep me""# : "null"
        return try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium","pending":\#(text),"unconfirmed":\#(unconfirmed)}"#)
    }
    try chat.receive(state(pending: false))
    chat.draft = "Keep me"
    chat.send()
    try chat.receive(.reply(2, nil))
    try chat.receive(state(pending: true))
    #expect(chat.working && chat.pending == "Keep me" && chat.interruptedSend == nil)
    try chat.receive(state(pending: true, unconfirmed: true))
    #expect(!chat.working && chat.pending == nil && chat.interruptedSend != nil)
    chat.restoreDraft()
    #expect(chat.draft == "Keep me" && chat.sending == nil)
}

@MainActor @Test func onlyANewerEchoConfirmsASendAndRestoreStaysWithThatConversation() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    let state = try packet(#"{"event":"state","busy":false,"starting":false,"stopping":false,"interrupted":false,"sign_in":false,"writing":"","doing":"","agent":"claude","target":{"pane":"%4","pid":42,"conv":"live","agent":"claude"},"conv":"live","pane":"%4","model":"opus","effort":"medium"}"#)
    func join(ping: Int) throws {
        chat.connect(to: Machine(host: "test.invalid", user: "tester"))
        try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
        try chat.receive(.opened)
        try chat.receive(.koalas([row(live, current: true)]))
        try chat.receive(.reply(ping + 1, nil))
    }
    func asked(_ n: UInt64, _ text: String, before: Bool = false) -> Packet {
        .turn(Turn(n: n, kind: "asked", text: text, status: "", at: "", note: "", before: before))
    }
    try join(ping: 1)
    try chat.receive(state)
    try chat.receive(asked(1, "Repeat"))
    chat.draft = "Repeat"
    chat.send()
    try chat.receive(.reply(3, nil))
    try chat.receive(.reset(3))
    try chat.receive(asked(90, "Repeat", before: true))
    try chat.receive(asked(1, "Repeat"))
    try chat.receive(asked(2, "Unrelated"))
    #expect(chat.sending == "Repeat")
    try chat.receive(asked(1, "Repeat"))
    #expect(chat.sending == "Repeat")
    chat.suspend()
    #expect(chat.interruptedSend != nil && chat.draft.isEmpty)
    try join(ping: 4)
    try chat.receive(state)
    try chat.receive(.reset(3))
    try chat.receive(asked(1, "Repeat"))
    try chat.receive(asked(2, "Unrelated"))
    #expect(chat.interruptedSend != nil)
    try chat.receive(asked(3, "Repeat"))
    #expect(chat.interruptedSend == nil)
    chat.draft = "Other"
    chat.send()
    try chat.receive(.reply(6, nil))
    chat.suspend()
    #expect(chat.interruptedSend != nil)
    chat.connect()
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([]))
    #expect(chat.interruptedSend == nil && chat.draft.isEmpty)
}

@MainActor @Test func replayCannotAcknowledgeAnUnacceptedSendAndRetryKeepsNewIntent() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    let hello = try packet(#"{"connect":1,"koala":1,"sessions":true}"#)
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(hello)
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(live))
    chat.draft = "Repeat"
    chat.send()
    try chat.receive(.reset(1))
    try chat.receive(.turn(Turn(n: 8, kind: "asked", text: "Repeat", status: "", at: "", note: "")))
    try chat.receive(.reply(3, "Check the active question."))
    #expect(chat.draft == "Repeat" && chat.sending == nil)
    chat.suspend()
    chat.connect(newKoala: true)
    chat.suspend()
    chat.connect()
    try chat.receive(hello)
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    #expect(chat.choosing && chat.onHome)
}

@MainActor @Test func messageDraftsAndWrittenAnswersStayWithTheirOriginalQuestion() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    let unnamed = KoalaTarget(pane: live.pane, pid: live.pid, agent: live.agent, conv: "")
    try chat.receive(.koalas([row(unnamed, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(unnamed))
    chat.draft = "My prompt"
    try chat.receive(stateOf(unnamed, asks: ask(0)))
    chat.draft = "Keep this answer"
    chat.home()
    try chat.receive(.reply(3, nil))
    try chat.receive(.koalas([row(live)]))
    chat.select(live)
    try chat.receive(.reply(4, nil))
    try chat.receive(stateOf(live, asks: ask(0)))
    #expect(chat.draft == "Keep this answer")
    chat.draft = ""
    try chat.receive(stateOf(live))
    #expect(chat.draft.isEmpty)
    chat.restoreDraft()
    #expect(chat.draft == "My prompt")

    func ask(_ tab: Int) -> Question {
        Question(text: "Which tests?", options: ["All", "Other"], notes: [], multi: false, ticked: [],
                 tabs: [.init(name: "Client", done: false), .init(name: "Server", done: false)],
                 tab: tab, custom: true, write_in: 2, request: "request\(tab)")
    }
    #expect(ask(0).title == "koala asks · Client" && ask(1).title == "koala asks · Server")
    try chat.receive(stateOf(live, asks: ask(0)))
    #expect(chat.draft.isEmpty)
    chat.draft = "Client only"
    chat.home()
    try chat.receive(.reply(5, nil))
    chat.select(live)
    try chat.receive(.reply(6, nil))
    try chat.receive(stateOf(live, asks: ask(0)))
    #expect(chat.draft == "Client only")
    try chat.receive(stateOf(live, asks: ask(1)))
    #expect(chat.draft.isEmpty)
    chat.send()
    #expect(!chat.answering)
    try chat.receive(stateOf(live))
    #expect(chat.draft == "My prompt")
}

@MainActor @Test func identityArrivingWhileTypingNeverAssignsAPrivateDraftToADesktopSelection() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    let unnamed = KoalaTarget(pane: "%7", pid: 7, agent: "opencode", conv: "")
    let resumed = KoalaTarget(pane: "%7", pid: 7, agent: "opencode", conv: "selected")
    try chat.receive(.koalas([row(unnamed, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(unnamed))
    chat.draft = "Private"
    chat.home()
    try chat.receive(.reply(3, nil))
    chat.select(unnamed)
    try chat.receive(.reply(4, nil))
    try chat.receive(stateOf(unnamed))
    #expect(chat.draft.isEmpty && chat.restorableDraft == "Private")
    chat.restoreDraft()
    try chat.receive(stateOf(resumed))
    #expect(chat.draft.isEmpty && chat.restorableDraft == "Private")
    chat.send()
    #expect(chat.sending == nil)
    chat.restoreDraft()
    #expect(chat.draft == "Private")
}

@MainActor @Test func anInitialSnapshotIsNotAReceiptForANewMessage() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(live))
    chat.draft = "Repeat"
    chat.send()
    try chat.receive(.reply(3, nil))
    try chat.receive(.reset(2))
    try chat.receive(.turn(Turn(n: 8, kind: "asked", text: "Repeat", status: "", at: "", note: "")))
    try chat.receive(.turn(Turn(n: 9, kind: "said", text: "Old reply", status: "", at: "", note: "")))
    try chat.receive(stateOf(live))
    #expect(chat.restorableDraft == "Repeat")
    try chat.receive(.turn(Turn(n: 8, kind: "asked", text: "Repeat", status: "", at: "", note: "")))
    #expect(chat.restorableDraft == "Repeat")
    try chat.receive(.turn(Turn(n: 10, kind: "asked", text: "Repeat", status: "", at: "", note: "")))
    #expect(chat.restorableDraft == nil)

    // A cold select can acknowledge the write before the first transcript arrives.
    chat.home()
    try chat.receive(.reply(4, nil))
    chat.select(live)
    try chat.receive(.reply(5, nil))
    try chat.receive(stateOf(live))
    chat.draft = "Again"
    chat.send()
    try chat.receive(packet(#"{"id":6,"result":{"through":9}}"#))
    try chat.receive(.reset(2))
    try chat.receive(.turn(Turn(n: 9, kind: "asked", text: "Again", status: "", at: "", note: "")))
    try chat.receive(.turn(Turn(n: 10, kind: "asked", text: "Again", status: "", at: "", note: "")))
    try chat.receive(stateOf(live))
    #expect(chat.sending == nil && chat.restorableDraft == nil)
}

@MainActor @Test func aRejectedSendNeverStopsSomeoneElsesTurn() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(live))
    chat.draft = "Do this"
    chat.send()
    chat.stop()
    try chat.receive(stateOf(live, busy: true))
    try chat.receive(.reply(3, "The desktop started work."))
    #expect(chat.canNavigate && chat.draft == "Do this")
    chat.home()
    try chat.receive(.reply(4, nil))
    #expect(chat.onHome)
}

@MainActor @Test func explicitNewOnReconnectOpensThePickerAndRejectsAnOutdatedModel() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults) { MemoryTransport() }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"), newKoala: true)
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    #expect(chat.onHome && chat.choosing)
    let proposed = NewKoala(agent: "pi", model: "cached", effort: "high")
    func provider(_ model: String) -> Packet {
        .agents([Agent(name: "pi", installed: true, models: [.init(id: model, label: "Example")], efforts: ["high"])])
    }
    try chat.receive(provider("cached"))
    #expect(chat.canStart(proposed))
    try chat.receive(provider("current"))
    #expect(!chat.canStart(proposed))
    #expect(!chat.start(proposed))
    #expect(chat.choosing && chat.onHome)
    #expect(chat.start(NewKoala(agent: "pi", model: "current", effort: "high")))
    #expect(chat.opening)
    try chat.receive(.reply(2, nil))
    for starting in [true, false] {
        try chat.receive(.state(SessionState(target: nil, agent: "pi", busy: false, starting: starting,
                                            stopping: false, interrupted: false, sign_in: false, pending: nil, unconfirmed: false,
                                            writing: "", doing: "", asks: nil, conv: "", pane: "", model: "current", effort: "high")))
        #expect(chat.opening == starting)
    }
    try chat.receive(.note("Could not open the new koala."))
    #expect(chat.onHome && chat.canNavigate && chat.notice != nil)
    #expect(chat.start(NewKoala(agent: "pi", model: "current", effort: "high")))
    try chat.receive(.reply(3, nil))
    try chat.receive(.note("Could not open the new koala."))
    #expect(chat.onHome && chat.canNavigate && chat.notice != nil)
}

@MainActor @Test func currentDesktopWinsOnceAndDraftsNeverFollowASwitch() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    let chat = Chat(defaults: defaults) { wire }
    defer { chat.suspend() }
    defaults.set(try JSONEncoder().encode(other), forKey: "conversation")
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(other), row(live, current: true)]))
    #expect(chat.opening && !chat.canSend)
    chat.draft = "Only for the desktop"
    chat.send()
    #expect(chat.sending == nil)
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(live))
    #expect(chat.session?.target == live && chat.canSend)
    try chat.receive(.turn(Turn(n: 1, kind: "said", text: "First", status: "", at: "", note: "")))
    chat.home()
    try chat.receive(.reply(3, nil))
    try chat.receive(.koalas([row(live, current: true), row(other)]))
    #expect(chat.onHome && !chat.opening && chat.transcript.turns.isEmpty)
    chat.select(other)
    try chat.receive(.reply(4, nil))
    try chat.receive(stateOf(other))
    #expect(chat.session?.target == other && chat.draft.isEmpty && chat.transcript.turns.isEmpty)
    chat.draft = "For pi"
    chat.home()
    try chat.receive(.reply(5, nil))
    chat.select(live)
    try chat.receive(.reply(6, nil))
    try chat.receive(stateOf(live))
    #expect(chat.draft == "Only for the desktop")
    try chat.receive(.koalas([row(other, current: true), row(live)]))
    #expect(chat.session?.target == live && !chat.opening)
    chat.home()
    try chat.receive(.reply(7, nil))
    chat.select(live)
    try chat.receive(.reply(8, nil))
    #expect(throws: ConnectionError.incompatible) { try chat.receive(stateOf(other)) }
    #expect(!chat.canSend)
}

@MainActor @Test(.timeLimit(.minutes(1))) func occupiedRetriesExactTargetOnOneLinkAndGoneReturnsHome() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    let chat = Chat(defaults: defaults) { wire }
    defer { chat.suspend() }
    defaults.set(try JSONEncoder().encode(live), forKey: "conversation")
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(other), row(live)]))
    try chat.receive(.reply(2, "occupied", code: .occupied))
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next())
    for id in [2, 3] {
        struct Message: Decodable { struct Body: Decodable { let target: KoalaTarget }; let id: Int; let method: String; let params: Body }
        let data = try #require(await reader.next())
        let request = try JSONDecoder().decode(Message.self, from: data)
        #expect(request.id == id && request.method == "select" && request.params.target == live)
    }
    try chat.receive(.reply(3, "gone", code: .gone))
    #expect(chat.onHome && chat.canNavigate && chat.connected && !chat.canSend)
    #expect(defaults.object(forKey: "conversation") == nil)
    let catalog = Agent(name: "pi", installed: true, models: [.init(id: "acme/one", label: "One")], efforts: ["minimal"])
    try chat.receive(.agents([catalog]))
    #expect(!chat.start(NewKoala(agent: "pi", model: "invented", effort: "minimal")))
    #expect(!chat.opening)
    #expect(chat.start(NewKoala(agent: "pi", model: "acme/one", effort: "minimal")))
    let new = try #require(await reader.next())
    try assertJSON(new, #"{"id":4,"method":"new","params":{"agent":"pi","effort":"minimal","model":"acme/one"}}"#)
    try chat.receive(.reply(4, nil))
    try chat.receive(stateOf(other))
    #expect(chat.session?.target == other && chat.canSend)
}

private func assertJSON(_ bytes: Data, _ expected: String) throws {
    let object = try JSONSerialization.jsonObject(with: bytes)
    let sorted = try JSONSerialization.data(withJSONObject: object, options: [.sortedKeys, .withoutEscapingSlashes])
    #expect(String(decoding: sorted, as: UTF8.self) == expected)
}

@MainActor final class MemoryTransport: ChatTransport {
    let incoming = AsyncStream<Data>.makeStream()
    let outgoing = AsyncStream<Data>.makeStream()
    var command: String?
    var holdFirstWrite = false
    let gate = AsyncStream<Void>.makeStream()

    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws {
        self.command = command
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
    try chat.receive(packet(#"{"connect":1,"koala":1,"sessions":true}"#))
    try chat.receive(.opened)
    try chat.receive(.koalas([row(live, current: true)]))
    try chat.receive(.reply(2, nil))
    try chat.receive(stateOf(live))
    chat.draft = "Hello\n🐨"
    chat.send()
    chat.stop()
    #expect(!chat.canStop)
    try chat.receive(.reply(3, nil))
    await Task.yield()
    wire.gate.continuation.finish()
    var reader = wire.outgoing.stream.makeAsyncIterator()
    for expected in [
        #"{"id":1,"method":"ping","params":{}}"#,
        #"{"id":2,"method":"select","params":{"target":{"agent":"claude","conv":"live","pane":"%4","pid":42}}}"#,
        #"{"id":3,"method":"say","params":{"prompt":true,"target":{"agent":"claude","conv":"live","pane":"%4","pid":42},"text":"Hello\n🐨"}}"#,
        #"{"id":4,"method":"interrupt","params":{"target":{"agent":"claude","conv":"live","pane":"%4","pid":42}}}"#
    ] {
        let bytes = try #require(await reader.next())
        try assertJSON(bytes, expected)
    }
    #expect(wire.command?.contains("mallee connect --koala --sessions") == true)
    #expect(wire.command?.contains("--new") == false)
}

@MainActor @Test(.timeLimit(.minutes(1))) func missingHeartbeatClosesOnlyTheUnresponsiveTransport() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport()
    let chat = Chat(defaults: defaults, pingInterval: .milliseconds(50)) { wire }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    wire.incoming.continuation.yield(Data(#"{"connect":1,"koala":1,"sessions":true}"#.utf8))
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next())
    wire.incoming.continuation.yield(Data(#"{"id":1,"result":true}"#.utf8))
    let next = try #require(await reader.next())
    #expect(String(decoding: next, as: UTF8.self).contains("\"ping\""))
    for _ in 0..<100 where chat.connecting { try await Task.sleep(for: .milliseconds(5)) }
    #expect(!chat.connecting && !chat.connected)
    #expect(chat.notice == ConnectionError.closed.localizedDescription)
}

// The host answers one thing at a time, and saying something to a slow agent can take it 20 seconds.
@MainActor @Test(.timeLimit(.minutes(1))) func aSlowAnswerIsNotALostLink() async throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let wire = MemoryTransport(), interval = Duration.milliseconds(200)
    let chat = Chat(defaults: defaults, pingInterval: interval) { wire }
    defer { chat.suspend() }
    chat.connect(to: Machine(host: "test.invalid", user: "tester"))
    wire.incoming.continuation.yield(Data(#"{"connect":1,"koala":1,"sessions":true,"home":1}"#.utf8))
    wire.incoming.continuation.yield(Data(#"{"event":"opened"}"#.utf8))
    var reader = wire.outgoing.stream.makeAsyncIterator()
    _ = try #require(await reader.next())
    while !chat.connected { await Task.yield() }
    let sent = ContinuousClock.now
    await #expect(throws: ConnectionError.closed) { _ = try await chat.call(.places, [String: String]()) }
    #expect(sent.duration(to: .now) >= interval * 2 - .milliseconds(20) && !chat.connected)
}
