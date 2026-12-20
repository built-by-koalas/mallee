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
                                    else if reply.kind == "question" {
                                        if reply.answer != nil || chat.session?.asks?.text != reply.text {
                                            VStack(alignment: .leading, spacing: 6) {
                                                Text(reply.text).fontWeight(.medium)
                                                ForEach((reply.options ?? []).enumerated(), id: \.offset) { _, option in
                                                    Text("• \(option)").foregroundStyle(.secondary)
                                                }
                                            }
                                        }
                                    }
                                    else { Reply(text: reply.text) }
                                }
                            }
                        }
                        if let pending = chat.pending { bubble(pending, area.size.width) }
                        if chat.working && (chat.pending != nil || exchanges.isEmpty) {
                            Steps(exchange: Exchange(id: "sending"), chat: chat, live: true)
                        }
                        if let writing = chat.session?.writing, !writing.isEmpty, chat.working,
                           exchanges.last?.showsPreview(writing) != true {
                            Reply(text: writing)
                        }
                        if let question = chat.session?.asks, let target = chat.session?.target {
                            QuestionCard(title: question.title, text: question.text, options: question.request == nil ? [] : question.options,
                                         notes: question.notes, multi: question.request != nil && question.multi, selected: $chat.selected,
                                         writeIn: question.write_in, custom: question.request != nil && question.custom) { choices in
                                chat.answer(question, target: target, choices: choices)
                            }.id(question).id(target).disabled(!chat.canSend)
                        }
                        if chat.session?.sign_in == true {
                            Text("Sign in to the agent in Terminal, then reconnect.").foregroundStyle(.secondary)
                        }
                        Color.clear.frame(height: 1).id("bottom")
                    }
                    .textSelection(.enabled)
                    .padding(.horizontal, 16)
                    .padding(.top, 60)
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .overlay {
                    if chat.transcript.replaying && exchanges.isEmpty { ProgressView("Reading conversation…") }
                }
                .clipped()
                .scrollDismissesKeyboard(.interactively)
                .defaultScrollAnchor(.bottom, for: .initialOffset)
                .defaultScrollAnchor(atEnd ? .bottom : .top, for: .sizeChanges)
                .defaultScrollAnchor(.top, for: .alignment)
                // Markdown finishes off the main actor. Its final height can change after replay.
                .onScrollGeometryChange(for: CGFloat.self) { $0.contentSize.height } action: { _, _ in
                    if atEnd { proxy.scrollTo("bottom", anchor: .bottom) }
                }
                .onChange(of: area.size.height) {
                    if atEnd { proxy.scrollTo("bottom", anchor: .bottom) }
                }
                .onScrollPhaseChange { _, phase, context in
                    if phase == .interacting { atEnd = false }
                    if phase == .idle && !atEnd {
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

}

private struct Reply: View {
    let text: String
    @State private var markdown = Markdown()
    @State private var destination: Destination?
    @Environment(\.openURL) private var openURL

    private struct Destination: Identifiable {
        let url: URL
        var id: URL { url }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(markdown.blocks.indices, id: \.self) { i in
                block(markdown.blocks[i])
            }
            if markdown.shortened {
                Text("Long reply shortened. Read the full reply in Terminal.")
                    .font(.footnote).foregroundStyle(.secondary)
            }
        }
        .task(id: text) {
            let parsed = await Markdown.read(text)
            if !Task.isCancelled { markdown = parsed }
        }
        .environment(\.openURL, OpenURLAction { url in
            guard Markdown.webLink(url) else { return .discarded }
            destination = Destination(url: url)
            return .handled
        })
        .sheet(item: $destination) { link in
            NavigationStack {
                ScrollView {
                    Text(verbatim: link.url.absoluteString)
                        .font(.system(.body, design: .monospaced)).textSelection(.enabled).padding()
                }
                .navigationTitle("Open this link?").navigationBarTitleDisplayMode(.inline)
                .toolbar {
                    ToolbarItem(placement: .cancellationAction) { Button("Cancel") { destination = nil } }
                    ToolbarItem(placement: .confirmationAction) {
                        Button("Open") {
                            destination = nil
                            openURL(link.url)
                        }
                    }
                }
            }.presentationDetents([.medium, .large])
        }
    }

    @ViewBuilder private func block(_ block: Markdown.Block) -> some View {
        switch block {
        case .text(let text, let style):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if let marker = style.marker { Text(marker).foregroundStyle(.secondary) }
                Text(text)
                    .font(style.heading == 0 ? .body : style.heading == 1 ? .title2.bold() : style.heading == 2 ? .title3.bold() : .headline)
                    .accessibilityAddTraits(style.heading == 0 ? [] : .isHeader)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.leading, CGFloat(min(4, max(0, style.depth - 1))) * 18)
            .padding(.leading, style.quote ? 12 : 0)
            .overlay(alignment: .leading) { if style.quote { Capsule().fill(.tertiary).frame(width: 3) } }
        case .code(let language, let code, let partial):
            CodeBlock(language: language, code: code, partial: partial)
        case .table(let rows):
            ScrollView(.horizontal) {
                Grid(alignment: .leading, horizontalSpacing: 16, verticalSpacing: 8) {
                    ForEach(rows.indices, id: \.self) { i in
                        if i > 0 { Divider().gridCellUnsizedAxes(.horizontal) }
                        GridRow {
                            ForEach(rows[i].indices, id: \.self) { column in
                                Text(rows[i][column])
                                    .font(i == 0 ? .subheadline.bold() : .subheadline)
                                    .accessibilityAddTraits(i == 0 ? .isHeader : [])
                                    .fixedSize(horizontal: false, vertical: true)
                                    .frame(maxWidth: 310, alignment: .leading)
                            }
                        }
                    }
                }.padding(12)
            }
            .scrollBounceBehavior(.basedOnSize)
            .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 12))
        case .rule: Divider()
        case .pull(let pull):
            Button { destination = Destination(url: pull.url) } label: {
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
        }
    }
}

private struct CodeBlock: View {
    let language: String?
    let code: String
    let partial: Bool
    @State private var copied: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(language ?? "Code").foregroundStyle(.secondary).lineLimit(1)
                Spacer()
                if partial {
                    Text("Incomplete code").frame(minHeight: 44)
                } else {
                    Button {
                        UIPasteboard.general.string = code
                        copied = code
                    } label: {
                        Label(copied == code ? "Copied" : "Copy", systemImage: copied == code ? "checkmark" : "doc.on.doc")
                            .frame(minWidth: 44, minHeight: 44)
                    }.accessibilityLabel(copied == code ? "Code copied" : "Copy code")
                }
            }.font(.footnote.weight(.medium)).padding(.horizontal, 12)
            ScrollView(.horizontal) {
                Text(verbatim: code).font(.system(.subheadline, design: .monospaced))
                    .fixedSize().padding(.horizontal, 12).padding(.bottom, 12)
            }.scrollBounceBehavior(.basedOnSize)
        }
        .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 12))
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
