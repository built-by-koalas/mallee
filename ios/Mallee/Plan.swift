import SwiftUI

struct ThreadPlan: Decodable, Equatable {
    struct Step: Decodable, Hashable {
        var n: Int?         // absent for a plain line of a plan that has no steps
        let line: String    // exactly as in the plan. A comment names its step by it.
        let text: String
    }
    let version: String
    var agent: String?
    var started: Bool?
    var title: String?
    let markdown: String
    let steps: [Step]

    enum Part: Equatable { case prose(String), step(Step) }

    func step(_ line: String) -> Step? {
        parts.lazy.compactMap { if case .step(let step) = $0 { step } else { nil } }.first { $0.line == line }
    }

    // The plan in its own order, with each step where its line stands. Nothing the host sent is dropped.
    // Without steps every line can take a comment.
    var parts: [Part] {
        let lines = markdown.split(omittingEmptySubsequences: false) { $0 == "\n" || $0 == "\r\n" }
        if steps.isEmpty {
            var code = false
            return lines.filter { !$0.allSatisfy(\.isWhitespace) }.map { line in
                let fence = line.hasPrefix("```") || line.hasPrefix("~~~")
                if fence { code.toggle() }
                let words = line.drop { $0 == "#" }.replacing("**", with: "").replacing("`", with: "").trimmingCharacters(in: .whitespaces)
                return .step(Step(line: String(line), text: fence || code || words.isEmpty ? String(line) : words))
            }
        }
        var parts: [Part] = [], prose: [Substring] = [], left = steps[...]
        func flush() {
            let text = prose.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
            if !text.isEmpty { parts.append(.prose(text)) }
            prose = []
        }
        for line in lines {
            if let step = left.first, step.line == line {
                flush()
                parts.append(.step(step))
                left.removeFirst()
            } else if prose.isEmpty && parts.isEmpty, let title, line == "# " + title {
                continue // The heading is drawn above.
            } else { prose.append(line) }
        }
        flush()
        return parts + left.map(Part.step)
    }
}

struct PlanComment: Encodable, Equatable {
    let thread: String
    let version: String
    let line: String
    let text: String
}

struct PlanStart: Encodable {
    let thread: String
    let version: String
}

