import SwiftUI

struct ConversationView: View {
    @Bindable var chat: Chat
    @State private var atEnd = true

    var body: some View {
        GeometryReader { area in
            ScrollViewReader { proxy in
                let exchanges = chat.transcript.exchanges
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 12) {
                        ForEach(exchanges) { exchange in
                            let current = exchange.id == exchanges.last?.id && chat.pending == nil
                            VStack(alignment: .leading, spacing: 12) {
                                if let prompt = exchange.prompt { bubble(prompt, area.size.width) }
                                if let output = exchange.output { Text(output) }
                                if !exchange.steps.isEmpty || (current && chat.working) {
                                    Steps(exchange: exchange, chat: chat, live: current && chat.working)
                                }
                                ForEach(exchange.replies) { reply in
                                    if reply.kind == "answer" { bubble(reply.text, area.size.width) }
                                    else { Reply(text: reply.text) }
                                }
                            }
                        }
                        if let pending = chat.pending { bubble(pending, area.size.width) }
                        if chat.working && (chat.pending != nil || exchanges.isEmpty) {
                            Steps(exchange: Exchange(id: "sending"), chat: chat, live: true)
                        }
                        if let writing = chat.session?.writing, !writing.isEmpty, chat.working,
                           writing != exchanges.last?.replies.last?.text {
                            koalaText(writing)
                        }
                        if let question = chat.session?.asks {
                            QuestionCard(title: "koala asks", text: question.text, options: question.options,
                                         notes: question.notes, multi: question.multi, selected: $chat.selected,
                                         writeIn: question.write_in, custom: question.custom) { choices in
                                chat.answer(question, choices: choices)
                            }.id(question).disabled(chat.answering)
                        }
                        if chat.session?.sign_in == true {
                            Text("Sign in to Claude in Terminal, then reconnect.").foregroundStyle(.secondary)
                        }
                        if chat.connected && !chat.working { inbox }
                        Color.clear.frame(height: 1).id("bottom")
                    }
                    .textSelection(.enabled)
                    .padding(.horizontal, 16)
                    .padding(.top, 60)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .clipped()
                .scrollDismissesKeyboard(.interactively)
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(atEnd ? .bottom : .top, for: .sizeChanges)
                .defaultScrollAnchor(.top, for: .alignment)
                .onChange(of: chat.transcript.turns.count, initial: true) {
                    if atEnd { proxy.scrollTo("bottom", anchor: .bottom) }
                }
                .onChange(of: area.size.height) {
                    if atEnd { proxy.scrollTo("bottom", anchor: .bottom) }
                }
                .onScrollPhaseChange { _, phase, context in
                    if phase == .interacting { atEnd = false }
                    if phase == .idle {
                        atEnd = context.geometry.contentSize.height - context.geometry.visibleRect.maxY < 60
                    }
                }
                .onChange(of: chat.sending) {
                    if chat.sending != nil {
                        atEnd = true
                        proxy.scrollTo("bottom", anchor: .bottom)
                    }
                }
                .overlay(alignment: .bottom) {
                    if !atEnd || chat.working {
                        Button {
                            atEnd = true
                            withAnimation { proxy.scrollTo("bottom", anchor: .bottom) }
                        } label: {
                            Image(systemName: "arrow.down").font(.subheadline)
                                .frame(width: 36, height: 36).glassEffect(.regular.interactive(), in: .circle)
                                .frame(width: 44, height: 44).contentShape(Circle())
                        }
                        .accessibilityLabel("Latest message").buttonStyle(.plain).padding(.bottom, 6)
                    }
                }
            }
        }
    }

    private func bubble(_ text: String, _ width: CGFloat) -> some View {
        Text(text)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 14).padding(.vertical, 9)
            .background(Color(uiColor: .systemGray6), in: RoundedRectangle(cornerRadius: 20, style: .circular))
            .frame(maxWidth: (width - 32) * 0.78 + 28, alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .accessibilityLabel("You: \(text)")
    }

    @ViewBuilder private var inbox: some View {
        ForEach(chat.worktrees, id: \.name) { tree in
            ForEach(tree.windows.enumerated(), id: \.offset) { _, window in
                if let pane = window.pane, let item = window.inbox, let text = item.question,
                   !chat.answered(pane: pane) {
                    let title = "\(window.label) asks · \(window.machine ?? chat.machine?.host ?? tree.name)"
                    QuestionCard(title: title, text: text, options: item.prompt == nil ? [] : item.options,
                                 notes: item.notes, selected: .constant([]), writeIn: item.write_in) { choices in
                        if let prompt = item.prompt, let n = choices.first {
                            chat.answer(InboxAnswer(worktree: tree.name, pane: pane, prompt: prompt, n: n))
                        }
                    }
                    .id(item.prompt)
                    .disabled(chat.answering || item.prompt == nil)
                }
            }
        }
    }
}

private func koalaText(_ text: String) -> some View {
    Text(text)
        .fixedSize(horizontal: false, vertical: true)
        .accessibilityLabel("koala: \(text)")
}

private struct Reply: View {
    let text: String

