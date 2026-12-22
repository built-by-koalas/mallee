import Foundation
import NIOCore
import NIOPosix
import Testing
import UserNotifications
@testable import Mallee

private let run = #","asks":{"text":"Run the tests?","options":["Yes","No"],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null,"kind":"permission","whole":true,"command":"cargo test","request":"r1","once":1,"deny":2,"asked_by":{"name":"relay-tests","agent":"codex"},"machine":"box","cwd":"~/src/mallee"}"#

private func shown(_ request: String = "r1", command: String = "cargo test", cwd: String = "~/src/mallee") -> Notices.Shown? {
    Notices.Shown(["request": request, "command": command, "cwd": cwd])
}

@MainActor private func asking() async throws -> (Phone, Notices) {
    let phone = try Phone()
    let notices = Notices()
    notices.moved(to: .inactive, phone.chat)
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a", more: run))
    return (phone, notices)
}

@MainActor @Test(.timeLimit(.minutes(1))) func anApprovalFromTheLockScreenSendsOnlyTheQuestionItShowed() async throws {
    let (phone, notices) = try await asking()
    defer { phone.close() }
    await notices.act("once", thread: "a", shown: shown()) {
        #expect($0 == "Run once on box, in ~/src/mallee: cargo test")
        return true
    }
    let call = try await phone.call()
    #expect(call.method == "answer" && call.params.n == [1] && call.params.question?.request == "r1" && call.params.thread == "a")
}

@MainActor @Test(.timeLimit(.minutes(1))) func nothingIsApprovedWithoutTheOwnerOrForAnotherQuestion() async throws {
    let (phone, notices) = try await asking()
    defer { phone.close() }
    await notices.act("once", thread: "a", shown: shown()) { _ in false }
    #expect(!phone.chat.answering && phone.chat.notice != nil)
    await notices.act("once", thread: "a", shown: shown("r0")) { _ in Issue.record("Asked for Face ID for a stale question"); return true }
    #expect(!phone.chat.answering)
    // Asked under the same request, as codex does, for another command or in another folder.
    for other in [shown(command: "ls"), shown(cwd: "~")] {
        await notices.act("once", thread: "a", shown: other) { _ in Issue.record("Asked for Face ID for another command"); return true }
        await notices.act("deny", thread: "a", shown: other) { _ in true }
        #expect(!phone.chat.answering)
    }
    await notices.act("once", thread: "a", shown: shown()) { _ in
        try? phone.receive(phone.state("a", more: run.replacing("cargo test", with: "rm -rf /")))
        return true
    }
    #expect(!phone.chat.answering && phone.chat.session?.asks?.command == "rm -rf /")
    try phone.receive(phone.state("a", more: run))
    // It changes while Face ID is on screen.
    await notices.act("once", thread: "a", shown: shown()) { _ in
        try? phone.receive(phone.state("a", more: run.replacing("cargo test", with: "rm -rf /").replacing("r1", with: "r2")))
        return true
    }
    #expect(!phone.chat.answering && phone.chat.thread == "a")
}

@MainActor @Test(.timeLimit(.minutes(1))) func refusingNeedsNoFaceID() async throws {
    let (phone, notices) = try await asking()
    defer { phone.close() }
    await notices.act("deny", thread: "a", shown: shown()) { _ in Issue.record("Asked"); return false }
    #expect(try await phone.call().params.n == [2])
}

@MainActor @Test func aLostLinkOpensTheQuestionAndSendsNothing() async throws {
    let (phone, notices) = try await asking()
    defer { phone.close() }
    phone.chat.suspend()
    await notices.act("once", thread: "b", shown: shown()) { _ in true }
    #expect(phone.chat.thread == "b" && !phone.chat.answering)
}

