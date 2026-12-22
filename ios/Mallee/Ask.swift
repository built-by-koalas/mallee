import SwiftUI

extension Question: Identifiable {
    // One appearance of a question. The agent can ask the same words again.
    var id: String { (request ?? "") + text }

    struct Asker: Codable, Hashable {
        let name: String
        let agent: String
    }

    enum Buttons: Equatable {
        case elsewhere(deny: Int?)                      // nothing here can approve it safely, but refusing always is
        case run(once: Int, deny: Int, others: [Int])   // the host knows which option means just this once
        case options([Int])                             // the agent's own words
    }

    // One-based options, as the agent numbers them. What is not known never becomes a button that approves.
    var buttons: Buttons {
        let permission = kind == "permission"
        let numbers = options.indices.map { $0 + 1 }
        guard request?.isEmpty == false, whole != false, !permission || whole == true else {
            let known = permission && request?.isEmpty == false && !multi && tabs.isEmpty
            return .elsewhere(deny: deny.flatMap { known && numbers.contains($0) && $0 != once && $0 != write_in ? $0 : nil })
        }
        if permission, command?.isEmpty == false, let once, let deny, once != deny, once != write_in,
           numbers.contains(once), numbers.contains(deny), !multi, tabs.isEmpty {
            return .run(once: once, deny: deny, others: numbers.filter { ![once, deny, write_in].contains($0) })
        }
        let shown = numbers.filter { $0 != write_in }
        return shown.isEmpty && !custom ? .elsewhere(deny: nil) : .options(shown)
    }

    // An agent's box says the command among its other words. It is drawn on its own, so here its rows are left out:
    // the last row that stays is the title, the rest goes under it. Not found whole, the text stays as it is.
    var heading: (title: String, rest: String) {
        func rows(_ text: String) -> [String] {
            text.split(separator: "\n", omittingEmptySubsequences: false).map { String($0).trimming(" ") }
        }
        var all = rows(text)
        let run = rows(command ?? "")
        guard run.contains(where: { !$0.isEmpty }), all.count > run.count,
              let at = (0...all.count - run.count).last(where: { Array(all[$0..<$0 + run.count]) == run }) else { return (text, "") }
        all.removeSubrange(at..<at + run.count)
        all.removeAll(where: \.isEmpty)
        guard let title = all.popLast() else { return (text, "") }
        return (title, all.joined(separator: "\n"))
    }
}

private extension String {
    // Only plain spaces. Anything else at an end is part of what the agent wrote.
    func trimming(_ space: Character) -> String {
        String(drop { $0 == space }.reversed().drop { $0 == space }.reversed())
    }
}

// Agents' words as they are. Characters that hide, reorder or pass for a plain space are spelled out.
enum Plain {
    static func parts(_ text: String) -> [(text: String, hidden: Bool)] {
        var parts: [(text: String, hidden: Bool)] = []
        for scalar in text.unicodeScalars {
            let hidden = isHidden(scalar)
            let piece = hidden ? "<U+" + String(format: "%04X", scalar.value) + ">" : String(scalar)
            if parts.last?.hidden == hidden { parts[parts.count - 1].text += piece } else { parts.append((piece, hidden)) }
        }
        return parts
    }

    static func string(_ text: String) -> String { parts(text).map(\.text).joined() }

    static func shown(_ text: String) -> AttributedString {
        var result = AttributedString()
        // Right-to-left letters would move the words around them. Keep the order the machine reads.
        let ordered = text.unicodeScalars.contains(where: isRightToLeft)
        for part in parts(text) {
            var piece = AttributedString(ordered ? part.text.split(separator: "\n", omittingEmptySubsequences: false)
                .map { "\u{202D}\($0)\u{202C}" }.joined(separator: "\n") : part.text)
            if part.hidden {
                piece.swiftUI.foregroundColor = .amber
                piece.swiftUI.backgroundColor = .amberSoft
            }
            result.append(piece)
        }
        return result
    }

    private static func isHidden(_ scalar: Unicode.Scalar) -> Bool {
        if scalar == "\n" || scalar == " " { return false }
        let known = scalar.properties
        if known.isDefaultIgnorableCodePoint || scalar.value == 0x2800 { return true }
        return switch known.generalCategory {
        case .control, .format, .lineSeparator, .paragraphSeparator, .spaceSeparator, .privateUse, .unassigned, .surrogate: true
        default: false
        }
    }

