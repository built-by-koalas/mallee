import LocalAuthentication
import SwiftUI
import UserNotifications

// Local notifications only. They come while the app still holds its link: on screen elsewhere, or in the short time iOS
// gives after leaving. A background refresh could not help: the SSH key opens only with the person there.
@MainActor final class Notices: NSObject, @MainActor UNUserNotificationCenterDelegate {
    enum News: Equatable { case asks(AgentThread), done(AgentThread) }

    private let center = UNUserNotificationCenter.current()
    private let add: (UNNotificationRequest) -> Void
    private weak var chat: Chat?
    private var last: [AgentThread] = []
    private var away = false
    private var resume = true
    private var tapped = false
    // The thread opened to read a question's command, and the one that was on screen before it.
    private var peek: (thread: String, before: String?)?
    private var time = UIBackgroundTaskIdentifier.invalid

    init(add: @escaping (UNNotificationRequest) -> Void = { UNUserNotificationCenter.current().add($0) }) {
        self.add = add
        super.init()
        center.delegate = self
        let options: UNNotificationActionOptions = [.authenticationRequired, .foreground]
        center.setNotificationCategories([UNNotificationCategory(identifier: "run", actions: [
            UNNotificationAction(identifier: "deny", title: "Don’t run", options: options),
            UNNotificationAction(identifier: "once", title: "Run once", options: options)
        ], intentIdentifiers: [], hiddenPreviewsBodyPlaceholder: "A command needs your OK", options: [])])
    }

    func moved(to phase: ScenePhase, _ chat: Chat) {
        self.chat = chat
        chat.heard = { [weak self] in self?.heard() }
        switch phase {
        case .background:
            away = true
            tapped = false
            chat.watched = false
            last = chat.list?.rows ?? []
            guard chat.connected, chat.hasHome else { return leave() }
            time = UIApplication.shared.beginBackgroundTask { [weak self] in self?.leave() }
            Task {
                // With notifications off there is no reason to stay.
                if await center.notificationSettings().authorizationStatus != .authorized, away { leave() }
            }
        case .active:
            away = false
            chat.watched = true
            rest()
            if resume {
                resume = false
                chat.connect()
            } else if let peek {
                Task {
                    try? await Task.sleep(for: .milliseconds(300)) // A tapped notification says where to go first.
                    if !tapped, chat.thread == peek.thread { if let before = peek.before { chat.open(before) } else { chat.home() } }
                }
            }
            peek = nil
        default: break // Face ID also makes the app inactive. Only a real background counts.
        }
    }

    private func leave() {
        resume = true
        chat?.suspend()
        if let peek, let chat, chat.thread == peek.thread { chat.visit(peek.before) }
        peek = nil
        rest()
    }

    private func rest() {
        guard time != .invalid else { return }
        UIApplication.shared.endBackgroundTask(time)
        time = .invalid
    }

    // Threads that began to ask or stopped working. A machine that went away is neither.
    static func news(from old: [AgentThread], to new: [AgentThread]) -> [News] {
        let before = Dictionary(old.map { ($0.thread, $0) }) { first, _ in first }
        return new.compactMap { item in
            guard item.away == nil else { return nil }
            let was = before[item.thread]
            if item.state == .asks { return was?.state == .asks && was?.asks == item.asks ? nil : .asks(item) }
            return was?.state == .working && was?.away == nil && item.state != .working && item.parent == nil ? .done(item) : nil
        }
    }

    // What an approval has to show: who asks and on which machine, then the exact command and its folder.
    // A lock screen has one short line for the first and a few for the rest. Unless all of it is known and
    // whole there, nothing can be approved from it.
    static func approvable(_ question: Question) -> (by: String, body: String)? {
        guard case .run = question.buttons, let command = question.command, let cwd = question.cwd, !cwd.isEmpty,
              let machine = question.machine, !machine.isEmpty else { return nil }
        let asker = [question.asked_by?.name ?? "", question.asked_by?.agent ?? ""].filter { !$0.isEmpty }
        let by = (asker + [machine]).joined(separator: " · ")
        guard !asker.isEmpty, by.count <= 40, command.count + cwd.count <= 120,
              [by, command, cwd].allSatisfy({
                  // Right-to-left letters would be drawn in another order than the machine reads them.
                  !$0.contains("\n") && Plain.string($0) == $0 && !$0.unicodeScalars.contains(where: Plain.isRightToLeft)
              }) else { return nil }
        return (by, "\(command)\nin \(cwd)")
    }

    // Shown above the passcode, and where the system shows a reason with Face ID or Touch ID.
    static func reason(_ question: Question) -> String {
        "Run once on \(question.machine ?? "the machine"), in \(question.cwd ?? "its folder"): \(question.command ?? "")"
    }

    private func heard() {
        guard away, let chat else { return }
        let rows = chat.list?.rows ?? []
        let news = Self.news(from: last, to: rows)
        last = rows
        for item in news {
            switch item {
            case .done(let thread):
                post(thread.thread, title: thread.label + (thread.state == .failed ? " failed" : " is done"))
            case .asks(let thread):
                // The open thread can tell its question before the list does. The fuller notice stays.
                if thread.thread == chat.thread, let told, chat.session?.asks.flatMap({ Shown($0) }) == told { continue }
                // Not what it asks: that can hold a command, and whatever secret is in it.
                post(thread.thread, title: thread.label + " needs you")
                rang.insert(thread.thread)
                if chat.thread != thread.thread, peek == nil, chat.canNavigate, chat.draft.isEmpty {
                    peek = (thread.thread, chat.thread)
                    chat.open(thread.thread)
                }
            }
        }
        // The command arrives with the thread. It takes the place of the plain notice.
        if let id = chat.thread, let ask = chat.session?.asks, let asked = Shown(ask), let shown = Self.approvable(ask), told != asked {
            told = asked
            // The agent’s own words can be long, and would push the command out of sight.
            post(id, title: "Needs your OK", subtitle: shown.by, body: shown.body, asking: asked, sound: rang.remove(id) == nil)
        }
    }
    private var told: Shown?
    // Threads whose plain notice made its sound. The one that takes its place is silent.
    private var rang = Set<String>()

