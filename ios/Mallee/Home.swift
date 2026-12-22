import SwiftUI

extension AgentThread {
    var label: String {
        [title, name, koala == true ? "koala" : nil].lazy.compactMap { $0?.trimmingCharacters(in: .whitespacesAndNewlines) }
            .first { !$0.isEmpty } ?? "Untitled thread"
    }

    // An asking thread leads with its question, so the line below says whose it is and where.
    var headline: String { state == .asks ? asks.flatMap { $0.isEmpty ? nil : $0 } ?? label : label }

    var place: String {
        let tree = worktree ?? ""
        return tree.isEmpty ? machine : "\(tree) on \(machine)"
    }

    var detail: String {
        if state == .asks { return [name.flatMap { $0.isEmpty ? nil : $0 } ?? label, place].joined(separator: " · ") }
        if let away { return [project ?? "", away].filter { !$0.isEmpty }.joined(separator: " · ") }
        let count = helpers ?? 0
        let more = state == .failed ? "failed" : count > 0 ? (count == 1 ? "1 helper" : "\(count) helpers") : doing ?? ""
        return [project ?? "", machine, state == .idle ? "" : more].filter { !$0.isEmpty }.joined(separator: " · ")
    }

    func matches(_ query: String) -> Bool {
        query.isEmpty || [title, name, asks, doing, project, worktree, branch, machine, agent].contains {
            $0?.localizedStandardContains(query) == true
        }
    }

    func age(_ now: Date) -> TimeInterval? {
        guard let then = state == .working || state == .asks ? since ?? active : active ?? since, then > 0 else { return nil }
        return max(0, now.timeIntervalSince1970 - then)
    }
}

enum HomeSection: String, CaseIterable {
    case asks = "Needs you", working = "Working", unread = "Unread", earlier = "Earlier"

    // Helpers are counted on their parent, and only get a row of their own while they ask.
    static func all(_ threads: [AgentThread], machine: String? = nil, query: String = "") -> [(section: HomeSection, threads: [AgentThread])] {
        let shown = threads.filter {
            ($0.parent == nil || $0.state == .asks) && (machine == nil || $0.machine == machine) && $0.matches(query)
        }
        let recent = shown.enumerated().sorted {
            ($0.element.active ?? 0, -$0.offset) > ($1.element.active ?? 0, -$1.offset)
        }.map(\.element)
        return allCases.compactMap { section in
            let rows = recent.filter { section.holds($0.state) }
            return rows.isEmpty ? nil : (section, rows)
        }
    }

    // Why the list is empty, naming what hides the rest.
    static func empty(machine: String?, query: String, onlyAsks: Bool) -> String {
        let place = machine.map { " on \($0)" } ?? ""
        if !query.isEmpty { return "Nothing\(onlyAsks ? " that needs you" : "")\(place) matches “\(query)”" }
        if onlyAsks { return "Nothing needs you" + place }
        return machine == nil ? "No threads yet" : "No threads" + place
    }

    private func holds(_ state: AgentThread.State) -> Bool {
        switch self {
        case .asks: state == .asks
        case .working: state == .working
        case .unread: state == .unread
        case .earlier: state == .idle || state == .failed
        }
    }
}

enum Age {
    static func short(_ seconds: TimeInterval) -> String {
        switch Int(seconds) {
        case ..<60: "now"
        case ..<3600: "\(Int(seconds) / 60)m"
        case ..<86_400: "\(Int(seconds) / 3600)h"
        default: "\(Int(seconds) / 86_400)d"
        }
    }

    static func spoken(_ seconds: TimeInterval) -> String {
        seconds < 60 ? "just now" : Duration.seconds(seconds)
            .formatted(.units(allowed: [.days, .hours, .minutes], width: .wide, maximumUnitCount: 1, fractionalPart: .hide(rounded: .down)))
    }
}

struct HomeView<Account: View>: View {
    let chat: Chat
    let start: () -> Void
    let newKoala: () -> Void
    @ViewBuilder let account: Account
    @State private var machine: String?
    @State private var onlyAsks = false
    @State private var searching = false
    @State private var limiting = false
    @State private var query = ""
    @State private var shown = 30
    @FocusState private var typing: Bool
    @Environment(\.dynamicTypeSize) private var type

    private var threads: [AgentThread] { chat.list?.rows ?? [] }
    private var asking: Int { threads.count { $0.state == .asks } }

