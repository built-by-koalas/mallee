import Foundation

extension Chat {
    // `-sample <kind>` opens a made-up host, in debug builds only. The UI tests and shots never need a real one.
    static func launch() -> Chat {
        #if DEBUG
        if let kind = UserDefaults.standard.string(forKey: "sample").flatMap(SampleHost.Kind.init) { return SampleHost.chat(kind) }
        #endif
        return Chat()
    }
}

extension Identity {
    // What goes into authorized_keys on the machine.
    static func line() async throws -> String {
        #if DEBUG
        if UserDefaults.standard.string(forKey: "sample") != nil { return only + "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAISampleSampleSampleSampleSampleSampleSample mallee-iphone" }
        #endif
        return authorizedKey(try await key().publicKey)
    }
}

#if DEBUG
// Made-up data that follows the wire contract. It answers over the same decoder a real host goes through.
@MainActor final class SampleHost: ChatTransport {
    enum Kind: String { case home, trouble, old, asks, changing, first, lively, approval, many, growing, openkey }

    static func chat(_ kind: Kind) -> Chat {
        let suite = "sample"
        let defaults = UserDefaults(suiteName: suite) ?? .standard
        defaults.removePersistentDomain(forName: suite)
        let machine = Machine(host: "macbook.example", user: "jo", fingerprint: "SHA256:sample")
        if kind != .first { defaults.set(try? JSONEncoder().encode(machine), forKey: "machine") }
        return Chat(defaults: defaults) { SampleHost(kind) }
    }

    private struct Call: Decodable {
        struct Parameters: Decodable {
            var thread: String?
            var text: String?
        }
        let id: Int
        let method: String
        let params: Parameters
    }

    private struct Talk {
        var turns: [String]
        var state: String
    }

    private let kind: Kind
    private let lines = AsyncStream<String>.makeStream()
    private let now = Int(Date.now.timeIntervalSince1970)
    private var open: String?
    private var answered = Set<String>()
    private var planned = 1
    private var settled = false