    static func isRightToLeft(_ scalar: Unicode.Scalar) -> Bool {
        switch scalar.value {
        case 0x590...0x8FF, 0xFB1D...0xFDFF, 0xFE70...0xFEFF, 0x10800...0x10FFF, 0x1E800...0x1EFFF: true
        default: false
        }
    }
}

struct AskSheet: View {
    @Bindable var chat: Chat
    @Binding private var seen: String?
    @State private var question: Question
    @State private var sent = false
    @State private var ready = false
    // The very question whose whole command has been on screen to its end, and where that end and the screen's edge are.
    // The same request can come again with more of its command.
    @State private var read: Question?
    @State private var commandEnd: CGFloat = 0
    @State private var edge: CGFloat = 0
    @State private var writing = false
    @State private var proposed: [Int] = []
    @State private var bodyHeight: CGFloat = 300
    @State private var footHeight: CGFloat = 120
    @FocusState private var typing: Bool
    @Environment(\.dismiss) private var dismiss
    @Environment(\.dynamicTypeSize) private var type

    init(chat: Chat, question: Question, seen: Binding<String?>) {
        self.chat = chat
        _seen = seen
        _question = State(initialValue: question)
    }

    private var changed: Bool { !sent && chat.session?.asks != question }
    private var machine: String { question.machine ?? chat.session?.machine ?? chat.machine?.host ?? "the machine" }

    var body: some View {
        VStack(spacing: 0) {
            words
            foot.padding(.horizontal, 18).padding(.vertical, 10).frame(maxWidth: .infinity)
                .dynamicTypeSize(...DynamicTypeSize.accessibility2)
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { footHeight = $0 }
        }
        .foregroundStyle(Color.ink)
        .presentationDetents([.height(bodyHeight + footHeight), .large])
        .presentationDragIndicator(.visible).presentationCornerRadius(28).presentationBackground(Color.page)
        // The sheet can come up under a finger that was about to tap something else.
        .task(id: question) {
            seen = question.id
            ready = false
            try? await Task.sleep(for: .milliseconds(600))
            if !Task.isCancelled { ready = true }
        }
        .onChange(of: ready && commandEnd > 0 && edge >= commandEnd) { _, reached in
            guard reached, question.whole == true else { return }
            read = question
        }
        // With the link gone nothing can be answered. A question still open comes back with the thread.
        .onChange(of: chat.connected) { if !chat.connected { dismiss() } }
        .onChange(of: chat.answering) {
            guard sent, !chat.answering else { return }
            sent = false
            if chat.notice == nil { dismiss() }
        }
        .alert("Send this answer?", isPresented: Binding(get: { !proposed.isEmpty }, set: { if !$0 { proposed = [] } }), presenting: proposed) { choices in
            Button("Cancel", role: .cancel) {}
            Button("Send answer") { answer(choices) }
        } message: { choices in
            Text(([question.text] + choices.map(option)).map(Plain.string).joined(separator: "\n\n"))
        }
    }

