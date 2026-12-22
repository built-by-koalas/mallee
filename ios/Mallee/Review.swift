import SwiftUI

struct ThreadReview: Decodable, Equatable {
    let added: Int
    let removed: Int
    let files: Int
    let stops: [Stop]
    var cut: Bool?

    struct Stop: Decodable, Equatable {
        let title: String
        var why: String?
        let file: String
        let added: Int
        let removed: Int
        let rows: [Row]
        var findings: [Finding]?

        // What the agent can be asked to fix.
        var open: [Finding] { (findings ?? []).filter { $0.state == .open && $0.fixable != false && !file.isEmpty } }
    }

    struct Row: Decodable, Equatable {
        enum Kind: String, Decodable { case same, add, del, skip }
        let kind: Kind
        var old: Int?
        var new: Int?
        let text: String

        var line: Int? { kind == .del ? old : new ?? old }
        var words: String {
            let code = Plain.string(text.replacing("\t", with: "    "))
            let place = line.map { "line \($0): " } ?? ""
            return switch kind {
            case .same: place + code
            case .add: "Added " + place + code
            case .del: "Removed " + place + code
            case .skip: code.isEmpty ? "Unchanged lines" : code
            }
        }
    }

    struct Finding: Decodable, Equatable, Identifiable {
        enum State: String, Decodable { case open, addressed, resolved }
        let id: String
        let by: String
        var agent: String?
        let severity: String
        let text: String
        var line: Int?
        let state: State
        var fixable: Bool? // a note or a question is not
    }
}

struct Fix: Encodable {
    let thread: String
    let findings: [String]
}

struct ReviewView: View {
    let chat: Chat
    let thread: String
    let agent: String
    let close: () -> Void
    @State private var review: ThreadReview?
    @State private var at = 0
    @State private var asked = Set<String>()
    @State private var said: String?
    @State private var busy = false
    @State private var changed = false
    @Environment(\.dynamicTypeSize) private var type
    @Environment(\.accessibilityReduceMotion) private var still

    private var stop: ThreadReview.Stop? { review.flatMap { $0.stops.indices.contains(at) ? $0.stops[at] : nil } }
    private var wanted: [String] { (stop?.open ?? []).map(\.id).filter { !asked.contains($0) } }