@MainActor @Test func onlyNewsIsToldAndOnlyShortPlainCommandsAreOffered() throws {
    func rows(_ states: [String]) throws -> [AgentThread] {
        try JSONDecoder().decode([AgentThread].self, from: Data(("[" + states.enumerated().map {
            #"{"thread":"t\#($0.offset)","machine":"box","agent":"claude","title":"T","state":"\#($0.element)"}"#
        }.joined(separator: ",") + "]").utf8))
    }
    let old = try rows(["working", "asks", "working", "idle", "working"])
    var new = try rows(["unread", "asks", "asks", "idle", "failed"])
    #expect(Notices.news(from: old, to: new) == [.done(new[0]), .asks(new[2]), .done(new[4])])
    new[0].away = "box is offline"
    #expect(Notices.news(from: old, to: new).count == 2)

    func question(_ old: String = "", _ new: String = "") throws -> Question {
        #expect(old.isEmpty || run.contains(old))
        let json = String(run.dropFirst(#","asks":"#.count))
        return try JSONDecoder().decode(Question.self, from: Data((old.isEmpty ? json : json.replacing(old, with: new)).utf8))
    }
    let shown = try #require(Notices.approvable(try question()))
    #expect(shown.by == "relay-tests · codex · box" && shown.body == "cargo test\nin ~/src/mallee")
    for command in [String(repeating: "a", count: 109), #"a\nb"#, #"a\u202eb"#, "rm שלום", "echo مرحبا"] { #expect(Notices.approvable(try question("cargo test", command)) == nil) }
    // Without a folder, a machine or anyone who asks, or with one that is cut or hides something, the app has to be opened.
    for (old, new) in [(#","cwd":"~/src/mallee""#, ""), ("~/src/mallee", ""), ("~/src/mallee", #"~/a\u200bb"#), ("~/src/mallee", "~/אב"), ("relay-tests", "אב"), ("~/src/mallee", String(repeating: "d", count: 111)),
                       (#""machine":"box","#, ""), (#""asked_by":{"name":"relay-tests","agent":"codex"},"#, ""), ("relay-tests", String(repeating: "n", count: 40))] {
        #expect(Notices.approvable(try question(old, new)) == nil)
    }
}

@MainActor @Test func aQuestionRingsOnceAndItsFullNoticeStays() async throws {
    let phone = try Phone()
    defer { phone.close() }
    var posted: [UNNotificationRequest] = []
    let notices = Notices { posted.append($0) }
    func home(_ state: String) -> String {
        #"{"event":"home","host":"MacBook","machines":[],"threads":[{"thread":"a","machine":"box","agent":"claude","title":"A","state":"\#(state)","asks":"Run it?"}]}"#
    }
    phone.chat.open("a")
    try phone.receive(#"{"id":\#(try await phone.call().id),"result":true}"#, #"{"event":"reset","count":0}"#, phone.state("a"), home("working"))
    notices.moved(to: .background, phone.chat)
    // The list first: the plain one rings, the one that takes its place does not.
    try phone.receive(home("asks"), phone.state("a", more: run))
    #expect(posted.map(\.content.categoryIdentifier) == ["", "run"] && posted.map { $0.content.sound != nil } == [true, false])
    #expect(posted[0].content.title == "A needs you" && posted[0].content.subtitle.isEmpty && posted[0].content.body.isEmpty, "What it asks can hold a command")
    #expect(Notices.Shown(posted[0].content.userInfo) == nil && Notices.Shown(posted[1].content.userInfo) == shown())
    // The thread first: it rings, and the list does not replace it.
    try phone.receive(phone.state("a"), home("working"))
    posted = []
    try phone.receive(phone.state("a", more: run.replacing("r1", with: "r2")), home("asks"))
    #expect(posted.map(\.content.categoryIdentifier) == ["run"] && posted.first?.content.sound != nil)
    // Another command under the same request takes its place.
    try phone.receive(phone.state("a", more: run.replacing("r1", with: "r2").replacing("cargo test", with: "rm -rf /")))
    #expect(posted.count == 2 && posted.last?.content.body == "rm -rf /\nin ~/src/mallee")
}

@Test func connectionErrorsSayWhatToDo() {
    let refused = IOError(errnoCode: ECONNREFUSED, reason: "connect")
    #expect(ConnectionError.words(for: refused, host: "box").contains("Remote Login"))
    #expect(ConnectionError.words(for: ChannelError.connectTimeout(.seconds(1)), host: "box").hasPrefix("box did not answer."))
    #expect(ConnectionError.words(for: ConnectionError.remote("zsh: command not found: mallee"), host: "box").hasPrefix("Mallee is not installed on box."))
    #expect(ConnectionError.words(for: ConnectionError.remote("env: mallee: No such file or directory"), host: "box").hasPrefix("Mallee is not installed on box."))
    // What tests/phone_key.rs runs, and only its own three pairs of single quotes.
    let key = Identity.only + "ssh-ed25519 AAAA mallee-iphone"
    #expect(Identity.setup(key) == "sh -c '" + Identity.replace + "' mallee '" + key + "' '" + Identity.others + "'")
    #expect(Identity.setup(key).count { $0 == "'" } == 6)
}
