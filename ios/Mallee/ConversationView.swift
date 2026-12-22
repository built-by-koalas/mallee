import SwiftUI

struct ConversationView: View {
    @Bindable var chat: Chat
    let show: (ThreadPage) -> Void
    @State private var atEnd = true
    @State private var from: Exchange.ID? // The first one drawn, while the end is not in view.
    @State private var place = Place()
    @State private var position = ScrollPosition()
    @Environment(\.accessibilityReduceMotion) private var still

    var body: some View {
        GeometryReader { area in
            ScrollViewReader { proxy in
                let exchanges = chat.transcript.exchanges
                // At the end the last 20. Elsewhere a new one takes none away above: that would move what is read.
                let first = exchanges.firstIndex { $0.id == from } ?? max(0, exchanges.count - 20)
                let shown = exchanges[first...]
                ScrollView {
                    // Not lazy: a lazy stack can place its rows forever when one changes while large text is scrolled.
                    // A thread can be long, so its earlier part is drawn only when asked for.
                    VStack(alignment: .leading, spacing: 12) {
                        if chat.session?.transcript == false {
                            Label("Open it on \(chat.session?.machine ?? "its machine")", systemImage: "laptopcomputer")
                                .sized(16).foregroundStyle(Color.second).frame(maxWidth: .infinity).padding(.vertical, 40)
                        }
                        if first > 0 {
                            Button("Show earlier messages") {
                                let top = exchanges[first].id
                                place.kept = (top, (place.tops[top] ?? 0) - place.offset)
                                from = exchanges[max(0, first - 20)].id
                                atEnd = false
                            }
                            .sized(14).foregroundStyle(Color.second).buttonStyle(.plain)
                            .frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
                        }
                        ForEach(shown) { exchange in
                            let current = exchange.id == exchanges.last?.id && (chat.pending == nil || chat.session?.busy == true)
                            VStack(alignment: .leading, spacing: 12) {
                                if let prompt = exchange.prompt { bubble(prompt, area.size.width) }
                                if let output = exchange.output { Text(output) }
                                if !exchange.steps.isEmpty {
                                    Steps(exchange: exchange, chat: chat, now: current ? chat.moment : .past)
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
                            // What was read stays where it was while the earlier ones come above it, their Markdown a moment later.
                            .onGeometryChange(for: CGFloat.self) { $0.frame(in: .named("thread")).minY } action: { top in
                                place.tops[exchange.id] = top
                                if let kept = place.kept, kept.id == exchange.id { position.scrollTo(y: top - kept.y) }
                            }
                        }
                        if let pending = chat.pending {
                            VStack(alignment: .trailing, spacing: 4) {
                                bubble(pending, area.size.width)
                                if chat.hasHome && chat.sending != nil {
                                    Text("Sent, not seen yet").sized(13).foregroundStyle(Color.second)
                                }
                            }
                        }
                        if let writing = chat.session?.writing, !writing.isEmpty, chat.working,
                           exchanges.last?.showsPreview(writing) != true {
                            Reply(text: writing)
                        }
                        if chat.hasHome && !chat.transcript.replaying { ThreadCards(chat: chat, show: show) }
                        if chat.working {
                            WorkingLine(chat: chat,
                                        agent: (chat.session?.agent).flatMap { $0.isEmpty ? nil : $0 } ?? chat.row?.agent ?? "",
                                        koala: chat.hasHome ? chat.row?.koala == true : true)
                        }
                        if !chat.hasHome, let question = chat.session?.asks, let target = chat.session?.target {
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
                    .padding(.horizontal, 20)
                    .padding(.top, 8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .coordinateSpace(.named("thread"))
                }
                .scrollPosition($position)
                .onScrollGeometryChange(for: CGFloat.self) { $0.contentOffset.y } action: { place.offset = $1 }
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
                    if phase == .interacting { atEnd = false; place.kept = nil }
                    if phase == .idle && !atEnd {
                        atEnd = context.geometry.contentSize.height - context.geometry.visibleRect.maxY < 60
                    }
                }
                .onChange(of: atEnd) { from = atEnd ? nil : shown.first?.id }
                .onChange(of: chat.sending) {
                    if chat.sending != nil {
                        atEnd = true
                        place.kept = nil
                        proxy.scrollTo("bottom", anchor: .bottom)
                    }
                }
                .overlay(alignment: .bottom) {
                    if !atEnd {
                        Button {
                            atEnd = true
                            place.kept = nil
                            withAnimation(still ? nil : .default) { proxy.scrollTo("bottom", anchor: .bottom) }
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
        Text(text).sized(16).lineSpacing(3)
            .fixedSize(horizontal: false, vertical: true)
            .padding(.horizontal, 14).padding(.vertical, 10)
            .background(Color.soft, in: UnevenRoundedRectangle(topLeadingRadius: 20, bottomLeadingRadius: 20, bottomTrailingRadius: 6, topTrailingRadius: 20))
            .frame(maxWidth: max(300, width * 0.77), alignment: .trailing)
            .frame(maxWidth: .infinity, alignment: .trailing)
            .accessibilityLabel("You: \(text)")
    }

}

// Where the exchanges stand and the one that keeps its place. Not observed: it changes with every scrolled point.
@MainActor private final class Place {
    var offset: CGFloat = 0
    var tops: [Exchange.ID: CGFloat] = [:]
    var kept: (id: Exchange.ID, y: CGFloat)?
}

// Who works for this thread and what it changed, under the last reply.
private struct ThreadCards: View {
    let chat: Chat
    let show: (ThreadPage) -> Void
    @State private var showsFiles = false
    @Environment(\.dynamicTypeSize) private var type

    private var reviewable: Bool { chat.session?.review == true }

    var body: some View {
        if chat.session?.plan == true {
            Button { show(.plan) } label: {
                HStack(spacing: 10) {
                    Image(systemName: "list.bullet.clipboard").sized(16).frame(minWidth: 20).accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 0) {
                        Text("Plan").sized(15)
                        Text("Read it, comment, start").sized(13).foregroundStyle(Color.second)
                    }
                    Spacer(minLength: 0)
                    Image(systemName: "chevron.right").font(.system(size: 13, weight: .medium)).accessibilityHidden(true)
                }
                .padding(.horizontal, 14).padding(.vertical, 9).frame(minHeight: 44).contentShape(Rectangle())
            }.buttonStyle(.plain).accessibilityElement(children: .combine).card()
        }
        if let helpers = chat.session?.helpers, !helpers.isEmpty {
            VStack(alignment: .leading, spacing: 0) {
                let asking = helpers.count { $0.state == .asks }
                let line = type.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
                line {
                    Text(helpers.count == 1 ? "1 helper" : "\(helpers.count) helpers").sized(15, .semibold).accessibilityAddTraits(.isHeader)
                    if !type.isAccessibilitySize { Spacer() }
                    if asking > 0 {
                        Text(asking == 1 ? "1 needs you" : "\(asking) need you").sized(13, .semibold).foregroundStyle(Color.amber)
                    }
                }.padding(.horizontal, 14).padding(.vertical, 11)
                ForEach(helpers) { helper in
                    Rectangle().fill(Color.line).frame(height: 1)
                    Button { chat.open(helper.thread, from: chat.thread) } label: { row(helper) }
                        .buttonStyle(.plain).disabled(!chat.canNavigate)
                }
            }.card()
        }
        if let files = chat.session?.files, let first = files.first {
            VStack(alignment: .leading, spacing: 0) {
                Button { if reviewable { show(.review) } else { showsFiles.toggle() } } label: {
                    let large = type.isAccessibilitySize
                    let layout = large ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 10))
                    layout {
                        if !large { Image(systemName: "doc.text").sized(16).frame(minWidth: 20).accessibilityHidden(true) }
                        VStack(alignment: .leading, spacing: 0) {
                            Text(files.count == 1 ? first.name : files.map(\.name).joined(separator: ", "))
                                .sized(15).lineLimit(type.isAccessibilitySize ? nil : 1)
                            Text(files.count == 1 ? "1 file changed" : "\(files.count) files changed").sized(13).foregroundStyle(Color.second)
                        }
                        if !large { Spacer(minLength: 0) }
                        Changes(files)?.sized(15, .semibold)
                        if !large { Image(systemName: showsFiles ? "chevron.down" : "chevron.right").font(.system(size: 13, weight: .medium)).accessibilityHidden(true) }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 14).padding(.vertical, 9).frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityElement(children: .combine)
                .accessibilityValue(reviewable ? "" : showsFiles ? "Expanded" : "Collapsed")
                .accessibilityHint(reviewable ? "Opens the review" : "")
                if showsFiles {
                    ForEach(files, id: \.self) { file in
                        Rectangle().fill(Color.line).frame(height: 1)
                        let large = type.isAccessibilitySize
                        let line = large ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout())
                        line {
                            Text(file.path).sized(13, .regular, .monospaced)
                            if !large { Spacer(minLength: 8) }
                            Changes([file])?.sized(13, .semibold)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(.horizontal, 14).padding(.vertical, 9).accessibilityElement(children: .combine)
                    }
                }
            }.card()
        }
    }

    private func row(_ helper: AgentThread) -> some View {
        HStack(spacing: 10) {
            AgentLogo(helper.agent)
            VStack(alignment: .leading, spacing: 0) {
                Text(helper.name.flatMap { $0.isEmpty ? nil : $0 } ?? helper.label).sized(15)
                let doing = helper.asks ?? helper.doing ?? ""
                Text(doing.isEmpty ? helper.state.words : doing).sized(13).foregroundStyle(Color.second)
                    .lineLimit(type.isAccessibilitySize ? nil : 1)
            }
            Spacer(minLength: 0)
            StateMark(state: helper.state)
        }
        .padding(.horizontal, 14).padding(.vertical, 9).frame(minHeight: 44).contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityValue("\(helper.agent), \(helper.state.words)")
        .accessibilityHint("Opens this helper")
    }
}

struct Changes: View {
    let added: Int
    let removed: Int

    // Nothing to show when a count is not known. A total that leaves some out would be wrong.
    init?(_ files: [FileChange]) {
        let added = files.compactMap(\.added), removed = files.compactMap(\.removed)
        guard added.count == files.count, removed.count == files.count else { return nil }
        self.init(added: added.reduce(0, +), removed: removed.reduce(0, +))
    }

    init(added: Int, removed: Int) {
        self.added = added
        self.removed = removed
    }

    var body: some View {
        HStack(spacing: 8) {
            if added > 0 || removed == 0 { Text("+\(added)").foregroundStyle(Color.added) }
            if removed > 0 { Text("−\(removed)").foregroundStyle(Color.removed) }
        }
        .fixedSize().accessibilityElement(children: .ignore)
        .accessibilityLabel("\(added) added, \(removed) removed")
    }
}

extension View {
    func card() -> some View {
        foregroundStyle(Color.ink).clipShape(.rect(cornerRadius: 18))
            .overlay(RoundedRectangle(cornerRadius: 18).strokeBorder(Color.line))
    }
}

struct Reply: View {
    let text: String
    @State private var markdown = Markdown()
    @State private var destination: Destination?
    @Environment(\.openURL) private var openURL

    private struct Destination: Identifiable {
        let url: URL
        var id: URL { url }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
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

    private func chips(_ text: AttributedString) -> AttributedString {
        var text = text
        for run in text.runs where run.inlinePresentationIntent?.contains(.code) == true {
            text[run.range].swiftUI.backgroundColor = .soft
        }
        return text
    }

    @ViewBuilder private func block(_ block: Markdown.Block) -> some View {
        switch block {
        case .text(let text, let style):
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                if let marker = style.marker { Text(marker).foregroundStyle(.secondary) }
                Text(chips(text)).lineSpacing(3)
                    .font(style.heading == 0 ? .callout : style.heading == 1 ? .title2.bold() : style.heading == 2 ? .title3.bold() : .headline)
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
            .background(Color.soft, in: RoundedRectangle(cornerRadius: 12))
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
                .background(Color.page, in: RoundedRectangle(cornerRadius: 16))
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
        .background(Color.soft, in: RoundedRectangle(cornerRadius: 12))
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
                            .foregroundStyle(checked ? Color.page : .primary)
                            .background(checked ? Color.primary : Color.page,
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
