import SwiftUI

enum ThreadPage { case plan, review }

struct ChatView: View {
    @Bindable var chat: Chat
    @State private var newAfterSetup = false
    @State private var settingUp = false
    @State private var editing = Machine()
    @State private var port = "22"
    @State private var forgetting = false
    @State private var copied = false
    @State private var page: ThreadPage?
    @State private var starting = false
    @State private var newThread = NewThread()
    @State private var asking: Question?
    @State private var seen: String?
    @FocusState private var typing: Bool
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(spacing: 0) {
            if starting {
                NewThreadView(chat: chat, draft: $newThread) { starting = false }
            } else if let page, let thread = chat.thread {
                switch page {
                case .plan: PlanView(chat: chat, thread: thread) { self.page = nil }
                case .review:
                    ReviewView(chat: chat, thread: thread, agent: chat.session?.agent ?? chat.row?.agent ?? "the agent") { self.page = nil }
                }
            } else {
                screen
            }
        }
        .background(Color.page)
        .onChange(of: chat.thread) { old, _ in
            if old == nil || chat.session?.was != old { page = nil } // A thread that only got its lasting id stays put.
        }
        .onChange(of: chat.session?.asks, initial: true) { _, question in
            // A question that changes under an open sheet is told there, not swapped under the finger.
            guard chat.hasHome, let question, asking == nil else { return }
            typing = false
            answer(question)
        }
        .sheet(item: $asking) {
            // The next question can arrive while this one is still closing.
            if let next = chat.session?.asks, next.id != seen { answer(next) }
        } content: { AskSheet(chat: chat, question: $0, seen: $seen) }
        .sheet(isPresented: $chat.choosing) { NewKoalaPicker(chat: chat) }
        .alert("Connect over SSH", isPresented: $settingUp) {
            TextField("Host or Tailscale address", text: $editing.host).keyboardType(.URL).textInputAutocapitalization(.never)
            TextField("User", text: $editing.user).textInputAutocapitalization(.never)
            TextField("Port", text: $port).keyboardType(.numberPad)
            TextField("Project (~/src/project)", text: $editing.project).textInputAutocapitalization(.never)
            Button("Connect") {
                editing.port = Int(port) ?? 0
                if editing.valid { chat.connect(to: editing, newKoala: newAfterSetup) }
                else { chat.notice = "Enter a host, user and valid SSH port." }
            }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Add this phone’s public key to ~/.ssh/authorized_keys on your machine. Copy it from the menu.")
        }
        .alert("Verify \(chat.verification?.host ?? "host")", isPresented: Binding(
            get: { chat.verification != nil }, set: { _ in }
        )) {
            Button("Trust and connect") { chat.confirmHost() }
            Button("Cancel", role: .cancel) { chat.suspend() }
        } message: {
            let key = chat.verification?.fingerprint ?? ""
            Text("Check the SSH host fingerprint on the machine before trusting it.\n\n\(key.prefix(25))\n\(key.dropFirst(25))")
        }
        .alert("Forget this connection?", isPresented: $forgetting) {
            Button("Forget", role: .destructive) { chat.forget() }
            Button("Cancel", role: .cancel) {}
        } message: {
            Text("Removes the saved host key and conversation address from this phone. The agent keeps running.")
        }
        .alert("SSH public key copied", isPresented: $copied) {
            Button("OK") {}
        } message: {
            Text("Add the entire line, including restrict, to ~/.ssh/authorized_keys on the machine, then choose Connect over SSH.")
        }
    }

    private var screen: some View {
        VStack(spacing: 0) {
            if !showsHome { header.padding(.bottom, 8) }
            if showsHome {
                HomeView(chat: chat, start: newChat, newKoala: { chat.choosing = true }) { connectionMenu }
            } else if chat.loadingList || chat.opening || chat.connecting {
                VStack(spacing: 12) {
                    Grove(size: 54, animated: true)
                    Text(chat.opening ? chat.hasHome ? "Opening thread…" : "Opening koala…" : "Connecting…").foregroundStyle(.secondary)
                }.frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if chat.onHome {
                KoalaList(chat: chat, newKoala: newChat)
            } else if chat.empty && chat.session?.conv.isEmpty != false && chat.session?.transcript != false {
                Welcome(chat: chat, suggestion: suggest, connect: configure)
            } else {
                ConversationView(chat: chat) { page = $0 }
            }
            if chat.notice != nil || chat.interruptedSend != nil {
                HStack {
                    if let message = chat.notice {
                        Text(message).font(.footnote)
                    } else if case .unassigned = chat.interruptedSend {
                        Text("A draft was left before this conversation opened. Check that it belongs here.").font(.footnote)
                    } else if case .accepted = chat.interruptedSend {
                        Text("Delivery unconfirmed. Check the chat and Terminal before resending.").font(.footnote)
                    } else {
                        Text("Delivery uncertain. Check the chat before resending your draft.").font(.footnote)
                    }
                    if chat.restorableDraft != nil && chat.notice == nil && chat.session?.asks == nil {
                        Button(action: chat.restoreDraft) {
                            Text("Restore").frame(minHeight: 44).contentShape(Rectangle())
                        }
                    }
                    Spacer()
                    if !chat.connected && !chat.connecting && chat.machine != nil {
                        Button { chat.connect() } label: {
                            Text("Retry").frame(minWidth: 44, minHeight: 44).contentShape(Rectangle())
                        }
                    }
                    Button {
                        if chat.notice != nil { chat.notice = nil } else { chat.interruptedSend = nil }
                    } label: {
                        Image(systemName: "xmark.circle.fill").frame(width: 44, height: 44).contentShape(Rectangle())
                    }.accessibilityLabel("Dismiss")
                }
                .padding(.leading, 16)
                .foregroundStyle(.secondary)
            }
            if chat.hasHome, let question = chat.session?.asks, !showsHome, !chat.opening {
                WideButton(planWaits ? "Read the plan" : question.kind == "permission" ? "Needs your OK" : "Needs your answer", main: true) { answer(question) }
                    .padding(.horizontal, 14).padding(.top, 6)
            } else if !showsHome && !chat.onHome && !chat.opening && !chat.loadingList && !chat.connecting {
                Composer(chat: chat, typing: $typing, configure: configure)
            }
        }
    }

    private var planWaits: Bool { chat.session?.asks?.plan == true }

    private func answer(_ question: Question) {
        if planWaits { return page = .plan }
        asking = question
    }

    private var showsHome: Bool { chat.hasHome && chat.onHome }

    private var header: some View {
        HStack {
            if inThread {
                Button {
                    typing = false
                    chat.back()
                } label: {
                    Image(systemName: "chevron.left").roundButton()
                }
                .accessibilityLabel(chat.hasHome ? "Back" : "Back to koalas")
                .disabled(chat.connecting || (chat.connected && !chat.canNavigate && !chat.canLeaveOpening))
            } else {
                connectionMenu
            }
            if inThread {
                VStack(alignment: .leading, spacing: 0) {
                    Text(title).sized(16, .semibold).accessibilityAddTraits(.isHeader)
                    if !place.isEmpty { Text(place).sized(13).foregroundStyle(Color.second) }
                }
                .lineLimit(typeSize.isAccessibilitySize ? 3 : 1).dynamicTypeSize(...DynamicTypeSize.accessibility1)
                .frame(maxWidth: .infinity, alignment: .leading)
                threadMenu
            } else {
                Spacer()
                Button(action: newChat) { Image(systemName: "square.and.pencil").roundButton() }
                    .accessibilityLabel("New koala")
                    .disabled(chat.connecting || chat.opening || (chat.connected && !chat.canNavigate))
            }
        }
        .foregroundStyle(.primary).buttonStyle(.plain)
        .padding(.horizontal, 16).padding(.top, 4)
    }

    private var inThread: Bool { (chat.connected && !chat.onHome && !chat.loadingList) || chat.thread != nil }

    private var title: String {
        let koala = chat.koalas.first { $0.target == chat.session?.target }?.displayTitle
        return [chat.session?.title, chat.row?.label, koala].lazy.compactMap { $0 }.first { !$0.isEmpty } ?? "koala"
    }

    private var place: String {
        guard chat.hasHome else { return chat.session?.agent ?? "" }
        let row = chat.row
        return [chat.session?.project ?? row?.project, chat.session?.worktree ?? row?.worktree, chat.session?.machine ?? row?.machine]
            .compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · ")
    }

    private var threadMenu: some View {
        Menu {
            if let session = chat.session {
                let model = chat.agents.first { $0.name == session.agent }?.label(session.model) ?? session.model
                Text([session.agent, model, session.effort].filter { !$0.isEmpty }.joined(separator: " · "))
                if let folder = session.cwd, !folder.isEmpty { Text(folder) }
            }
            if chat.session?.plan == true { Button("Plan", systemImage: "list.bullet.clipboard") { page = .plan } }
            if chat.session?.review == true { Button("Review", systemImage: "checklist") { page = .review } }
            Button(chat.hasHome ? "New thread" : "New koala", systemImage: "square.and.pencil", action: newChat)
                .disabled(!chat.canNavigate)
        } label: { Image(systemName: "ellipsis").roundButton() }
        .accessibilityLabel("More")
    }

    private var connectionMenu: some View {
        Menu {
            if let host = chat.machine?.host {
                Text(chat.connected ? "Connected to \(host)" : host)
                Button("Reconnect", systemImage: "arrow.clockwise") { chat.connect() }
            }
            Button("Connect over SSH", systemImage: "network", action: configure)
            Button("Copy SSH public key", systemImage: "key") {
                Task {
                    do {
                        let key = try await Identity.key()
                        UIPasteboard.general.string = Identity.authorizedKey(key.publicKey)
                        copied = true
                    } catch { chat.notice = error.localizedDescription }
                }
            }
            if chat.machine != nil {
                Button("Forget connection", systemImage: "trash", role: .destructive) { forgetting = true }
            }
        } label: {
            if chat.hasHome {
                Text((chat.machine?.user.prefix(1) ?? "").uppercased()).font(.system(size: 15, weight: .bold)).foregroundStyle(Color.leaf)
                    .frame(width: 40, height: 40).background(Color.leafSoft, in: Circle())
                    .frame(width: 44, height: 44).contentShape(Rectangle())
            } else {
                VStack(alignment: .leading, spacing: 4) {
                    Capsule().frame(width: 18, height: 2)
                    Capsule().frame(width: 12, height: 2)
                }
                .frame(width: 44, height: 44).contentShape(Circle())
                .background(Color.soft, in: Circle())
            }
        }
        .accessibilityLabel(chat.hasHome ? "Connection" : "Menu")
    }

    private func newChat() {
        typing = false
        if chat.hasHome { starting = true }
        else if chat.connected { chat.choosing = true }
        else if chat.machine == nil {
            configure()
            newAfterSetup = true
        } else { chat.connect(newKoala: true) }
    }

    private func configure() {
        newAfterSetup = false
        typing = false
        editing = chat.machine ?? Machine()
        port = String(editing.port)
        settingUp = true
    }

    private func suggest(_ text: String) {
        chat.draft = text
        typing = true
    }
}

