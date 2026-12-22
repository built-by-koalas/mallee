import SwiftUI

// The colours of the approved phone design, light and dark.
extension Color {
    static let ink = pair(0x101513, 0xf2f5f3)
    static let second = pair(0x5d6763, 0xa3ada8)
    static let third = pair(0x98a19d, 0x6f7974, contrast: (0x5d6763, 0xa3ada8))
    static let line = pair(0xe6eae8, 0x222a27, contrast: (0x98a19d, 0x6f7974))
    static let page = pair(0xffffff, 0x0a0f0d)
    static let soft = pair(0xf2f5f3, 0x151c19)
    static let softer = pair(0xe9eeeb, 0x202825)
    static let field = pair(0xffffff, 0x151c19)
    static let leaf = pair(0x12805f, 0x78f4c7)
    static let onLeaf = pair(0xffffff, 0x06251b)
    static let leafSoft = pair(0xe3f5ee, 0x12332a)
    static let amber = pair(0xa35f00, 0xffc56b)
    static let amberSoft = pair(0xfdf1dc, 0x33260f)
    static let running = pair(0x1f9c7c, 0x5fe0b7)
    static let waiting = pair(0xe08a00, 0xe08a00)
    static let added = pair(0x12703f, 0x78dda5)
    static let addedSoft = pair(0xe4f6ec, 0x10291d)
    static let removed = pair(0xb3261e, 0xff9d94)
    static let removedSoft = pair(0xfdeae8, 0x3a1b18)

    private static func pair(_ light: UInt32, _ dark: UInt32, contrast: (UInt32, UInt32)? = nil) -> Color {
        Color(uiColor: UIColor { traits in
            let (light, dark) = traits.accessibilityContrast == .high ? contrast ?? (light, dark) : (light, dark)
            let hex = traits.userInterfaceStyle == .dark ? dark : light
            return UIColor(red: CGFloat(hex >> 16 & 255) / 255, green: CGFloat(hex >> 8 & 255) / 255,
                           blue: CGFloat(hex & 255) / 255, alpha: 1)
        })
    }
}

// The design's point sizes, still growing with Dynamic Type. Headings grow slower than reading text.
private struct Sized: ViewModifier {
    @ScaledMetric private var size: CGFloat
    private let weight: Font.Weight
    private let design: Font.Design

    init(_ size: CGFloat, _ weight: Font.Weight, _ design: Font.Design) {
        _size = ScaledMetric(wrappedValue: size, relativeTo: size >= 28 ? .largeTitle : size >= 20 ? .title2 : size >= 15 ? .body : .footnote)
        self.weight = weight
        self.design = design
    }

    func body(content: Content) -> some View {
        content.font(.system(size: size, weight: weight, design: design))
    }
}

extension View {
    func sized(_ size: CGFloat, _ weight: Font.Weight = .regular, _ design: Font.Design = .default) -> some View {
        modifier(Sized(size, weight, design))
    }

    // A 40 point circle that takes touches over 44.
    func roundButton(_ fill: Color = .soft) -> some View {
        font(.system(size: 17, weight: .medium)).foregroundStyle(Color.ink)
            .frame(width: 40, height: 40).background(fill, in: Circle())
            .frame(width: 44, height: 44).contentShape(Rectangle())
    }

    func floating(_ shape: some InsettableShape) -> some View {
        background(Color.field, in: shape).overlay(shape.strokeBorder(Color.line))
            .shadow(color: .black.opacity(0.08), radius: 12, y: 6)
    }
}

struct AgentLogo: View {
    static let known: Set<String> = ["agy", "claude", "codex", "grok", "opencode", "pi"]
    let agent: String
    @ScaledMetric private var scaledSize: CGFloat
    private let fixedSize: CGFloat?

    init(_ agent: String, size: CGFloat = 20, scaled: Bool = true) {
        self.agent = agent
        _scaledSize = ScaledMetric(wrappedValue: size, relativeTo: .largeTitle)
        self.fixedSize = scaled ? nil : size
    }

    var body: some View {
        let size = fixedSize ?? scaledSize
        Group {
            if Self.known.contains(agent) {
                Image("agent-" + agent).resizable()
            } else {
                Image(systemName: "terminal").resizable().scaledToFit().foregroundStyle(Color.second)
            }
        }
        .frame(width: size, height: size).clipShape(RoundedRectangle(cornerRadius: 4))
        .accessibilityHidden(true)
    }
}

// Always beside the state in words for VoiceOver, so it never speaks itself.
struct StateMark: View {
    let state: AgentThread.State

    var body: some View {
        Group {
            switch state {
            case .asks: RoundedRectangle(cornerRadius: 1.5).fill(Color.waiting).frame(width: 9, height: 9).rotationEffect(.degrees(45))
            case .working: Circle().fill(Color.running).frame(width: 8, height: 8)
            case .failed: Image(systemName: "xmark").font(.system(size: 11, weight: .bold)).foregroundStyle(Color.removed)
            case .unread, .idle: EmptyView()
            }
        }
        .accessibilityHidden(true)
    }
}

extension AgentThread.State {
    var words: String {
        switch self {
        case .asks: "Needs you"
        case .working: "Working"
        case .unread: "Unread"
        case .idle: "Done"
        case .failed: "Failed"
        }
    }
}