    var body: some View {
        // Keep large tool dumps as one text view.
        let lines = text.utf8.count <= 65_536 && text.contains("https://github.com/") ? text.components(separatedBy: "\n") : []
        let pulls = lines.map(PullRequest.init)
        if pulls.contains(where: { $0 != nil }) {
            ForEach(lines.indices, id: \.self) { i in
                if let pull = pulls[i] {
                    if let sentence = pull.sentence { koalaText(sentence) }
                    Link(destination: pull.url) {
                        HStack(spacing: 12) {
                            Text(pull.number).font(.subheadline.bold()).foregroundStyle(Color.green.mix(with: .primary, by: 0.28))
                                .padding(.horizontal, 4).frame(minWidth: 40, minHeight: 40)
                                .background(Color.green.opacity(0.11), in: RoundedRectangle(cornerRadius: 10))
                            VStack(alignment: .leading, spacing: 2) {
                                Text(pull.title)
                                Text(pull.detail).font(.footnote).foregroundStyle(.secondary)
                            }
                            Spacer(minLength: 0)
                            Image(systemName: "chevron.right").font(.footnote.bold()).foregroundStyle(.tertiary)
                        }
                        .padding(.horizontal, 14).padding(.vertical, 12)
                        .background(Color(uiColor: .systemBackground), in: RoundedRectangle(cornerRadius: 16))
                        .overlay(RoundedRectangle(cornerRadius: 16).stroke(.quaternary, lineWidth: 0.5))
                        .shadow(color: .black.opacity(0.04), radius: 5, y: 2)
                    }.buttonStyle(.plain)
                    .accessibilityLabel("koala: Pull request \(pull.number), \(pull.title), \(pull.detail)")
                } else if !lines[i].isEmpty { koalaText(lines[i]) }
            }
        } else {
            koalaText(text)
        }
    }
}

private struct QuestionCard: View {
    let title: String
    let text: String
    let options: [String]
    let notes: [String]
    var multi = false
    @Binding var selected: Set<Int>
    var writeIn: Int?
    var custom = false
    let answer: ([Int]) -> Void
    @State private var proposed: [Int] = []
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.footnote.weight(.semibold)).foregroundStyle(Color.orange.mix(with: .primary, by: 0.32))
            Text(text)
            let vertical = typeSize >= .xxLarge || options.count > 3 || options.contains { $0.count > 10 }
                || notes.contains { !$0.isEmpty } || multi
            let layout = vertical ? AnyLayout(VStackLayout(spacing: 8)) : AnyLayout(HStackLayout(spacing: 8))
            layout {
                ForEach(options.indices, id: \.self) { i in
                    if writeIn != i + 1 {
                        let checked = multi && selected.contains(i + 1)
                        Button {
                            if !multi { proposed = [i + 1] }
                            else if selected.contains(i + 1) { selected.remove(i + 1) }
                            else { selected.insert(i + 1) }
                        } label: {
                            VStack(spacing: 2) {
                                HStack {
                                    if checked { Image(systemName: "checkmark").accessibilityHidden(true) }
                                    Text(options[i])
                                }.font(.subheadline.weight(.medium))
                                if notes.indices.contains(i) && !notes[i].isEmpty {
                                    Text(notes[i]).font(.footnote)
                                }
                            }
                            .fixedSize(horizontal: false, vertical: true)
                            .padding(.vertical, 8).padding(.horizontal, 6)
                            .frame(maxWidth: .infinity, minHeight: 44)
                            .foregroundStyle(checked ? Color(uiColor: .systemBackground) : .primary)
                            .background(checked ? Color.primary : Color(uiColor: .systemBackground),
                                        in: RoundedRectangle(cornerRadius: 22))
                            .overlay(RoundedRectangle(cornerRadius: 22).stroke(.quaternary, lineWidth: 0.5))
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(checked ? .isSelected : [])
                    }
                }
            }
            .padding(.top, 8)
            if multi {
                Button { proposed = selected.sorted() } label: {
                    Text("Submit choices").frame(minHeight: 44).contentShape(Rectangle())
                }.disabled(selected.isEmpty)
            }
            if custom {
                Text(multi ? "Send a typed answer below to include it with your choices." : "Or type your answer below.")
                    .font(.footnote)
            }
            if options.isEmpty { Text("Open this question in Terminal.").font(.footnote) }
        }
        .padding(.horizontal, 14).padding(.vertical, 12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color.orange.opacity(0.1), in: RoundedRectangle(cornerRadius: 18))
        // Agent labels are free text. A lasting approval can be worded in any language.
        .alert("Send this answer?", isPresented: Binding(
            get: { !proposed.isEmpty }, set: { if !$0 { proposed = [] } }
        ), presenting: proposed) { choices in
            Button("Cancel", role: .cancel) {}
            Button("Send answer") { answer(choices) }
        } message: { choices in
            let labels = choices.map { n in
                let note = notes.indices.contains(n - 1) ? notes[n - 1] : ""
                return options[n - 1] + (note.isEmpty ? "" : "\n" + note)
            }
            Text(([title, text] + labels).joined(separator: "\n\n"))
        }
    }
}
