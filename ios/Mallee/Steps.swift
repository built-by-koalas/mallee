import SwiftUI

struct Steps: View {
    let exchange: Exchange
    let chat: Chat
    let live: Bool
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            Button { expanded.toggle() } label: {
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    if let agent = chat.session?.agent, !agent.isEmpty {
                        AgentLogo(agent, size: 18).alignmentGuide(.firstTextBaseline) { $0[.bottom] - 3 }
                        Text(agent).fontWeight(.semibold).foregroundStyle(Color.ink)
                    }
                    Text(exchange.summary).multilineTextAlignment(.leading)
                    Image(systemName: expanded ? "chevron.down" : "chevron.right").font(.system(size: 11, weight: .semibold))
                }
                .sized(14).foregroundStyle(Color.second).frame(minHeight: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .padding(.vertical, -10)
            .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            if expanded {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(exchange.steps) { turn in
                        let status: Status = switch turn.status {
                        case "error", "rejected", "interrupted": .failed
                        case "" where live: .running
                        default: .done
                        }
                        let title = turn.text.isEmpty ? turn.subject ?? turn.name ?? turn.kind : turn.text
                        let detail = chat.transcript.detail(for: turn)
                        row(title, status: status, detail: detail == title ? nil : detail)
                    }
                }
                .background(alignment: .leading) {
                    Rectangle().fill(Color.softer).frame(width: 1.5).padding(.leading, 8)
                }
                .sized(15)
            }
        }
    }

    private enum Status: String { case done, running, failed }

    private func row(_ text: String, status: Status, detail: String? = nil) -> some View {
        HStack(spacing: 10) {
            Group {
                switch status {
                case .done: Image(systemName: "checkmark.circle").foregroundStyle(Color.running)
                case .running: ProgressView().controlSize(.small).tint(.running)
                case .failed: Image(systemName: "xmark.circle").foregroundStyle(Color.removed)
                }
            }
            .font(.body).frame(width: 18, height: 18).background(Color.page)
            .accessibilityLabel(status.rawValue)
            let parts = text.split(separator: "`", omittingEmptySubsequences: false)
            if parts.count == 3 && parts[2].isEmpty {
                Text(parts[0])
                Text(parts[1]).font(.system(.footnote, design: .monospaced))
                    .padding(.vertical, 1).padding(.horizontal, 6)
                    .background(Color.soft, in: RoundedRectangle(cornerRadius: 6))
            } else {
                Text(text)
            }
            Spacer(minLength: 0)
            if let detail {
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .foregroundStyle(Color.second)
        .padding(.vertical, 7)
        .accessibilityElement(children: .combine)
    }
}

// How long this turn has run, and what it does right now.
struct WorkingLine: View {
    let chat: Chat
    @ScaledMetric(relativeTo: .subheadline) private var mark = 20.0

    var body: some View {
        TimelineView(.everyMinute) { clock in
            let start = chat.session?.since.flatMap { $0 > 0 ? $0 : nil }
            let stopping = chat.session?.stopping == true
            let minutes = start.map { max(0, Int(clock.date.timeIntervalSince1970 - $0)) / 60 } ?? 0
            HStack(alignment: .top, spacing: 8) {
                Grove(size: min(mark, 42), animated: true)
                VStack(alignment: .leading, spacing: 2) {
                    Text((stopping ? "Stopping" : "Working") + (minutes > 0 ? " · \(minutes) min" : ""))
                    if let doing = chat.session?.doing, !doing.isEmpty { Text(doing).foregroundStyle(Color.second) }
                }
            }
            .sized(14).foregroundStyle(Color.second)
            .accessibilityElement(children: .combine)
        }
    }
}