    var body: some View {
        VStack(spacing: 0) {
            header
            TimelineView(.everyMinute) { clock in
                ScrollView {
                    // Not lazy: a lazy stack can place its rows forever when the list changes while large text is scrolled.
                    // Every row in it is drawn at each change, so Earlier shows a part until asked for more.
                    VStack(alignment: .leading, spacing: 0) {
                        troubles
                        sections(clock.date)
                    }.padding(.bottom, 24)
                }
                .scrollDismissesKeyboard(.immediately)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { bar }
        .onChange(of: chat.list?.machines.map(\.name)) { _, names in
            if let machine, names?.contains(machine) != true { self.machine = nil }
        }
        .onChange(of: asking) { if asking == 0 { onlyAsks = false } }
        // Here and not on the line: the line goes when the link closes, as it does while the person is in Terminal.
        .sheet(isPresented: $limiting) { OpenKeyView(chat: chat) }
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 10) {
                koalas
                if !type.isAccessibilitySize { filter }
                Spacer(minLength: 0)
                Button { onlyAsks.toggle() } label: {
                    Image(systemName: "tray").roundButton(onlyAsks ? .amberSoft : .soft)
                        .overlay(alignment: .topTrailing) {
                            if asking > 0 {
                                Text(asking, format: .number).font(.system(size: 12, weight: .bold)).foregroundStyle(.white)
                                    .padding(.horizontal, 5).frame(minWidth: 19, minHeight: 19)
                                    .background(Color(red: 0.75, green: 0.38, blue: 0), in: Capsule())
                                    .offset(x: 1, y: -2)
                            }
                        }
                }
                .disabled(asking == 0)
                .accessibilityLabel(asking == 0 ? "Nothing needs you" : asking == 1 ? "1 thread needs you" : "\(asking) threads need you")
                .accessibilityHint("Shows only what needs you")
                .accessibilityAddTraits(onlyAsks ? .isSelected : [])
                account
            }
            if type.isAccessibilitySize { filter }
        }
        .buttonStyle(.plain).padding(.horizontal, 18).padding(.top, 4).padding(.bottom, 6)
    }

