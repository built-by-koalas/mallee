import SwiftUI

@main
struct MalleeApp: App {
    @State private var chat = Chat.launch()
    @State private var notices = Notices()
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            ChatView(chat: chat)
                .onChange(of: phase, initial: true) { notices.moved(to: phase, chat) }
        }
    }
}

struct KoalaMark: View {
    enum Motion: Equatable { case still, idle, think }

    enum Strip: String, CaseIterable {
        case idle, think
        case smallIdle = "small-idle"
        case smallThink = "small-think"

        static func pick(size: CGFloat, motion: Motion) -> Strip {
            let small = size <= 48
            switch motion {
            case .still, .idle: return small ? .smallIdle : .idle
            case .think: return small ? .smallThink : .think
            }
        }
    }

    static let frameSide = 128
    static let frameInterval: TimeInterval = 0.05

    var size: CGFloat = 20
    var motion: Motion = .still
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var scheme
    @State private var onScreen = false

    private static var cache: [Strip: (dark: [CGImage], light: [CGImage])] = [:]

    static func frames(of strip: Strip, dark: Bool) -> [CGImage] {
        let pair: (dark: [CGImage], light: [CGImage])
        if let cached = cache[strip] {
            pair = cached
        } else {
            guard let image = UIImage(named: strip.rawValue)?.cgImage else { return [] }
            pair = (slice(image, row: 0), slice(image, row: 1))
            cache[strip] = pair
        }
        return dark ? pair.dark : pair.light
    }

    static func slice(_ image: CGImage, row: Int) -> [CGImage] {
        let side = frameSide
        guard (0...1).contains(row), image.height == side * 2, image.width >= side, image.width % side == 0 else { return [] }
        return (0..<(image.width / side)).compactMap { i in
            image.cropping(to: CGRect(x: i * side, y: row * side, width: side, height: side))
        }
    }

    private var moving: Bool { motion != .still && !reduceMotion && onScreen }

    var body: some View {
        let strip = Strip.pick(size: size, motion: motion)
        let frames = Self.frames(of: strip, dark: scheme == .dark)
        Group {
            if moving && frames.count > 1 {
                TimelineView(.animation(minimumInterval: Self.frameInterval)) { context in
                    let tick = max(0, Int(context.date.timeIntervalSinceReferenceDate / Self.frameInterval))
                    frame(frames[tick % frames.count])
                }
            } else if let first = frames.first {
                frame(first)
            }
        }
        .frame(width: size, height: size)
        .onAppear { onScreen = true }
        .onDisappear { onScreen = false }
        .accessibilityHidden(true)
    }

    private func frame(_ image: CGImage) -> some View {
        Image(decorative: image, scale: 1)
            .interpolation(.high).resizable()
    }
}
