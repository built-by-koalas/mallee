import SwiftUI

@main
struct MalleeApp: App {
    @State private var chat = Chat.launch()
    @State private var resume = true
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            ChatView(chat: chat)
                .onChange(of: phase, initial: true) {
                    if phase == .background {
                        resume = true
                        chat.suspend()
                    }
                    // Cancelling Face ID also returns to active. Reconnect only after a real background.
                    if phase == .active && resume {
                        resume = false
                        chat.connect()
                    }
                }
        }
    }
}

struct Grove: View {
    var size: CGFloat = 20
    var animated = false
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme

    static let onDark = strip(row: 0)
    static let onLight = strip(row: 1)

    private static func strip(row: Int) -> [CGImage] {
        guard let strip = UIImage(named: "Grove")?.cgImage else { return [] }
        return (0..<40).compactMap { i in
            strip.cropping(to: CGRect(x: i * 128, y: row * 128, width: 128, height: 128))
        }
    }

    var body: some View {
        TimelineView(.animation(minimumInterval: 0.1, paused: reduceMotion || !animated)) { context in
            let tick = Int(context.date.timeIntervalSinceReferenceDate * 10)
            let frames = scheme == .dark ? Self.onDark : Self.onLight
            if !frames.isEmpty {
                let index = animated && !reduceMotion ? tick % frames.count : 0
                Image(decorative: frames[index], scale: 1)
                    .interpolation(.high).resizable()
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
