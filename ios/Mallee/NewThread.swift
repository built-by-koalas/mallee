import SwiftUI

struct Places: Decodable {
    let machines: [Place]

    struct Place: Decodable, Identifiable {
        let name: String
        let state: Host.State
        var projects: [Project]?
        var agents: [Agent]?
        var id: String { name }
    }

    struct Project: Decodable, Identifiable {
        struct Tree: Decodable, Identifiable {
            let name: String
            var branch: String?
            var id: String { name }
        }
        let id: String
        let name: String
        var worktrees: [Tree]?
    }
}

struct NewThread: Encodable, Equatable {
    enum Tree: Hashable { case main, new, existing(String) }
    var machine = ""
    var project: String?    // none is koala, who picks the agents and the place
    var tree = Tree.main
    var agent = ""
    var model = ""
    var effort = ""
    var text = ""
    // The host starts one thread for a key, however often it arrives.
    var key = UUID().uuidString

    private enum CodingKeys: String, CodingKey { case machine, project, worktree, agent, model, effort, text, key }

    // null means something here, so it is always written out.
    func encode(to encoder: Encoder) throws {
        var fields = encoder.container(keyedBy: CodingKeys.self)
        try fields.encode(machine, forKey: .machine)
        try fields.encode(project, forKey: .project)
        switch tree {
        case .main: try fields.encode("", forKey: .worktree)
        case .existing(let name): try fields.encode(name, forKey: .worktree)
        case .new: try fields.encodeNil(forKey: .worktree)
        }
        try fields.encode(agent, forKey: .agent)
        try fields.encode(model, forKey: .model)
        try fields.encode(effort, forKey: .effort)
        try fields.encode(text.trimmingCharacters(in: .whitespacesAndNewlines), forKey: .text)
        try fields.encode(key, forKey: .key)
    }
}

struct NewThreadView: View {
    let chat: Chat
    @Binding var draft: NewThread
    let close: () -> Void
    @State private var places: Places?
    @State private var problem: String?
    @State private var starting = false
    @State private var choosingModel = false
    @FocusState private var typing: Bool
    @Environment(\.dynamicTypeSize) private var type

    private var place: Places.Place? { places?.machines.first { $0.name == draft.machine } }
    private var project: Places.Project? { place?.projects?.first { $0.id == draft.project } }
    private var agent: Agent? { place?.agents?.first { $0.name == draft.agent } }
    private var ready: Bool {
        chat.connected && !starting && place?.state == .ok && !draft.text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            && (draft.agent.isEmpty || (agent != nil && project != nil))
    }

