import SwiftUI

struct KoalaList: View {
    let chat: Chat
    let newKoala: () -> Void

    var body: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text("Koalas").font(.largeTitle.bold()).accessibilityAddTraits(.isHeader)
                Text(chat.machine?.host ?? "").foregroundStyle(.secondary).padding(.bottom, 18)
                if chat.koalas.isEmpty {
                    VStack(spacing: 10) {
                        Grove(size: 64)
                        Text("No koalas running").font(.headline)
                        Text("Start a conversation on this machine.").foregroundStyle(.secondary)
                    }
                    .multilineTextAlignment(.center).frame(maxWidth: .infinity)
                    .padding(.vertical, 50)
                }
                ForEach(chat.koalas) { item in
                    Button { chat.select(item.target) } label: {
                        KoalaRow(item: item, agent: chat.agents.first { $0.name == item.target.agent })
                    }
                    .buttonStyle(.plain)
                    Divider()
                }
                Button(action: newKoala) {
                    Label("Start a new koala", systemImage: "plus")
                        .font(.headline).frame(maxWidth: .infinity, minHeight: 48)
                        .background(Color(uiColor: .secondarySystemBackground), in: Capsule())
                }
                .buttonStyle(.plain).padding(.top, 20)
            }.padding(20)
        }
        .scrollBounceBehavior(.basedOnSize)
        .disabled(!chat.canNavigate)
    }
}

private struct KoalaRow: View {
    let item: Koala
    let agent: Agent?
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 7) {
                let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout())
                layout {
                    Label {
                        Text(item.waiting ? "Needs you" : item.busy ? "Working" : "Ready")
                    } icon: {
                        Image(systemName: item.waiting ? "exclamationmark.circle.fill" : item.busy ? "circle.dotted" : "checkmark.circle")
                            .foregroundStyle(item.waiting ? .orange : item.busy ? .mint : .secondary)
                    }
                    .font(.subheadline.weight(.medium))
                    if item.current {
                        Label("On desktop", systemImage: "desktopcomputer")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                }
                let name = item.target.agent
                let title = item.title.isEmpty ? "Koala \(item.target.pane.dropFirst())" : item.title
                Text(verbatim: title).font(.headline).lineLimit(type.isAccessibilitySize ? nil : 2)
                if !item.doing.isEmpty && item.doing != item.title {
                    Text(Markdown.preview(item.doing)).font(.subheadline).lineLimit(type.isAccessibilitySize ? nil : 2)
                }
                let model = agent?.label(item.model) ?? item.model
                Text([name, model, item.effort].filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.footnote).foregroundStyle(.secondary)
            }
            Spacer(minLength: 0)
            Image(systemName: "chevron.right").font(.footnote.bold()).foregroundStyle(.tertiary).accessibilityHidden(true)
        }
        .padding(.vertical, 16).contentShape(Rectangle())
        .accessibilityElement(children: .combine)
        .accessibilityHint("Opens this koala’s live conversation")
    }
}

struct NewKoalaPicker: View {
    let chat: Chat
    @Environment(\.dismiss) private var dismiss
    @State private var name = ""
    @State private var model = ""
    @State private var effort = ""
    @State private var query = ""

    private var choice: NewKoala { NewKoala(agent: name, model: model, effort: effort) }
    private var agent: Agent? { chat.agents.first { $0.name == name && $0.installed } }

    var body: some View {
        NavigationStack {
            Form {
                if chat.agents.isEmpty {
                    ProgressView("Reading agents…")
                } else {
                    Section("Agent") {
                        ForEach(chat.agents) { option in
                            Button {
                                name = option.name
                                model = ""
                                effort = ""
                            } label: {
                                HStack {
                                    Text(option.name)
                                    Spacer()
                                    if !option.installed {
                                        Text("Not installed").foregroundStyle(.secondary).font(.footnote)
                                    } else if option.name == name { Image(systemName: "checkmark") }
                                }.frame(minHeight: 44).contentShape(Rectangle())
                            }
                            .foregroundStyle(.primary).disabled(!option.installed)
                            .accessibilityAddTraits(option.name == name ? .isSelected : [])
                        }
                    }
                    if let agent {
                        Section {
                            NavigationLink {
                                modelList(agent)
                            } label: {
                                LabeledContent("Model", value: agent.label(model))
                            }
                            if !agent.efforts.isEmpty {
                                Picker("Effort", selection: $effort) {
                                    Text("Default").tag("")
                                    ForEach(agent.efforts.enumerated(), id: \.offset) { _, value in
                                        Text(value.capitalized).tag(value)
                                    }
                                }
                            }
                        } footer: {
                            if chat.canNavigate && !chat.canStart(choice) {
                                Text("The available choices changed. Select a current model and effort.")
                            } else {
                                Text("Starts a separate conversation. Other koalas keep running.")
                            }
                        }
                    }
                }
            }
            .navigationTitle("New koala").navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button("Cancel") { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Start") {
                        if chat.start(choice) { dismiss() }
                    }.disabled(!chat.canStart(choice))
                }
            }
        }
        .onChange(of: chat.agents.filter(\.installed).map(\.name), initial: true) { _, installed in
            if name.isEmpty {
                let current = chat.session?.agent ?? ""
                name = installed.contains(current) ? current : installed.first ?? ""
                model = ""
                effort = ""
            }
        }
    }

    private func modelList(_ agent: Agent) -> some View {
        List {
            let all = [Agent.Model(id: "", label: "Default")] + agent.models
            ForEach(all.enumerated(), id: \.offset) { _, option in
                if query.isEmpty || option.label.localizedCaseInsensitiveContains(query) || option.id.localizedCaseInsensitiveContains(query) {
                    ModelOption(option: option, model: $model)
                }
            }
        }
        .searchable(text: $query, prompt: "Find a model")
        .navigationTitle("Model").navigationBarTitleDisplayMode(.inline)
        .onDisappear { query = "" }
    }
}

private struct ModelOption: View {
    let option: Agent.Model
    @Binding var model: String
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        Button {
            model = option.id
            dismiss()
        } label: {
            HStack {
                VStack(alignment: .leading, spacing: 4) {
                    Text(option.label.isEmpty ? option.id : option.label)
                    if !option.id.isEmpty && !option.label.isEmpty && option.label != option.id {
                        Text(option.id).font(.footnote).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                if model == option.id { Image(systemName: "checkmark") }
            }
            .frame(minHeight: 44).contentShape(Rectangle())
        }
        .foregroundStyle(.primary)
        .accessibilityAddTraits(model == option.id ? .isSelected : [])
    }
}