struct PlanView: View {
    let chat: Chat
    let thread: String
    let close: () -> Void
    @State private var plan: ThreadPlan?
    @State private var chosen: ThreadPlan.Step?
    @State private var comment = ""
    @State private var waiting: String? // the line of a comment that came back before the plan was read
    @State private var said: String?
    @State private var changed = false
    @State private var busy = false
    @FocusState private var typing: Bool
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
        VStack(spacing: 0) {
            PageHeader(title: "Plan", detail: [plan?.title ?? "", plan?.agent ?? ""].filter { !$0.isEmpty }.joined(separator: " · "), back: close) {
                Button { start() } label: {
                    Text(plan?.started == true ? "Started" : "Start").sized(15, .semibold)
                        .foregroundStyle(canStart ? Color.onLeaf : .second).padding(.horizontal, 14).frame(minHeight: 40)
                        .background(canStart ? Color.leaf : .soft, in: Capsule()).frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain).disabled(!canStart).accessibilityHint("Tells the agent to begin this plan")
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    if let plan { content(plan) } else if said == nil { ProgressView("Reading the plan…").frame(maxWidth: .infinity).padding(.top, 120) }
                }
                .padding(.horizontal, 20).padding(.top, 12).padding(.bottom, 24).frame(maxWidth: .infinity, alignment: .leading)
            }
            .scrollDismissesKeyboard(.interactively)
            if let said { Notice(text: said, action: changed || plan == nil ? "Try again" : nil) { Task { await load() } } }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) { if let chosen { commentBar(chosen) } }
        .foregroundStyle(Color.ink)
        .task(id: chat.connected) { if chat.connected && plan == nil { await load() } }
        // It was taken, and then the agent could not be given it. Not while its own request ends, which clears the field.
        .onChange(of: busy ? nil : chat.returned, initial: true) {
            guard !busy, let returned = chat.returned, returned.comment.thread == thread else { return }
            let back = returned.comment
            chat.returned = nil
            chat.notice = nil
            comment = comment.isEmpty ? back.text : back.text + "\n" + comment
            if chosen == nil { chosen = plan?.step(back.line) }
            waiting = chosen == nil ? back.line : nil
            said = "Comment not sent. " + returned.reason
        }
        // The agent asks again once it has worked a comment in.
        .onChange(of: approval) { if approval != nil { Task { await load() } } }
    }

    private var approval: String? { chat.session?.asks.flatMap { $0.plan == true ? $0.id : nil } }
    private var canStart: Bool { plan != nil && plan?.started != true && !busy && !changed && chat.connected }

    @ViewBuilder private func content(_ plan: ThreadPlan) -> some View {
        if let title = plan.title, !title.isEmpty, !plan.steps.isEmpty {
            Text(title).sized(23, .bold).accessibilityAddTraits(.isHeader).padding(.bottom, 6)
        }
        ForEach(plan.parts.enumerated(), id: \.offset) { _, part in
            switch part {
            case .prose(let text): Reply(text: text).padding(.vertical, 6)
            case .step(let step):
                let on = chosen == step
                Button {
                    chosen = on ? nil : step
                    typing = !on
                } label: {
                    HStack(alignment: .firstTextBaseline, spacing: 10) {
                        if let n = step.n { Text(n, format: .number).sized(16, .medium).foregroundStyle(Color.third) }
                        Text(step.text).sized(16, step.n == nil && step.line.hasPrefix("#") ? .semibold : .regular).lineSpacing(3).multilineTextAlignment(.leading)
                        Spacer(minLength: 0)
                    }
                    .padding(.horizontal, 10).padding(.vertical, 8).frame(minHeight: 44)
                    .background(on ? Color.leafSoft : .clear, in: .rect(cornerRadius: 12)).contentShape(Rectangle())
                }
                .buttonStyle(.plain).padding(.horizontal, -10)
                .accessibilityLabel((step.n.map { "Step \($0). " } ?? "") + step.text).accessibilityHint(step.n == nil ? "Comment on this line" : "Comment on this step")
                .accessibilityAddTraits(on ? .isSelected : [])
            }
        }
    }

    private func commentBar(_ step: ThreadPlan.Step) -> some View {
        let hint = step.n.map { "Comment on step \($0)" } ?? "Comment on this line"
        return VStack(alignment: .leading, spacing: 10) {
            Text(step.text).sized(14).foregroundStyle(Color.second).lineLimit(type.isAccessibilitySize ? 2 : 3)
                .padding(.leading, 13).overlay(alignment: .leading) { Color.running.frame(width: 3) }
            HStack(alignment: .bottom, spacing: 10) {
                TextField(hint, text: $comment, prompt: Text(hint).foregroundStyle(Color.second), axis: .vertical).sized(17).lineLimit(1...4)
                    .focused($typing).frame(minHeight: 44)
                Button { send(step) } label: {
                    Image(systemName: "arrow.up").font(.system(size: 17, weight: .semibold)).foregroundStyle(Color.onLeaf)
                        .frame(width: 36, height: 36).background(Color.leaf, in: Circle()).frame(width: 44, height: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain).accessibilityLabel("Send comment")
                .disabled(busy || changed || !chat.connected || comment.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(.horizontal, 18).padding(.top, 16).padding(.bottom, 8)
        .background {
            UnevenRoundedRectangle(topLeadingRadius: 28, topTrailingRadius: 28).fill(Color.page).ignoresSafeArea()
                .shadow(color: .black.opacity(0.12), radius: 20, y: -6)
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility3)
    }

    private func load() async {
        busy = true
        defer { busy = false }
        do {
            guard case .plan(let found) = try await chat.call(.plan, ThreadID(thread: thread)) else { throw ConnectionError.unreadable }
            // Words already typed stay, on the same step if the plan still has it.
            if let line = chosen?.line ?? waiting { chosen = found.step(line) }
            let back = waiting == nil ? "" : said ?? ""
            waiting = nil
            let new = plan != nil && plan?.version != found.version
            let words = [back, new ? "The plan changed." : "", changed ? "Nothing was sent." : "", new ? "This is the new one." : "",
                         chosen == nil && !comment.isEmpty ? "Choose a line for your comment." : ""].filter { !$0.isEmpty }
            plan = found
            changed = false
            said = words.isEmpty ? nil : words.joined(separator: " ")
            // A finger already on its way to Start must not start a plan nobody has read.
            if new { try? await Task.sleep(for: .milliseconds(600)) }
        } catch { said = error.localizedDescription }
    }

    private func send(_ step: ThreadPlan.Step) {
        guard let plan else { return }
        let text = comment.trimmingCharacters(in: .whitespacesAndNewlines)
        act(.planComment, PlanComment(thread: thread, version: plan.version, line: step.line, text: text)) {
            comment = ""
            chosen = nil
            typing = false
            said = "Comment sent."
        }
    }

    private func start() {
        guard canStart, let plan else { return }
        act(.planStart, PlanStart(thread: thread, version: plan.version), then: close)
    }

    private func act(_ method: Method, _ params: some Encodable, then done: @escaping () -> Void) {
        busy = true
        said = nil
        Task {
            defer { busy = false }
            do {
                _ = try await chat.call(method, params)
                done()
            } catch let refused as Refused where refused.code == .changed {
                changed = true
                await load() // Its file alone can change, and nothing tells the phone.
            } catch { said = error.localizedDescription }
        }
    }
}

struct PageHeader<Trailing: View>: View {
    let title: String
    let detail: String
    let back: () -> Void
    @ViewBuilder let trailing: Trailing
    @Environment(\.dynamicTypeSize) private var type

    var body: some View {
        HStack(spacing: 8) {
            Button(action: back) { Image(systemName: "chevron.left").roundButton() }.buttonStyle(.plain).accessibilityLabel("Back to the thread")
            VStack(alignment: .leading, spacing: 0) {
                Text(title).sized(16, .semibold).accessibilityAddTraits(.isHeader)
                if !detail.isEmpty { Text(detail).sized(13).foregroundStyle(Color.second) }
            }
            .lineLimit(type.isAccessibilitySize ? 3 : 1).frame(maxWidth: .infinity, alignment: .leading)
            trailing
        }
        .dynamicTypeSize(...DynamicTypeSize.accessibility1).padding(.horizontal, 18).padding(.top, 4).padding(.bottom, 8)
    }
}

struct Notice: View {
    let text: String
    var action: String?
    var act: () -> Void = {}

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack { words; Spacer(); button }
            VStack(alignment: .leading) { words; button }
        }
        .padding(.horizontal, 20).padding(.vertical, 8).frame(maxWidth: .infinity, alignment: .leading)
    }

    private var words: some View { Text(text).sized(14).foregroundStyle(Color.amber) }
    @ViewBuilder private var button: some View {
        if let action { Button(action: act) { Text(action).sized(14, .semibold).foregroundStyle(Color.leaf).frame(minHeight: 44) } }
    }
}