    private var words: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 0) { content }
                .padding(.horizontal, 18).padding(.top, 26).padding(.bottom, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .coordinateSpace(.named("words"))
                .onGeometryChange(for: CGFloat.self) { $0.size.height } action: { bodyHeight = $0 }
        }
        .id(question)
        .scrollBounceBehavior(.basedOnSize)
        .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y + $0.containerSize.height - $0.contentInsets.bottom } action: { edge = $1 }
    }

    @ViewBuilder private var content: some View {
        let permission = question.kind == "permission"
        Label(permission ? "Needs your OK" : "Needs your answer", systemImage: permission ? "shield" : "questionmark.circle")
            .sized(14, .semibold).foregroundStyle(Color.amber)
        if !question.tabs.isEmpty {
            Text(question.tabs.indices.contains(question.tab) ? question.tabs[question.tab].name : "Review")
                .sized(13).foregroundStyle(Color.second).padding(.top, 6)
        }
        let heading = question.heading
        VStack(alignment: .leading, spacing: 4) {
            Text(Plain.shown(heading.title)).sized(21, .bold).accessibilityAddTraits(.isHeader)
            if !heading.rest.isEmpty { Text(Plain.shown(heading.rest)).sized(15).foregroundStyle(Color.second) }
        }
        .fixedSize(horizontal: false, vertical: true).padding(.top, 8).padding(.bottom, 12)
        if let command = question.command {
            let lines = command.split(separator: "\n", omittingEmptySubsequences: false).count
            VStack(alignment: .leading, spacing: 8) {
                if lines > 1 { Text("\(lines) lines").sized(13, .semibold).foregroundStyle(Color.second) }
                Text(Plain.shown(command)).sized(14, .medium, .monospaced).lineSpacing(3)
                    .fixedSize(horizontal: false, vertical: true)
                    .accessibilityLabel("Command: \(Plain.string(command))").accessibilityIdentifier("command")
            }
            .padding(.horizontal, 14).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
            .background(Color.soft, in: .rect(cornerRadius: 14))
            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named("words")).maxY } action: { commandEnd = $0 }
            .padding(.bottom, 12)
        }
        if question.kind == "permission", question.whole == true, question.command == nil {
            Text("The change itself isn’t shown here.").sized(15).foregroundStyle(Color.second)
                .fixedSize(horizontal: false, vertical: true).padding(.bottom, 12)
        }
        if let asker = question.asked_by { fact("Asked by", asker.name.isEmpty ? asker.agent : asker.name, logo: asker.agent) }
        fact("Runs on", machine)
        if let folder = question.cwd, !folder.isEmpty { fact("In", folder) }
        if !changed, case .options(let numbers) = question.buttons { choices(numbers).padding(.top, 14) }
        if !changed, case .run(_, _, let others) = question.buttons, !others.isEmpty {
            Text("Other answers").sized(13, .semibold).foregroundStyle(Color.second).padding(.top, 14).accessibilityAddTraits(.isHeader)
            choices(others).padding(.top, 6)
        }
    }

    private func fact(_ name: String, _ value: String, logo: String? = nil) -> some View {
        let large = type.isAccessibilitySize
        let layout = large ? AnyLayout(VStackLayout(alignment: .leading, spacing: 2)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline))
        return layout {
            Text(name).foregroundStyle(Color.second)
            if !large { Spacer(minLength: 16) }
            HStack(spacing: 6) {
                if let logo { AgentLogo(logo, size: 16) }
                Text(Plain.shown(value)).fontWeight(.medium).multilineTextAlignment(large ? .leading : .trailing)
            }
        }
        .sized(14).padding(.vertical, 4).accessibilityElement(children: .combine)
    }

    private func option(_ n: Int) -> String {
        let note = question.notes.indices.contains(n - 1) ? question.notes[n - 1] : ""
        return question.options[n - 1] + (note.isEmpty ? "" : "\n" + note)
    }

    private func choices(_ numbers: [Int]) -> some View {
        VStack(spacing: 8) {
            ForEach(numbers, id: \.self) { n in
                let checked = question.multi && chat.selected.contains(n)
                Button {
                    if question.multi { if checked { chat.selected.remove(n) } else { chat.selected.insert(n) } }
                    // An option of a permission can allow more than this once, in any wording. Read it back first.
                    else if question.kind == "question" { answer([n]) }
                    else { proposed = [n] }
                } label: {
                    HStack(spacing: 10) {
                        if question.multi { Image(systemName: checked ? "checkmark.square.fill" : "square").accessibilityHidden(true) }
                        VStack(alignment: .leading, spacing: 2) {
                            Text(Plain.shown(question.options[n - 1])).sized(16, .medium)
                            if question.notes.indices.contains(n - 1), !question.notes[n - 1].isEmpty {
                                Text(Plain.shown(question.notes[n - 1])).sized(13).foregroundStyle(Color.second)
                            }
                        }
                        Spacer(minLength: 0)
                    }
                    .multilineTextAlignment(.leading).fixedSize(horizontal: false, vertical: true)
                    .padding(.horizontal, 16).padding(.vertical, 12).frame(maxWidth: .infinity, minHeight: 48)
                    .background(checked ? Color.leafSoft : .soft, in: .rect(cornerRadius: 18)).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(!open || !finished).accessibilityAddTraits(checked ? .isSelected : [])
            }
        }
    }

    private var elsewhere: Bool { if case .elsewhere = question.buttons { true } else { false } }
    private var live: Bool { !sent && !changed && chat.canSend }
    private var open: Bool { ready && live }
    // Nothing approves a command whose end has not been on screen.
    private var finished: Bool { question.command == nil || read == question }

    @ViewBuilder private var foot: some View {
        VStack(spacing: 10) {
            if changed {
                Text(chat.session?.asks == nil ? "This question is gone. Nothing was sent." : "This question changed. Nothing was sent.")
                    .sized(15, .semibold).foregroundStyle(Color.amber).accessibilityAddTraits(.updatesFrequently)
                if let next = chat.session?.asks {
                    WideButton("Show the new question", main: true) { show(next) }
                } else { WideButton("Close") { dismiss() } }
            } else {
                if let notice = chat.notice { Text(notice).sized(14).foregroundStyle(Color.amber) }
                if !finished && ready && !elsewhere {
                    Text("Scroll to the end of the command to run it.").sized(14, .medium).foregroundStyle(Color.amber)
                }
                switch question.buttons {
                case .elsewhere(let deny):
                    VStack(spacing: 2) {
                        Text("Answer this on \(machine)").sized(15, .medium)
                        Text("The whole request is shown there.").sized(14).foregroundStyle(Color.second)
                    }
                    if let deny { WideButton("Don’t run") { answer([deny]) }.disabled(!live) }
                case .run(let once, let deny, _):
                    let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
                    layout {
                        WideButton("Don’t run") { answer([deny]) }.disabled(!live)
                        WideButton("Run once", main: true) { answer([once]) }.disabled(!open || !finished)
                            .accessibilityHint(finished ? "" : "Scroll to the end of the command first")
                    }
                    other
                case .options:
                    if question.multi {
                        WideButton("Send choices", main: true) { proposed = chat.selected.sorted() }.disabled(!open || !finished || chat.selected.isEmpty)
                    }
                    other
                }
            }
        }
        .multilineTextAlignment(.center).fixedSize(horizontal: false, vertical: true)
    }

    @ViewBuilder private var other: some View {
        if question.custom {
            if writing {
                HStack(alignment: .bottom, spacing: 8) {
                    TextField("Tell it something else", text: $chat.draft, axis: .vertical).sized(16).lineLimit(1...4).focused($typing)
                        .padding(.vertical, 12).padding(.leading, 16)
                    Button { write() } label: {
                        Image(systemName: "arrow.up").font(.system(size: 17, weight: .semibold)).foregroundStyle(Color.onLeaf)
                            .frame(width: 36, height: 36).background(Color.leaf, in: Circle()).frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain).accessibilityLabel("Send")
                    .disabled(!open || chat.draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }
                .multilineTextAlignment(.leading).padding(.trailing, 4).background(Color.soft, in: .rect(cornerRadius: 24))
            } else {
                Button { writing = true; typing = true } label: {
                    Text("Tell it something else…").sized(14).foregroundStyle(Color.second).frame(minHeight: 44).contentShape(Rectangle())
                }.buttonStyle(.plain)
            }
        }
    }

    private func show(_ next: Question) {
        // Nothing measured for the old one counts for this one.
        ready = false
        read = nil
        commandEnd = 0
        edge = 0
        writing = false
        question = next
    }

    private func answer(_ choices: [Int]) {
        // Refusing is always open. Everything else needs the whole command read.
        var refusal: [Int] = []
        switch question.buttons {
        case .run(_, let deny, _): refusal = [deny]
        case .elsewhere(let deny): refusal = deny.map { [$0] } ?? []
        case .options: break
        }
        guard live, choices == refusal || (ready && finished && !elsewhere), let target = chat.session?.target else { return }
        chat.answer(question, target: target, choices: choices)
        sent = chat.answering
    }

    private func write() {
        guard open else { return }
        chat.write(question)
        sent = chat.answering
    }
}

struct WideButton: View {
    private let title: String
    private let main: Bool
    private let action: () -> Void
    @Environment(\.isEnabled) private var enabled

    init(_ title: String, main: Bool = false, action: @escaping () -> Void) {
        self.title = title
        self.main = main
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            Text(title).sized(16, .semibold).multilineTextAlignment(.center).foregroundStyle(!enabled ? Color.second : main ? .onLeaf : .ink)
                .padding(.horizontal, 16).padding(.vertical, 10).frame(maxWidth: .infinity, minHeight: 50)
                .background(!enabled ? Color.softer : main ? .leaf : .soft, in: .rect(cornerRadius: 25)).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}
