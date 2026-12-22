import SwiftUI

struct Composer: View {
    @Bindable var chat: Chat
    var typing: FocusState<Bool>.Binding
    let configure: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize
    @Environment(\.verticalSizeClass) private var height

    private var trimmed: String { chat.draft.trimmingCharacters(in: .whitespacesAndNewlines) }

    var body: some View {
        VStack(spacing: 0) {
            suggestions
            let question = chat.session?.asks
            let canWrite = question == nil || (question?.custom == true && question?.request != nil)
            let prompt = question != nil ? (canWrite ? "Type an answer" : "Choose an answer above") : chat.working ? "Steer or ask" : "Ask"
            HStack(alignment: .bottom, spacing: 4) {
                Menu {
                    Button("Where are we?", systemImage: "scope") { command("/status") }
                    if !chat.hasHome { Button("Connect over SSH", systemImage: "network", action: configure) }
                } label: {
                    Image(systemName: "plus").font(.system(size: 19, weight: .medium)).frame(width: 44, height: 44).contentShape(Rectangle())
                }.accessibilityLabel("Add").disabled(question != nil)
                TextField("", text: $chat.draft, axis: .vertical)
                    .overlay(alignment: .topLeading) {
                        if chat.draft.isEmpty {
                            Text(prompt).foregroundStyle(Color.second).lineLimit(1).minimumScaleFactor(0.6)
                                .allowsHitTesting(false).accessibilityHidden(true)
                        }
                    }
                    .accessibilityLabel(chat.hasHome ? "Message" : "Message koala")
                    .accessibilityHint(Text(prompt))
                    .sized(16).lineLimit(1...(height == .compact || typeSize.isAccessibilitySize ? 2 : 5))
                    .focused(typing)
                    .disabled(!canWrite)
                    .padding(.vertical, 11).frame(minHeight: 44).contentShape(Rectangle())
                    .onTapGesture { typing.wrappedValue = true }
                if chat.working {
                    Button { chat.stop() } label: {
                        RoundedRectangle(cornerRadius: 3).fill(Color.page).frame(width: 12, height: 12)
                            .frame(width: 36, height: 36).background(Color.ink, in: Circle())
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .accessibilityLabel("Stop").disabled(!chat.canStop)
                }
                if !chat.working || !trimmed.isEmpty {
                    Button(action: submit) {
                        Image(systemName: "arrow.up").font(.system(size: 17, weight: .semibold))
                            .foregroundStyle(trimmed.isEmpty ? Color.second : .onLeaf)
                            .frame(width: 36, height: 36).background(trimmed.isEmpty ? Color.softer : .leaf, in: Circle())
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .disabled(trimmed.isEmpty || chat.connecting || (chat.connected && !chat.canSend))
                    .accessibilityLabel("Send").keyboardShortcut(.return, modifiers: .command)
                }
            }
            .buttonStyle(.plain).foregroundStyle(Color.ink)
            .padding(4).floating(.rect(cornerRadius: 26))
            .padding(.horizontal, 14).padding(.top, 6).padding(.bottom, typing.wrappedValue ? 8 : 0)
        }
    }

    private var commands: [String] { ["/status", "/connect"] }

    @ViewBuilder private var suggestions: some View {
        let token = chat.draft.split(whereSeparator: \.isWhitespace).last.map(String.init) ?? ""
        let matches = commands.filter { $0.lowercased().hasPrefix(token.lowercased()) }
        if typing.wrappedValue && !token.isEmpty && token == chat.draft && !matches.isEmpty {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack {
                    ForEach(matches, id: \.self) { item in
                        Button { command(item) } label: {
                            Text(item).font(.subheadline).padding(.horizontal, 12).padding(.vertical, 7)
                                .background(Color.soft, in: Capsule()).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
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
        case "/connect": configure()
        default:
            chat.draft = "Where are we?"
            typing.wrappedValue = true
        }
    }
}