    var body: some View {
        VStack(spacing: 0) {
            HStack {
                Button(action: close) { Image(systemName: "xmark").roundButton() }.accessibilityLabel("Close")
                Spacer()
            }.padding(.horizontal, 18).padding(.top, 4)
            GeometryReader { area in
                ScrollView {
                    VStack(spacing: 4) {
                        Image("Mark").resizable().frame(width: 112, height: 112).accessibilityHidden(true).padding(.bottom, 16)
                        Text("What should we grow?").sized(27, .bold).accessibilityAddTraits(.isHeader)
                        Text("koala picks the agents, or you do.").sized(16).foregroundStyle(Color.second)
                    }
                    .multilineTextAlignment(.center).padding(.horizontal, 20)
                    .frame(maxWidth: .infinity, minHeight: area.size.height)
                }.scrollBounceBehavior(.basedOnSize).scrollDismissesKeyboard(.interactively)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { foot }
        .foregroundStyle(Color.ink).background(Color.page)
        .task(id: chat.connected) { await load() }
        .onChange(of: draft) { old, new in
            // Other words or another place are other work. Only the very same request keeps its key.
            if old.key == new.key { draft.key = UUID().uuidString }
        }
        .sheet(isPresented: $choosingModel) {
            if let agent { NavigationStack { ModelList(agent: agent, model: $draft.model) } }
        }
    }

    private var foot: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let problem {
                Text(problem).sized(14).foregroundStyle(Color.amber).fixedSize(horizontal: false, vertical: true).padding(.horizontal, 20)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 8) { chips }.padding(.horizontal, 16)
            }
            VStack(alignment: .leading, spacing: 10) {
                TextField("Describe the work", text: $draft.text, prompt: Text("Describe the work").foregroundStyle(Color.second), axis: .vertical).sized(17)
                    .lineLimit(1...(type.isAccessibilitySize ? 3 : 6)).focused($typing).padding(.horizontal, 6).frame(minHeight: 44)
                    .accessibilityIdentifier("work")
                HStack(spacing: 8) {
                    starters
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            agentMenu
                            if let agent { effortMenu(agent) }
                        }
                    }
                    Button { start() } label: {
                        Group {
                            if starting { ProgressView() } else { Image(systemName: "arrow.up").font(.system(size: 17, weight: .semibold)) }
                        }
                        .foregroundStyle(ready ? Color.onLeaf : .second)
                        .frame(width: 36, height: 36).background(ready ? Color.leaf : .softer, in: Circle())
                        .frame(width: 44, height: 44).contentShape(Rectangle())
                    }
                    .disabled(!ready).accessibilityLabel(starting ? "Starting" : "Start")
                }
            }
            .padding(10).floating(.rect(cornerRadius: 26)).padding(.horizontal, 14)
        }
        .buttonStyle(.plain).dynamicTypeSize(...DynamicTypeSize.accessibility2)
        .padding(.bottom, typing ? 8 : 0)
    }

    @ViewBuilder private var chips: some View {
        Menu {
            Picker("Machine", selection: $draft.machine) {
                ForEach(places?.machines ?? []) { place in
                    Text(place.state == .ok ? place.name : "\(place.name) (\(place.state == .old ? "needs a newer mallee" : place.state.rawValue))")
                        .tag(place.name).selectionDisabled(place.state != .ok)
                }
            }
        } label: { chip(draft.machine.isEmpty ? "Machine" : draft.machine, "laptopcomputer") }
        .accessibilityLabel("Machine: \(draft.machine)")
        .onChange(of: draft.machine) { settle() }
        if !draft.agent.isEmpty {
            Menu {
                Picker("Project", selection: $draft.project) {
                    ForEach(place?.projects ?? []) { Text($0.name).tag(String?.some($0.id)) }
                }
            } label: { chip(project?.name ?? "Project", "folder") }
            .accessibilityLabel("Project: \(project?.name ?? "none")")
            .onChange(of: draft.project) { draft.tree = .main }
            Menu {
                Picker("Worktree", selection: $draft.tree) {
                    Text("Main checkout").tag(NewThread.Tree.main)
                    Text("New worktree").tag(NewThread.Tree.new)
                    ForEach(project?.worktrees ?? []) { Text($0.name).tag(NewThread.Tree.existing($0.name)) }
                }
            } label: { chip(tree, draft.tree == .main ? "plus" : "arrow.triangle.branch", chevron: false) }
            .accessibilityLabel("Worktree: \(draft.tree == .main ? "main checkout" : tree)")
        }
    }

    private var tree: String {
        switch draft.tree {
        case .main: "Worktree"
        case .new: "New worktree"
        case .existing(let name): name
        }
    }

    private func chip(_ text: String, _ icon: String, chevron: Bool = true) -> some View {
        HStack(spacing: 6) {
            Image(systemName: icon).font(.system(size: 14))
            Text(text).sized(14, .medium)
            if chevron { Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold)) }
        }
        .padding(.horizontal, 12).padding(.vertical, 6).frame(minHeight: 36)
        .background(Color.field, in: Capsule()).overlay(Capsule().strokeBorder(Color.line))
        .frame(minHeight: 44).contentShape(Rectangle())
    }

    private var starters: some View {
        Menu {
            ForEach(["Where are we?", "Review my open pull requests", "Find what is failing and fix it"], id: \.self) { words in
                Button(words) { draft.text = words; typing = true }
            }
        } label: {
            Image(systemName: "plus").font(.system(size: 19, weight: .medium)).frame(width: 44, height: 44).contentShape(Rectangle())
        }.accessibilityLabel("Suggestions")
    }

    private var agentMenu: some View {
        Menu {
            Picker("Agent", selection: $draft.agent) {
                Text("koala picks").tag("")
                ForEach((place?.agents ?? []).filter(\.installed)) { Label($0.name, image: "agent-" + $0.name).tag($0.name) }
            }
        } label: {
            HStack(spacing: 6) {
                if draft.agent.isEmpty { Grove(size: 18) } else { AgentLogo(draft.agent, size: 16) }
                Text(draft.agent.isEmpty ? "koala" : draft.agent)
                Image(systemName: "chevron.down").font(.system(size: 10, weight: .semibold))
            }.soft()
        }
        .accessibilityLabel("Agent: \(draft.agent.isEmpty ? "koala picks" : draft.agent)")
        .onChange(of: draft.agent) {
            draft.model = ""
            draft.effort = ""
            draft.tree = .main
            settle()
        }
    }

    private func effortMenu(_ agent: Agent) -> some View {
        let label = [draft.model.isEmpty ? "" : agent.label(draft.model), draft.effort.capitalized].filter { !$0.isEmpty }.joined(separator: " · ")
        return Menu {
            Button("Model: \(agent.label(draft.model))", systemImage: "cpu") { choosingModel = true }
            if !agent.efforts.isEmpty {
                Picker("Effort", selection: $draft.effort) {
                    Text("Default effort").tag("")
                    ForEach(agent.efforts, id: \.self) { Text($0.capitalized).tag($0) }
                }
            }
        } label: { Text(label.isEmpty ? "Default" : label).soft() }
        .accessibilityLabel("Model and effort: \(label.isEmpty ? "default" : label)")
    }

    // Keep only choices this machine really has.
    private func settle() {
        guard let place else { return }
        if !draft.agent.isEmpty && agent?.installed != true { draft.agent = "" }
        if draft.agent.isEmpty { draft.project = nil }
        else if project == nil { draft.project = place.projects?.first?.id }
    }

    private func load() async {
        guard chat.connected else { return }
        do {
            guard case .places(let found) = try await chat.call(.places, [String: String]()) else { throw ConnectionError.unreadable }
            places = found
            if place?.state != .ok { draft.machine = found.machines.first { $0.state == .ok }?.name ?? "" }
            settle()
            problem = draft.machine.isEmpty ? "No machine is ready to start on." : nil
        } catch { problem = error.localizedDescription }
    }

    private func start() {
        guard ready else { return }
        typing = false
        problem = nil
        starting = true
        Task {
            defer { starting = false }
            do {
                guard case .started(let thread) = try await chat.call(.start, draft) else { throw ConnectionError.unreadable }
                draft = NewThread(machine: draft.machine)
                close()
                chat.open(thread)
            } catch ConnectionError.closed {
                problem = "The connection closed before the answer. Send it again: it won’t start twice."
            } catch { problem = error.localizedDescription }
        }
    }
}

private extension View {
    func soft() -> some View {
        sized(14, .semibold).padding(.horizontal, 12).padding(.vertical, 6).frame(minHeight: 36)
            .background(Color.soft, in: Capsule()).frame(minHeight: 44).contentShape(Rectangle())
    }
}