private struct Welcome: View {
    let chat: Chat
    let suggestion: (String) -> Void
    let connect: () -> Void
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        GeometryReader { area in
            ScrollView {
                VStack(spacing: 0) {
                    Grove(size: 80, animated: true).frame(width: 96, height: 96)
                    Text(greeting).font(.title2.weight(.semibold)).padding(.top, 12)
                    if chat.machine == nil && !chat.connecting {
                        Button(action: connect) {
                            Text("Connect to a machine").font(.subheadline).frame(minHeight: 44).contentShape(Rectangle())
                        }
                    } else {
                        Text(summary).font(.subheadline).foregroundStyle(.secondary).padding(.top, 4)
                    }
                    let layout = typeSize >= .xxLarge ? AnyLayout(VStackLayout(spacing: 0)) : AnyLayout(HStackLayout(spacing: 8))
                    layout {
                        pill("Where are we?", "scope")
                        pill("Start an agent", "play.fill")
                    }
                    .padding(.top, chat.machine == nil ? 0 : 12)
                    pill("Review PRs", "arrow.triangle.pull")
                }
                .multilineTextAlignment(.center)
                .padding(.horizontal, 20)
                .padding(.top, typeSize.isAccessibilitySize ? 8 : area.size.height * 0.32)
                .frame(maxWidth: .infinity)
                .padding(.bottom, 12)
            }
            .scrollBounceBehavior(.basedOnSize)
            .scrollDismissesKeyboard(.interactively)
            .clipped()
        }
    }

    private func pill(_ title: String, _ icon: String) -> some View {
        Button { suggestion(title) } label: {
            HStack(spacing: 6) {
                Image(systemName: icon).font(.caption2)
                Text(title).font(.system(size: pillSize, weight: .medium))
            }
            .padding(.horizontal, 12).padding(.vertical, 7)
            .background(Color(uiColor: .systemGray6), in: Capsule())
            .frame(minHeight: 44).contentShape(Rectangle())
        }.buttonStyle(.plain)
    }

    @ScaledMetric(relativeTo: .subheadline) private var pillSize = 14.0

    private var greeting: String {
        switch Calendar.current.component(.hour, from: .now) {
        case 5..<12: "Good morning"
        case 12..<18: "Good afternoon"
        default: "Good evening"
        }
    }

    private var summary: String {
        if let target = chat.connectingTo { return "Connecting to \(target.host)…" }
        if !chat.connected { return "Not connected" }
        return "What should koala work on?"
    }
}
