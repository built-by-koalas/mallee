import SwiftUI

struct Steps: View {
    let exchange: Exchange
    let chat: Chat
    let live: Bool
    @State private var expanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            if live {
                HStack(spacing: 6) {
                    Grove(animated: true).frame(width: 24, height: 24)
                    Text(chat.session?.stopping == true ? "Stopping" : "Working").fontWeight(.medium)
                }
                .accessibilityElement(children: .combine)
            } else {
                Button { expanded.toggle() } label: {
                    HStack(spacing: 6) {
                        let count = exchange.steps.count
                        Text(count == 1 ? "1 step" : "\(count) steps")
                            .fontWeight(.medium)
                        Image(systemName: expanded ? "chevron.down" : "chevron.right")
                            .font(.caption2).foregroundStyle(.secondary)
                    }
                    .frame(minHeight: 44).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .padding(.vertical, -10)
                .accessibilityValue(expanded ? "Expanded" : "Collapsed")
            }
            if live || expanded {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(exchange.steps) { turn in
                        let status: Status = switch turn.status {
                        case "error", "rejected", "interrupted": .failed
                        case "" where live: .running
                        default: .done
                        }
                        let title = turn.text.isEmpty ? turn.subject ?? turn.name ?? turn.kind : turn.text
                        let detail = turn.stepDetail(in: chat.windows)
                        row(title, status: status, detail: detail == title ? nil : detail)
                    }
                    if live {
                        if let doing = chat.session?.doing, !doing.isEmpty, exchange.steps.last?.text != doing {
                            row(doing, status: .running)
                        }
                    }
                }
                .background(alignment: .leading) {
                    Rectangle().fill(Color(uiColor: .systemGray5)).frame(width: 1.5).padding(.leading, 8)
                }
            }
        }
        .font(.subheadline)
    }

    private enum Status: String { case done, running, failed }

    private func row(_ text: String, status: Status, detail: String? = nil) -> some View {
        HStack(spacing: 10) {
            Group {
                switch status {
                case .done: Image(systemName: "checkmark.circle").foregroundStyle(.green)
                case .running: ProgressView().controlSize(.small).tint(.mint)
                case .failed: Image(systemName: "xmark.circle").foregroundStyle(.red)
                }
            }
            .font(.body).frame(width: 18, height: 18).background(Color(uiColor: .systemBackground))
            .accessibilityLabel(status.rawValue)
            let parts = text.split(separator: "`", omittingEmptySubsequences: false)
            if parts.count == 3 && parts[2].isEmpty {
                Text(parts[0])
                Text(parts[1]).font(.system(.footnote, design: .monospaced))
                    .padding(.vertical, 1).padding(.horizontal, 6)
                    .background(Color(uiColor: .systemGray6), in: RoundedRectangle(cornerRadius: 6))
            } else {
                Text(text)
            }
            Spacer(minLength: 0)
            if let detail {
                Text(detail).font(.footnote).foregroundStyle(.secondary)
            }
        }
        .foregroundStyle(.primary.opacity(0.76))
        .padding(.vertical, 7)
        .accessibilityElement(children: .combine)
    }
}
