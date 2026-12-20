import SwiftUI

struct Composer: View {
    @Bindable var chat: Chat
    var typing: FocusState<Bool>.Binding
    let configure: () -> Void
    let newChat: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height
    @Environment(\.scenePhase) private var phase
    @State private var voice = Dictation()

    private let fill = Color(uiColor: .quaternarySystemFill)
    private let surface = Color(uiColor: .systemBackground)
    @ScaledMetric(relativeTo: .body) private var messageSize = 18.0
    private var trimmed: String { chat.draft.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            suggestions
            VStack(spacing: 7) {
                let prompt = chat.working ? "Tell koala more, / for commands" : "Type / for commands"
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
                    .padding(.horizontal, 8)
                    .padding(.vertical, 11).contentShape(Rectangle())
                    .onTapGesture { typing.wrappedValue = true }
                    .disabled(voice.recording)
                HStack(spacing: 8) {
                    Menu {
                        Button("Mention", systemImage: "at") {
                            chat.draft += chat.draft.isEmpty || chat.draft.hasSuffix(" ") ? "@" : " @"
                            typing.wrappedValue = true
                        }
                        Menu("Commands", systemImage: "command") {
                            ForEach(commands, id: \.self) { name in
                                Button(name) { command(name) }
                            }
                        }
                    } label: {
                        control("plus", size: 23)
                    }.accessibilityLabel("Add").disabled(voice.recording)
                    Menu {
                        Section("Opus 5.5 · Effort") {
                            ForEach(Effort.allCases, id: \.self) { value in
                                Button { chat.setEffort(value) } label: {
                                    if chat.effort == value {
                                        Label(value.rawValue.capitalized, systemImage: "checkmark")
                                    } else { Text(value.rawValue.capitalized) }
                                }
                            }
                        }.disabled(chat.working || chat.connecting || chat.session?.asks != nil)
                    } label: {
                        ViewThatFits(in: .horizontal) {
                            HStack(spacing: 6) {
                                Text("Opus 5.5").fontWeight(.medium)
                                Text(chat.effort.rawValue.capitalized).foregroundStyle(.secondary)
                            }.fixedSize()
                            Text("Opus 5.5").fixedSize()
                            Image(systemName: "brain").font(.system(size: 22))
                        }
                        .font(.callout)
                        .padding(.horizontal, typeSize.isAccessibilitySize ? 8 : 18)
                        .frame(minWidth: 44, minHeight: 44)
                        .background(fill, in: Capsule())
                    }
                    .accessibilityLabel("Opus 5.5, \(chat.effort.rawValue) effort")
                    Spacer(minLength: 0)
                    Button {
                        if voice.recording { voice.finish() }
                        else { Task { await voice.start(chat: chat) } }
                    } label: {
                        control(voice.finishing ? "xmark" : voice.recording ? "waveform" : "mic", size: 20, active: voice.recording)
                    }
                    .accessibilityLabel(voice.finishing ? "Cancel dictation" : voice.recording ? "Stop dictation" : "Dictate message")
                    if chat.working {
                        Button { chat.stop() } label: {
                            RoundedRectangle(cornerRadius: 3).fill(surface).frame(width: 13, height: 13)
                                .frame(width: 44, height: 44).background(Color.primary, in: Circle())
                        }
                        .accessibilityLabel("Stop").disabled(chat.session?.stopping == true)
                    } else {
                        Button(action: submit) {
                            control("arrow.up", size: 22, active: !trimmed.isEmpty)
                        }
                        .disabled(trimmed.isEmpty || chat.connecting || chat.answering || chat.session?.sign_in == true || voice.recording)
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
        .onChange(of: phase) { if phase == .background { voice.stop() } }
        .onChange(of: chat.connecting) { if chat.connecting { voice.stop() } }
        .onChange(of: chat.machine) { voice.stop() }
        .onDisappear { voice.stop() }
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
        let mention = token.first == "@" && chat.draft.hasSuffix(token)
        let items = mention ? chat.mentions.map { "@" + $0 } : commands
        let matches = items.filter { $0.lowercased().hasPrefix(token.lowercased()) }
        if typing.wrappedValue && !token.isEmpty && (mention || token == chat.draft) && !matches.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(matches, id: \.self) { item in
                        Button {
                            if mention {
                                chat.draft = String(chat.draft.dropLast(token.count)) + item + " "
                            } else { command(item) }
                        } label: {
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
        if commands.contains(trimmed) { command(trimmed); return }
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