    private func post(_ thread: String, title: String, subtitle: String = "", body: String = "", asking: Shown? = nil, sound: Bool = true) {
        let content = UNMutableNotificationContent()
        content.title = Plain.string(title)
        content.subtitle = Plain.string(subtitle)
        content.body = Plain.string(body)
        content.sound = sound ? .default : nil
        content.threadIdentifier = thread
        content.userInfo = ["thread": thread]
        if let asking {
            content.categoryIdentifier = "run"
            content.userInfo.merge(["request": asking.request, "command": asking.command, "cwd": asking.cwd]) { $1 }
        }
        add(UNNotificationRequest(identifier: thread, content: content, trigger: nil))
    }

    // Not the async form: that one tells UIKit it is done from a background thread, and UIKit then ends the app.
    func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse, withCompletionHandler done: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        guard let thread = info["thread"] as? String else { return done() }
        let action = response.actionIdentifier, shown = Shown(info)
        Task {
            await act(action, thread: thread, shown: shown)
            done()
        }
    }

    // What a notification asked for. Two approvals can share a request, so the command itself is part of it.
    struct Shown: Equatable {
        let request, command, cwd: String

        init?(_ info: [AnyHashable: Any]) {
            guard let request = info["request"] as? String, let command = info["command"] as? String, let cwd = info["cwd"] as? String else { return nil }
            (self.request, self.command, self.cwd) = (request, command, cwd)
        }

        init?(_ question: Question) {
            guard let request = question.request, let command = question.command, let cwd = question.cwd else { return nil }
            (self.request, self.command, self.cwd) = (request, command, cwd)
        }
    }

    func act(_ action: String, thread: String, shown: Shown?, confirm: (String) async -> Bool = Notices.confirm) async {
        guard let chat else { return }
        tapped = true
        guard action == "once" || action == "deny", let shown else { return await go(to: thread, chat) }
        let asked = Self.choice(action, chat, thread, shown)?.0
        var allowed = asked != nil
        if let asked, action == "once" { allowed = await confirm(Self.reason(asked)) }
        // Face ID takes a moment. What was asked is looked at again after it.
        if allowed, let (question, target, n) = Self.choice(action, chat, thread, shown) {
            chat.answer(question, target: target, choices: [n])
            if chat.answering { return }
        }
        await go(to: thread, chat)
        chat.notice = "Nothing was sent. Look at the question and answer it here."
    }

    // Something may still be on its way. The link carries one move at a time. UIKit waits for this, so not for long.
    private func go(to thread: String, _ chat: Chat) async {
        let end = ContinuousClock.now + .seconds(5)
        while chat.connected && !chat.canNavigate && .now < end { try? await Task.sleep(for: .milliseconds(100)) }
        chat.visit(thread)
    }

    // Only the very question the notification showed, on the thread it named, over a link that is still up.
    private static func choice(_ action: String, _ chat: Chat, _ thread: String, _ shown: Shown) -> (Question, KoalaTarget, Int)? {
        guard chat.canSend, chat.thread == thread, let question = chat.session?.asks, let target = chat.session?.target,
              Shown(question) == shown, approvable(question) != nil, case .run(let once, let deny, _) = question.buttons else { return nil }
        return (question, target, action == "once" ? once : deny)
    }

    static func confirm(_ reason: String) async -> Bool {
        (try? await LAContext().evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason)) == true
    }
}

struct NoticesView: View {
    @State private var status: UNAuthorizationStatus?
    @Environment(\.openURL) private var openURL
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var phase

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Notifications").sized(28, .bold).accessibilityAddTraits(.isHeader)
                Text("mallee tells you when a thread needs you or is done, for a short time after you leave the app. Then iOS pauses it, and closes the link to your machine. What happens later waits until you open mallee again.")
                    .sized(16).lineSpacing(3)
                Text("You can approve a short command from the lock screen. It always asks for Face ID or your passcode first.")
                    .sized(16).lineSpacing(3).foregroundStyle(Color.second)
                Text("That notification shows the command, its folder and the machine, so anything secret in the command is in it too. To hide them while the iPhone is locked, set Show Previews to When Unlocked or Never in iOS Settings, Notifications. Other notifications show only the name of the thread.")
                    .sized(16).lineSpacing(3).foregroundStyle(Color.second)
                switch status {
                case .authorized, .provisional, .ephemeral: Label("Notifications are on", systemImage: "checkmark.circle").sized(16, .semibold).foregroundStyle(Color.leaf)
                case .denied:
                    WideButton("Turn on in Settings", main: true) { if let url = URL(string: UIApplication.openNotificationSettingsURLString) { openURL(url) } }
                default:
                    WideButton("Turn on", main: true) {
                        Task {
                            _ = try? await UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound])
                            await look()
                        }
                    }
                }
                WideButton("Close") { dismiss() }
            }
            .fixedSize(horizontal: false, vertical: true).padding(24)
        }
        .foregroundStyle(Color.ink).presentationDetents([.medium, .large]).presentationBackground(Color.page)
        .task(id: phase) { await look() }
    }

    private func look() async { status = await UNUserNotificationCenter.current().notificationSettings().authorizationStatus }
}
