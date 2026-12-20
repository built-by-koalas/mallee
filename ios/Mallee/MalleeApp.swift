import SwiftUI

@main
struct MalleeApp: App {
    @State private var chat = Chat()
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

    static let frames: [CGImage] = {
        guard let strip = UIImage(named: "Grove")?.cgImage else { return [] }
        return (0..<40).compactMap { i in
            strip.cropping(to: CGRect(x: i * 64, y: 0, width: 64, height: 64))
        }
    }()

    var body: some View {
        TimelineView(.animation(minimumInterval: 0.1, paused: reduceMotion || !animated)) { context in
            let tick = Int(context.date.timeIntervalSinceReferenceDate * 10)
            if !Self.frames.isEmpty {
                let index = animated && !reduceMotion ? tick % Self.frames.count : 0
                Image(decorative: Self.frames[index], scale: 1)
                    .interpolation(.none).resizable()
            }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }
}