    var body: some View {
        VStack(spacing: 0) {
            let files = review.map { $0.files == 1 ? "1 file" : "\($0.files) files" }
            PageHeader(title: "Review", detail: [chat.session?.title ?? "", files ?? ""].filter { !$0.isEmpty }.joined(separator: " · "), back: close) {
                if let review {
                    Changes(added: review.added, removed: review.removed).sized(14, .semibold)
                        .padding(.horizontal, 14).frame(minHeight: 40).background(Color.soft, in: Capsule())
                }
            }
            ScrollViewReader { scroll in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: 0) {
                        if let review, let stop { content(review, stop).id("top") }
                        else if review != nil { Text("Nothing to review here.").sized(16).foregroundStyle(Color.second).padding(.top, 80).frame(maxWidth: .infinity) }
                        else if said == nil { ProgressView("Reading the change…").frame(maxWidth: .infinity).padding(.top, 120) }
                    }
                    .padding(.horizontal, 20).padding(.bottom, 24)
                }
                .onChange(of: at) { scroll.scrollTo("top", anchor: .top) }
            }
            if let said { Notice(text: said, action: changed || review == nil ? "Try again" : nil) { Task { await load() } } }
            if let review, stop != nil { foot(review) }
        }
        .foregroundStyle(Color.ink)
        .task(id: chat.connected) { if chat.connected && review == nil { await load() } }
    }

    private func content(_ review: ThreadReview, _ stop: ThreadReview.Stop) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            Group {
                if review.stops.count <= 12 {
                    HStack(spacing: 4) {
                        ForEach(review.stops.indices, id: \.self) { i in Capsule().fill(i <= at ? Color.running : .softer).frame(height: 4) }
                    }
                } else { ProgressView(value: Double(at + 1), total: Double(review.stops.count)).tint(.running) }
            }
            .padding(.vertical, 8).accessibilityHidden(true)
            HStack {
                Text("Stop \(at + 1) of \(review.stops.count)").sized(13, .semibold).foregroundStyle(Color.second)
                Spacer()
                if at > 0 {
                    Button { move(-1) } label: { Text("Previous").sized(13, .semibold).foregroundStyle(Color.leaf).frame(minWidth: 44, minHeight: 44).contentShape(Rectangle()) }
                        .buttonStyle(.plain).padding(.vertical, -12).accessibilityLabel("Previous stop")
                }
            }
            Text(stop.title).sized(21, .bold).padding(.top, 2).accessibilityAddTraits(.isHeader)
            if let why = stop.why, !why.isEmpty { Text(why).sized(15).lineSpacing(2).foregroundStyle(Color.second).padding(.top, 4) }
            card(stop).padding(.top, 14)
            if review.cut == true {
                Text("Some lines were left out. The whole change is on \(chat.session?.machine ?? "the machine").")
                    .sized(14).foregroundStyle(Color.amber).padding(.top, 10)
            }
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private func card(_ stop: ThreadReview.Stop) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            let path = stop.file.split(separator: "/")
            let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
            layout {
                Text(path.last.map(String.init) ?? stop.file).sized(15, .semibold)
                Text(path.dropLast().joined(separator: "/")).sized(13).foregroundStyle(Color.second)
                if !type.isAccessibilitySize { Spacer(minLength: 0) }
                Changes(added: stop.added, removed: stop.removed).sized(13, .semibold)
            }
            .padding(.horizontal, 14).padding(.vertical, 11)
            Color.line.frame(height: 1)
            ForEach(stop.rows.enumerated(), id: \.offset) { _, row in line(row) }
            ForEach(stop.findings ?? []) { finding($0) }
        }.card()
    }

    // Long lines wrap, so none is cut or needs a sideways scroll.
    private func line(_ row: ThreadReview.Row) -> some View {
        let (back, number): (Color, Color) = switch row.kind {
        case .add: (.addedSoft, .added)
        case .del: (.removedSoft, .removed)
        case .same: (.clear, .third)
        case .skip: (.soft, .third)
        }
        return HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text(row.kind == .skip ? "⋯" : row.line.map(String.init) ?? "").foregroundStyle(number).frame(minWidth: 26, alignment: .trailing)
            Text(Plain.shown(row.text.replacing("\t", with: "    "))).foregroundStyle(row.kind == .skip ? Color.second : .ink)
                .frame(maxWidth: .infinity, alignment: .leading)
        }
        .sized(12.5, .medium, .monospaced).padding(.vertical, 2).padding(.trailing, 12).background(back)
        .accessibilityElement(children: .ignore).accessibilityLabel(row.words).accessibilityAddTraits(.isStaticText)
    }

    private func finding(_ item: ThreadReview.Finding) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(alignment: .leading)) : AnyLayout(HStackLayout(spacing: 7))
            layout {
                AgentLogo(item.agent ?? "", size: 16)
                Text(item.by).fontWeight(.semibold)
                Text(item.severity).fontWeight(.semibold).foregroundStyle(Color.amber)
                if let line = item.line { Text("line \(line)").foregroundStyle(Color.second) }
                if item.state != .open { Text(item.state.rawValue).foregroundStyle(Color.second) }
                else if asked.contains(item.id) { Text("sent").foregroundStyle(Color.second) }
            }
            Text(item.text).fixedSize(horizontal: false, vertical: true)
        }
        .sized(14).padding(.horizontal, 14).padding(.vertical, 12).frame(maxWidth: .infinity, alignment: .leading)
        .background(item.state == .open ? Color.amberSoft : .soft).accessibilityElement(children: .combine)
    }

    private func foot(_ review: ThreadReview) -> some View {
        let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            if !(stop?.open ?? []).isEmpty {
                WideButton(wanted.isEmpty ? "Sent to \(agent)" : "Ask \(agent) to fix") { fix() }.disabled(wanted.isEmpty || busy || changed || !chat.connected)
            }
            if at + 1 < review.stops.count { WideButton("Next stop", main: true) { move(1) } } else { WideButton("Done", main: true, action: close) }
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility2).padding(.horizontal, 14).padding(.top, 8)
    }

    private func move(_ by: Int) {
        said = nil
        if still { at += by } else { withAnimation(.easeOut(duration: 0.2)) { at += by } }
        AccessibilityNotification.ScreenChanged().post()
    }

    private func load() async {
        do {
            guard case .review(let found) = try await chat.call(.review, ThreadID(thread: thread)) else { throw ConnectionError.unreadable }
            // Findings of the stop that was open may be settled by now: the same place, as it is now.
            let words = !changed ? "" : "The review changed. Nothing was sent. This is the new one."
            review = found
            at = min(at, max(found.stops.count - 1, 0))
            changed = false
            said = words.isEmpty ? nil : words
        } catch { said = error.localizedDescription }
    }

    private func fix() {
        let findings = wanted
        busy = true
        said = nil
        Task {
            defer { busy = false }
            do {
                _ = try await chat.call(.fix, Fix(thread: thread, findings: findings))
                asked.formUnion(findings)
            } catch let refused as Refused where refused.code == .changed {
                changed = true
                await load()
            } catch { said = error.localizedDescription }
        }
    }
}
