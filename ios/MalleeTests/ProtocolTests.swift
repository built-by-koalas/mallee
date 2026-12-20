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

@Test func shellOnlyReceivesTheQuotedProject() throws {
    let machine = Machine(host: "100.64.0.1", user: "kim", project: "~/Kim's $(echo nope); &")
    #expect(machine.valid)
    let command = machine.command(new: true, effort: .medium)
    #expect(command.contains(#"cd -- "$HOME"'/Kim'\''s $(echo nope); &' || exit 1"#))
    #expect(command.hasSuffix("connect --koala --agent claude --model opus --effort medium --new"))
    #expect(!Machine(host: "box", user: "kim", port: 0).valid)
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

@Test func sendsTheQuestionThatWasShown() throws {
    let question = try JSONDecoder().decode(Question.self, from: Data(#"{"text":"Which one?","options":["iOS","Both"],"notes":["",""],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":false,"write_in":null}"#.utf8))
    let request = Request(id: 4, method: .answer, params: Answer(question: question, n: [2]))
    struct Reply: Decodable { struct Body: Decodable { let question: Question; let n: [Int] }; let params: Body }
    let reply = try JSONDecoder().decode(Reply.self, from: JSONEncoder().encode(request))
    #expect(reply.params.question == question)
    #expect(reply.params.n == [2])
}

@MainActor @Test func aDisconnectedChatNeverSendsAndRestoresAnUnconfirmedDraft() throws {
    let suite = UUID().uuidString
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    let chat = Chat(defaults: defaults)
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