    init(_ kind: Kind) { self.kind = kind }

    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws {
        if machine.host == "locked.example" { throw ConnectionError.unauthorized }
        if machine.fingerprint == nil { throw ConnectionError.verify("SHA256:z53rvefBJA/Li0ZG9wFS4bmz3usohJpguqln0KQTGkM") }
        emit(kind == .old ? #"{"connect":1,"koala":1,"sessions":true}"#
                          : #"{"connect":1,"koala":1,"sessions":true,"only_mallee":\#(kind != .openkey),"home":1,"host":"MacBook"}"#)
        emit(#"{"event":"opened"}"#)
        emit(#"{"event":"agents","agents":\#(Self.agents)}"#)
        emit(#"{"event":"koalas","koalas":[{"target":{"pane":"%1","pid":11,"agent":"claude","conv":"k1"},"model":"opus","effort":"high","title":"Plan the release","doing":"Reading the notes","busy":false,"waiting":false,"current":false}]}"#)
        for await line in lines.stream { try receive(Data(line.utf8)) }
        throw ConnectionError.closed
    }

    func send(_ bytes: Data) async throws {
        let call = try JSONDecoder().decode(Call.self, from: bytes)
        switch call.method {
        case "watch":
            done(call)
            emit(home)
            if kind == .lively { stir() }
        case "open":
            guard let id = call.params.thread, let talk = talk(id) else {
                emit(#"{"id":\#(call.id),"error":"That thread is no longer on this machine.","code":"gone"}"#)
                return
            }
            done(call)
            open = id
            show(talk)
            if kind == .changing || kind == .growing { change() }
        case "select":
            done(call)
            emit(#"{"event":"reset","count":1}"#)
            emit(#"{"event":"turn","turn":\#(turn(1, "asked", #""Plan the release.""#))}"#)
            emit(#"{"event":"state","agent":"claude","model":"opus","effort":"high","pane":"%1","conv":"k1","busy":false,"stopping":false,"interrupted":false,"starting":false,"sign_in":false,"writing":"","doing":"","target":{"pane":"%1","pid":11,"agent":"claude","conv":"k1"}}"#)
        case "say":
            guard let id = open, let talk = talk(id), let text = call.params.text,
                  let json = String(data: try JSONEncoder().encode(text), encoding: .utf8) else { return }
            emit(#"{"id":\#(call.id),"result":{"through":\#(talk.turns.count)}}"#)
            emit(#"{"event":"turn","turn":\#(turn(talk.turns.count + 1, "asked", json))}"#)
        case "places":
            emit(#"{"id":\#(call.id),"result":{"machines":[{"name":"MacBook","state":"ok","projects":[{"id":"p1","name":"mallee","worktrees":[{"name":"arusha","branch":"factory"}]},{"id":"p2","name":"shop","worktrees":[]}],"agents":\#(Self.agents)},{"name":"box","state":"offline","projects":[],"agents":[]}]}}"#)
        case "plan" where kind == .approval: emit(#"{"id":\#(call.id),"result":\#(Self.prose)}"#)
        case "plan": emit(#"{"id":\#(call.id),"result":\#(planned == 1 ? Self.plan : Self.plan.replacing("\"v1\"", with: "\"v2\"").replacing("beside the note", with: "in its folder"))}"#)
        case "plan-comment" where kind == .changing:
            done(call)
            emit(#"{"event":"send_failed","thread":"\#(open ?? "")","error":"Its agent did not start."}"#)
        case "plan-start" where kind == .changing && planned == 1:
            planned = 2
            emit(#"{"id":\#(call.id),"error":"The plan changed.","code":"changed"}"#)
        case "review":
            // Its finding is settled between the first look and the next.
            emit(#"{"id":\#(call.id),"result":\#(settled ? Self.review.replacing(#""state":"open""#, with: #""state":"resolved""#) : Self.review)}"#)
        case "fix" where kind == .changing:
            settled = true
            emit(#"{"id":\#(call.id),"error":"The review changed. Look at it again first. Nothing was sent.","code":"changed"}"#)
        case "start": emit(#"{"id":\#(call.id),"result":{"thread":"core"}}"#)
        case "answer":
            guard let id = open else { return }
            if kind == .changing {
                emit(#"{"id":\#(call.id),"error":"The question changed. Nothing was sent.","code":"changed"}"#)
                return
            }
            answered.insert(id)
            done(call)
            if let talk = talk(id) { emit(talk.state) }
        default: done(call)
        }
    }

    private var home: String { #"{"event":"home","host":"MacBook","machines":\#(machines),"threads":[\#(threads.joined(separator: ","))]}"# }

    // A host where something changes all the time.
    private func stir() {
        Task {
            for n in 1... {
                try? await Task.sleep(for: .milliseconds(500))
                let words = String(repeating: "more ", count: n % 9)
                emit(home.replacing("304 of 421 tests", with: "\(n) of 421 tests, and \(words)"))
                if open == "core", n % 8 == 0 { emit(#"{"event":"turn","turn":\#(turn(60 + n, "asked", #""Go on with step \#(30 + n / 8).""#))}"#) }
                if let open, let talk = talk(open) { emit(talk.state.replacing(#""doing":"""#, with: #""doing":"Step \#(n) \#(words)""#)) }
            }
        }
    }

    // The question a UI test asks for is replaced while its sheet is open.
    private func change() {
        Task {
            try? await Task.sleep(for: .seconds(4))
            if kind == .growing {
                // The same request, now with all of its command.
                let command = (1...60).map { "echo step \($0)" }.joined(separator: "\\n")
                return emit(state("gate2", agent: "claude", title: "Relay security pass", machine: "box", more: Self.grown.replacing("COMMAND", with: command).replacing("WHOLE", with: "true")))
            }
            emit(state("gate2", agent: "claude", title: "Relay security pass", machine: "box", more: ask(#""text":"Delete the relay folder?","command":"rm -rf relay","request":"r2","once":1,"deny":2"#, options: #""Yes","No""#)))
        }
    }

    private func ask(_ fields: String, options: String, kind: String = "permission") -> String {
        #","asks":{"options":[\#(options)],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null,"kind":"\#(kind)","whole":true,"machine":"box","asked_by":{"name":"relay-tests","agent":"codex"},"cwd":"~/src/mallee.relay-tests",\#(fields)}"#
    }

    // claude's own box, which says the command among its other words.
    private static let grown = #","asks":{"options":["Yes","No"],"notes":[],"multi":false,"ticked":[],"tabs":[],"tab":0,"custom":true,"write_in":null,"kind":"permission","whole":WHOLE,"machine":"box","asked_by":{"name":"relay-tests","agent":"claude"},"cwd":"~/src/mallee.relay-tests","text":"Bash command\n Count the steps\n\n echo step 1\n\n Do you want to proceed?","command":"COMMAND","request":"r1","once":1,"deny":2}"#

    private func relay(_ id: String, _ more: String) -> Talk {
        Talk(turns: [turn(1, "asked", #""Check the relay on box, then update the docs.""#),
                     turn(2, "said", #""The threat model is done and the new tests are written. I need to run them on box before I touch the docs.""#)],
             state: state(id, agent: "claude", title: "Relay security pass", machine: "box", busy: answered.contains(id), more: answered.contains(id) ? "" : more))
    }

    private func emit(_ line: String) { lines.continuation.yield(line) }
    private func done(_ call: Call) { emit(#"{"id":\#(call.id),"result":true}"#) }

    private func show(_ talk: Talk) {
        emit(#"{"event":"reset","count":\#(talk.turns.count)}"#)
        for turn in talk.turns { emit(#"{"event":"turn","turn":\#(turn)}"#) }
        emit(talk.state)
    }

    private func turn(_ n: Int, _ kind: String, _ text: String, more: String = "") -> String {
        #"{"n":\#(n),"kind":"\#(kind)","text":\#(text),"status":"\#(kind == "tool" ? "ok" : "")","at":"","note":""\#(more)}"#
    }

    private func tool(_ n: Int, _ name: String, _ text: String) -> String {
        turn(n, "tool", "\"\(text)\"", more: #","name":"\#(name)""#)
    }

    private func state(_ id: String, agent: String, title: String, machine: String, worktree: String = "", busy: Bool = false, more: String = "") -> String {
        #"{"event":"state","agent":"\#(agent)","model":"","effort":"high","pane":"%7","conv":"\#(id)","busy":\#(busy),"stopping":false,"interrupted":false,"starting":false,"sign_in":false,"writing":"","doing":"","pending":null,"unconfirmed":false,"thread":"\#(id)","title":"\#(title)","machine":"\#(machine)","project":"mallee","worktree":"\#(worktree)","target":{"pane":"%7","pid":77,"agent":"\#(agent)","conv":"\#(id)","machine":"\#(machine)"}\#(more)}"#
    }

    private var core: String {
        state("core", agent: "claude", title: "Build the factory core", machine: "MacBook", worktree: "arusha", busy: true, more: #","since":\#(now - 370),"cwd":"~/src/mallee.arusha","files":[{"path":"src/factory.rs","added":142,"removed":0}],"helpers":[{"thread":"types","parent":"core","machine":"MacBook","agent":"codex","name":"factory-types","state":"working","doing":"Writing the step and gate types"},{"thread":"gate","parent":"core","machine":"MacBook","agent":"agy","name":"factory-review","state":"asks","asks":"Should a failed gate stop the run?"}]"#)
    }

    private func talk(_ id: String) -> Talk? {
        switch id {
        case "core" where kind == .lively:
            Talk(turns: (1...30).flatMap { [turn($0 * 2 - 1, "asked", #""Go on with step \#($0).""#), turn($0 * 2, "said", #""Step \#($0) is done, and its tests pass. \#(String(repeating: "The types are in `factory.rs`. ", count: $0 % 7))""#)] }, state: core)
        case "core":
            Talk(turns: [
                turn(1, "asked", #""Read the workflow file, check it, and show me every step before anything runs.""#),
                tool(2, "Read", "Read factory.toml"), tool(3, "Read", "Read workflow.rs"), tool(4, "Read", "Read gate.rs"),
                tool(5, "Read", "Read lib.rs"), tool(6, "Write", "Wrote factory.rs"),
                turn(7, "said", #""I’m writing the types first in `factory.rs`, so the phone, the Mac app and the terminal all read the same thing.\n\nA run now stops and asks you if a change touches its own checks.""#)
            ], state: core)
        case "gate2" where kind == .growing:
            relay(id, Self.grown.replacing("COMMAND", with: "echo step 1").replacing("WHOLE", with: "false"))
        case "gate", "gate2":
            relay(id, ask(#""text":"Run the relay tests on box?","command":"cargo test --locked --test relay","request":"r1","once":1,"deny":3"#,
                          options: #""Yes","Yes, and don’t ask again for cargo test","No""#))
        case "platform":
            relay(id, ask(#""text":"Which platform comes first?","request":"r3""#, options: #""iPhone","Android""#, kind: "question"))
        case "long":
            relay(id, ask(#""text":"Run this script?","command":"\#((1...40).map { "echo step \($0)" }.joined(separator: "\\n"))\nrm -rf ./build \u202e# txt.sj","request":"r4","once":1,"deny":2"#, options: #""Yes","No""#))
        case "wide":
            relay(id, ask(#""text":"Check every part?","command":"\#((1...90).map { "cargo test part_\($0) && " }.joined())echo the end","request":"r6","once":1,"deny":2"#, options: #""Yes","No""#))
        case "edit":
            relay(id, ask(#""text":"Edit src/relay.rs?","request":"r7","deny":3"#, options: #""Yes","Yes, allow all edits this session","No""#))
        case "cut":
            relay(id, ask(#""text":"Run a long command?","command":"python3 -c 'import os…","request":"r5","once":1,"deny":2"#, options: #""Yes","No""#)
                .replacing(#""whole":true"#, with: #""whole":false"#))
        case "types":
            Talk(turns: [turn(1, "asked", #""Write the step and gate types.""#), turn(2, "said", #""Two of the four types are in.""#)],
                 state: state(id, agent: "codex", title: "factory-types", machine: "MacBook", worktree: "arusha", busy: true))
        case "atomic":
            Talk(turns: [turn(1, "asked", #""A crash in the middle of a save must never leave half a note.""#), turn(2, "said", #""The plan is ready, and so is the change.""#)],
                 state: state(id, agent: "codex", title: "Make saving atomic", machine: "box",
                              more: #","plan":true,"review":true,"files":[{"path":"src/store.rs","added":38,"removed":9},{"path":"src/note.rs","added":40,"removed":3},{"path":"tests/save.rs","added":18,"removed":0}]"#))
        case "prose":
            Talk(turns: [turn(1, "asked", #""How do we keep the notes safe?""#), turn(2, "said", #""Here is my plan.""#)],
                 state: state(id, agent: "claude", title: "Keep the notes safe", machine: "MacBook", more: #","plan":true"#
                              + ask(#""text":"Would you like to proceed?","request":"p1","plan":true"#, options: #""Yes, auto-accept edits","Yes, manually approve edits","Tell Claude what to change""#, kind: "question")))
        case "keys":
            Talk(turns: [], state: state(id, agent: "agy", title: "Rotate relay keys", machine: "box", busy: true, more: #","since":\#(now - 370),"transcript":false"#))
        case "notes", "relay":
            Talk(turns: [turn(1, "asked", #""Where are we?""#), turn(2, "said", #""Everything is in and all tests pass.""#)],
                 state: state(id, agent: "claude", title: "Match comments to plans", machine: "fedora"))
        default: nil
        }
    }

    private var machines: String {
        kind == .trouble
            ? #"[{"name":"MacBook","state":"ok","said":""},{"name":"box","state":"offline","said":"It did not answer in 5 seconds.","more":12},{"name":"fedora","state":"old","said":""}]"#
            : #"[{"name":"MacBook","state":"ok","said":""},{"name":"box","state":"ok","said":""},{"name":"fedora","state":"ok","said":""}]"#
    }

    private func row(_ id: String, _ agent: String, _ machine: String, _ state: String, _ title: String, ago: Int, _ more: String = "") -> String {
        #"{"thread":"\#(id)","machine":"\#(machine)","project":"mallee","worktree":"","agent":"\#(agent)","title":"\#(title)","state":"\#(state)","since":\#(now - ago),"active":\#(now - ago)\#(more)}"#
    }

    private var threads: [String] {
        if kind == .approval { return [row("prose", "claude", "MacBook", "asks", "Keep the notes safe", ago: 60, #","asks":"Would you like to proceed?""#)] }
        if kind == .changing || kind == .growing { return [row("gate2", "claude", "box", "asks", "Relay security pass", ago: 60, #","asks":"Run the relay tests on box?""#), row("atomic", "codex", "box", "idle", "Make saving atomic", ago: 371)] }
        if kind == .asks {
            return [("gate", "Run the relay tests on box?"), ("long", "Run this script?"), ("wide", "Check every part?"), ("cut", "Run a long command?"), ("edit", "Edit src/relay.rs?")].map {
                row($0.0, "claude", "box", "asks", "Relay security pass", ago: 60, #","asks":"\#($0.1)""#)
            }
        }
        return (kind == .many ? (1...50).map { row("old\($0)", "codex", "box", "idle", "Old thread \($0)", ago: 200_000 + $0 * 600) } : []) + [
            #"{"thread":"gate","parent":"core","machine":"MacBook","project":"mallee","worktree":"arusha","agent":"agy","name":"factory-review","title":"","state":"asks","asks":"Should a failed gate stop the run?","since":\#(now - 60),"active":\#(now - 60)}"#,
            row("platform", "codex", "box", "asks", "Start the phone app", ago: 120, #","asks":"Which platform comes first?""#),
            row("core", "claude", "MacBook", "working", "Build the factory core", ago: 370, #","helpers":2"#),
            row("atomic", "codex", "box", "working", "Make saving atomic", ago: 371, #","doing":"304 of 421 tests""#),
            row("notes", "claude", "fedora", "unread", "Match comments to plans", ago: 490, #","doing":"all tests pass""#),
            row("relay", "claude", "MacBook", "idle", "Relay plan review", ago: 3700, #","koala":true"#),
            row("keys", "agy", "box", "idle", "Rotate relay keys", ago: 180_000)
        ]
    }

    private static let plan = ##"{"version":"v1","agent":"codex","started":false,"title":"Make saving atomic","markdown":"# Make saving atomic\n\nA crash in the middle of a save must never leave half a note.\n\n### Steps\n\n1. Write the new text to a temp file beside the note\n2. Sync it, then rename it over the old one\n3. Add a test that stops the writer between the two\n4. Run the save tests on box\n\n### Left out\n\nWindows. Renaming over an open file fails there.","steps":[{"n":1,"line":"1. Write the new text to a temp file beside the note","text":"Write the new text to a temp file beside the note"},{"n":2,"line":"2. Sync it, then rename it over the old one","text":"Sync it, then rename it over the old one"},{"n":3,"line":"3. Add a test that stops the writer between the two","text":"Add a test that stops the writer between the two"},{"n":4,"line":"4. Run the save tests on box","text":"Run the save tests on box"}]}"##

    private static let prose = ##"{"version":"p1","agent":"claude","started":false,"title":"Keep the notes safe","markdown":"# Keep the notes safe\n\nWrite each note to a **temp file** first.\n\n## Then\n\nRename it over the old one.\n","steps":[]}"##

    private static let review = ##"{"added":96,"removed":12,"files":3,"cut":false,"stops":[{"title":"Write beside the note, then rename","why":"A crash halfway leaves the old note or the new one, never half of one.","file":"src/store.rs","added":38,"removed":9,"rows":[{"kind":"same","old":212,"new":212,"text":"pub fn save_note(&self, note: &Note) {"},{"kind":"del","old":213,"text":"  fs::write(&path, note.body())?;"},{"kind":"add","new":213,"text":"  let tmp = path.with_extension(\"tmp\");"},{"kind":"add","new":214,"text":"  let mut f = File::create(&tmp)?;"},{"kind":"add","new":215,"text":"  f.write_all(note.body())?;"},{"kind":"add","new":216,"text":"  f.sync_all()?;"},{"kind":"add","new":217,"text":"  fs::rename(&tmp, &path)?;"},{"kind":"same","old":214,"new":218,"text":"  Ok(())"}],"findings":[{"id":"f1","by":"review-50","agent":"claude","severity":"Major","text":"A failed rename leaves the temp file behind.","line":217,"state":"open"}]},{"title":"Read the note back","why":"","file":"src/note.rs","added":40,"removed":3,"rows":[{"kind":"add","new":9,"text":"let body = fs::read_to_string(path)?;"}],"findings":[]},{"title":"Stop the writer halfway","why":"The test that fails without the rename.","file":"tests/save.rs","added":18,"removed":0,"rows":[{"kind":"add","new":1,"text":"#[test]"}],"findings":[]}]}"##

    private static let agents = #"[{"name":"claude","installed":true,"models":[{"id":"opus","label":"Opus"}],"efforts":["medium","high"]},{"name":"codex","installed":true,"models":[{"id":"astra","label":"Astra"}],"efforts":["medium","high"]},{"name":"agy","installed":true,"models":[],"efforts":[]},{"name":"grok","installed":false,"models":[],"efforts":[]}]"#
}
#endif