    private var koalas: some View {
        Menu {
            Section("koala") {
                ForEach(threads.filter { $0.koala == true }) { item in
                    Button { chat.open(item.thread) } label: {
                        Text(item.label)
                        Text("\(item.state.words) · \(item.machine)")
                    }
                }
            }
            Button("New koala", systemImage: "plus", action: newKoala)
        } label: {
            KoalaMark(size: 34).frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .disabled(!chat.canNavigate)
        .accessibilityLabel("koala’s conversations")
    }

    private var filter: some View {
        Menu {
            Picker("Machine", selection: $machine) {
                Text("All machines").tag(String?.none)
                ForEach(chat.list?.machines ?? []) { host in
                    Text(host.state == .ok ? host.name : "\(host.name) (\(host.state == .old ? "needs a newer mallee" : host.state.rawValue))")
                        .tag(String?.some(host.name))
                }
            }
        } label: {
            HStack(spacing: 6) {
                Text(machine ?? "All machines").sized(15, .semibold).lineLimit(type.isAccessibilitySize ? nil : 1)
                Image(systemName: "chevron.down").font(.system(size: 11, weight: .semibold))
            }
            .foregroundStyle(Color.ink).padding(.horizontal, 14).padding(.vertical, 6).frame(minHeight: 40)
            .background(Color.soft, in: Capsule()).frame(minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel("Machine: \(machine ?? "all machines")")
    }

    @ViewBuilder private var troubles: some View {
        if chat.showsOpenKey, let host = chat.machine?.host {
            let words = "This phone’s key can run any command on \(host). Limit it"
            Button { limiting = true } label: {
                Text(words + " ›").sized(14).foregroundStyle(Color.second).multilineTextAlignment(.leading)
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).padding(.horizontal, 20).contentShape(Rectangle())
            }
            .buttonStyle(.plain).accessibilityLabel(words)
        }
        if !chat.connected {
            trouble(chat.connecting ? "Connecting…" : "Not connected. This is the last list your machine sent.")
        }
        ForEach(chat.list?.machines ?? []) { host in
            if machine == nil || machine == host.name, let text = host.trouble { trouble(text) }
        }
    }

    private func trouble(_ text: String) -> some View {
        Label { Text(text).fixedSize(horizontal: false, vertical: true) } icon: { Image(systemName: "bolt.horizontal.circle") }
            .sized(14).foregroundStyle(Color.second).padding(.horizontal, 20).padding(.top, 8)
    }

    @ViewBuilder private func sections(_ now: Date) -> some View {
        let all = HomeSection.all(threads, machine: machine, query: query).filter { !onlyAsks || $0.section == .asks }
        if chat.list == nil {
            if chat.connected || chat.connecting {
                ProgressView("Reading your threads…").frame(maxWidth: .infinity).padding(.top, 120)
            }
        } else if all.isEmpty {
            VStack(spacing: 8) {
                Image("Mark").resizable().frame(width: 72, height: 72).accessibilityHidden(true)
                Text(HomeSection.empty(machine: machine, query: query, onlyAsks: onlyAsks)).sized(17, .semibold)
                if query.isEmpty && !onlyAsks && machine == nil { Text("Start one below.").sized(15).foregroundStyle(Color.second) }
            }
            .multilineTextAlignment(.center).frame(maxWidth: .infinity).padding(.horizontal, 20).padding(.top, 100)
        }
        let left = (chat.list?.machines ?? []).filter { machine == nil || $0.name == machine }.compactMap(\.left)
        ForEach(all, id: \.section) { section, rows in
            Text(section.rawValue).sized(13, .semibold)
                .foregroundStyle(section == .asks ? Color.amber : .second)
                .padding(.horizontal, 20).padding(.top, 16).padding(.bottom, 4)
                .accessibilityAddTraits(.isHeader)
            ForEach(section == .earlier ? Array(rows.prefix(shown)) : rows) { item in
                Button { chat.open(item.thread) } label: { ThreadRow(item: item, quiet: section == .earlier, now: now) }
                    .buttonStyle(.plain).disabled(!chat.canNavigate)
            }
            if section == .earlier && rows.count > shown {
                Button { shown += 30 } label: {
                    Text("Show more").sized(15, .semibold).foregroundStyle(Color.leaf)
                        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading).contentShape(Rectangle())
                }
                .buttonStyle(.plain).padding(.horizontal, 20).accessibilityHint("\(rows.count - shown) earlier threads are not shown")
            }
        }
        if !onlyAsks {
            ForEach(left, id: \.self) { Text($0).sized(13).foregroundStyle(Color.second).padding(.horizontal, 20).padding(.top, 8) }
        }
    }

    private var bar: some View {
        HStack(spacing: 10) {
            if searching {
                HStack(spacing: 10) {
                    Image(systemName: "magnifyingglass").accessibilityHidden(true)
                    TextField("Search threads", text: $query).focused($typing).submitLabel(.search)
                        .textInputAutocapitalization(.never).autocorrectionDisabled()
                }
                .sized(16).padding(.horizontal, 16).frame(minHeight: 52).floating(.rect(cornerRadius: 26))
            } else {
                Button(action: start) {
                    HStack(spacing: 10) {
                        Image(systemName: "plus").font(.system(size: 19, weight: .medium)).foregroundStyle(Color.ink).accessibilityHidden(true)
                        Text("Ask koala, or start a thread").sized(16).foregroundStyle(Color.second)
                            .multilineTextAlignment(.leading)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 16).padding(.vertical, 8).frame(minHeight: 52)
                    .floating(.rect(cornerRadius: 26)).contentShape(Rectangle())
                }
                .disabled(!chat.canNavigate)
            }
            Button {
                searching.toggle()
                query = ""
                typing = searching
            } label: {
                Image(systemName: searching ? "xmark" : "magnifyingglass").font(.system(size: 18, weight: .medium))
                    .frame(width: 52, height: 52).floating(.circle).contentShape(Circle())
            }
            .accessibilityLabel(searching ? "Close search" : "Search threads")
        }
        // The bar stays on screen, so it leaves room for the threads, as the system's own bars do.
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
        .buttonStyle(.plain).foregroundStyle(Color.ink)
        .padding(.horizontal, 14).padding(.top, 6).padding(.bottom, typing ? 8 : 0)
    }
}

private struct ThreadRow: View {
    let item: AgentThread
    let quiet: Bool
    let now: Date
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
        let large = type.isAccessibilitySize
        let asks = item.state == .asks
        HStack(alignment: .top, spacing: 12) {
            if !large { AgentLogo(item.agent).padding(.top, 3) }
            VStack(alignment: .leading, spacing: 0) {
                if large { HStack { AgentLogo(item.agent); Spacer(); state } }
                Text(item.headline).sized(16, quiet ? .regular : .semibold).foregroundStyle(Color.ink).lineLimit(large ? nil : 2)
                Text(item.detail).sized(14).foregroundStyle(Color.second).lineLimit(large ? nil : 1)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            if !large { state }
        }
        .padding(.vertical, asks ? 12 : 9).padding(.horizontal, asks ? 14 : 20)
        .background(asks ? Color.amberSoft : .clear, in: .rect(cornerRadius: 18))
        .padding(.horizontal, asks ? 14 : 0).padding(.vertical, asks ? 2 : 0)
        .contentShape(Rectangle())
        .accessibilityElement(children: .ignore)
        .accessibilityLabel([item.away == nil ? item.state.words : "Last seen", item.headline, item.detail.replacing(" · ", with: ", "), item.agent,
                             item.age(now).map(Age.spoken) ?? ""].filter { !$0.isEmpty }.joined(separator: ". "))
        .accessibilityHint("Opens the thread")
    }

    private var state: some View {
        HStack(spacing: 6) {
            StateMark(state: item.state)
            if item.state != .asks, let age = item.age(now) { Text(Age.short(age)).sized(13).foregroundStyle(Color.third) }
        }
        .frame(minHeight: 21)
    }
}
