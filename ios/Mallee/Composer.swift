import SwiftUI

struct Composer: View {
    @Bindable var chat: Chat
    var typing: FocusState<Bool>.Binding
    let configure: () -> Void
    let newChat: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height

    private let fill = Color(uiColor: .quaternarySystemFill)
    private let surface = Color(uiColor: .systemBackground)
    @ScaledMetric(relativeTo: .body) private var messageSize = 18.0
    private var trimmed: String { chat.draft.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            suggestions
            VStack(spacing: 7) {
                let question = chat.session?.asks
                let canWrite = question == nil || (question?.custom == true && question?.request != nil)
                let prompt = question != nil ? (canWrite ? "Type an answer" : "Choose an answer above")
                    : chat.working ? "Tell koala more, / for commands" : "Type / for commands"
                TextField("", text: $chat.draft, axis: .vertical)
                    .overlay(alignment: .topLeading) {
                        if chat.draft.isEmpty {
                            Text(prompt).foregroundStyle(.secondary.opacity(0.8)).lineLimit(1).minimumScaleFactor(0.75)
                                .allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    .accessibilityLabel("Message koala")
                    .accessibilityHint(Text(prompt))
                    .font(.system(size: messageSize)).lineLimit(1...(height == .compact || typeSize.isAccessibilitySize ? 2 : 5))
                    .focused(typing)
                    .disabled(!canWrite)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 11).contentShape(Rectangle())
                    .onTapGesture { typing.wrappedValue = true }
                HStack(spacing: 8) {
                    Menu {
                        ForEach(commands, id: \.self) { name in
                            Button(name) { command(name) }
                        }
                    } label: {
                        control("plus", size: 23)
                    }.accessibilityLabel("Add").disabled(question != nil)
                    let name = chat.session?.agent ?? ""
                    let model = chat.session?.model ?? ""
                    let label = chat.agents.first { $0.name == name }?.label(model)
                        ?? (model.isEmpty ? "Agent & model" : model)
                    let effort = chat.session?.effort.capitalized ?? ""
                    Button(action: newChat) {
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 6) {
                                Text(label).fontWeight(.medium)
                                if !effort.isEmpty { Text(effort).foregroundStyle(.secondary) }
                            }.fixedSize()
                            Text(label).fixedSize()
                            if !name.isEmpty { Text(name).fixedSize() }
                            Image(systemName: "brain").font(.system(size: 22))
                        }
                        .font(.callout)
                        .padding(.horizontal, typeSize.isAccessibilitySize ? 8 : 16)
                        .frame(minWidth: 44, minHeight: 44)
                        .background(fill, in: Capsule())
                    }
                    .disabled(chat.connected && !chat.canNavigate)
                    .accessibilityLabel([name, label, effort].filter { !$0.isEmpty }.joined(separator: ", "))
                    .accessibilityHint("Choose an agent, model and effort for a new koala")
                    Spacer(minLength: 0)
                    if chat.working {
                        Button { chat.stop() } label: {
                            RoundedRectangle(cornerRadius: 3).fill(surface).frame(width: 13, height: 13)
                                .frame(width: 44, height: 44).background(Color.primary, in: Circle())
                        }
                        .accessibilityLabel("Stop").disabled(!chat.canStop)
                    } else {
                        Button(action: submit) {
                            control("arrow.up", size: 22, active: !trimmed.isEmpty)
                        }
                        .disabled(trimmed.isEmpty || chat.connecting || (chat.connected && !chat.canSend))
                        .accessibilityLabel("Send").keyboardShortcut(.return, modifiers: .command)
                    }
                }
                .buttonStyle(.plain).foregroundStyle(.primary)
            }
            .padding(.top, 5).padding([.horizontal, .bottom], 10)
            .background(surface, in: RoundedRectangle(cornerRadius: 30, style: .circular))
            .overlay(RoundedRectangle(cornerRadius: 30, style: .circular).stroke(Color(uiColor: .separator).opacity(0.5), lineWidth: 1))
            .shadow(color: .black.opacity(0.06), radius: 10, y: 4)
            .padding(.horizontal, 8).padding(.bottom, typing.wrappedValue ? 8 : 0)
        }
    }

    private func control(_ symbol: String, size: CGFloat, active: Bool = false) -> some View {
        Image(systemName: symbol)
            .font(.system(size: size, weight: symbol == "arrow.up" ? .medium : .regular))
            .foregroundStyle(active ? surface : symbol == "arrow.up" ? Color.secondary : .primary)
            .frame(width: 44, height: 44)
            .background(active ? Color.primary : symbol == "arrow.up" ? Color(uiColor: .secondarySystemFill) : fill, in: Circle())
            .contentShape(Circle())
    }

    private var commands: [String] { ["/status", "/new", "/connect"] }

    @ViewBuilder private var suggestions: some View {
        let token = chat.draft.split(whereSeparator: \.isWhitespace).last.map(String.init) ?? ""
        let matches = commands.filter { $0.lowercased().hasPrefix(token.lowercased()) }
        if typing.wrappedValue && !token.isEmpty && token == chat.draft && !matches.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(matches, id: \.self) { item in
                        Button { command(item) } label: {
                            Text(item).font(.subheadline).padding(.horizontal, 12).padding(.vertical, 7)
                                .background(fill, in: Capsule()).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                    }
                }.padding(.horizontal, 16)
            }
        }
    }

    private func submit() {
        if chat.session?.asks == nil && commands.contains(trimmed) { command(trimmed); return }
        guard chat.connected else {
            if chat.machine == nil { configure() } else { chat.connect() }
            return
        }
        typing.wrappedValue = false
        chat.send()
    }

    private func command(_ name: String) {
        if chat.draft.hasPrefix("/") { chat.draft = "" }
        switch name {
        case "/new": newChat()
        case "/connect": configure()
        default:
            chat.draft = "Where are we?"
            typing.wrappedValue = true
        }
    }
}
