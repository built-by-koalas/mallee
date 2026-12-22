import NIOCore
import NIOPosix
import SwiftUI

extension Identity {
    // Everything the machine needs, as one line to paste. It takes out the older lines of this key and adds the new one.
    // Every other line stays byte for byte, in a new file that takes the old one's place only when all went well. A link,
    // a file someone else keeps, or a line of this key with limits of the person's own (from=, a command) is left alone.
    // No single quote, "!" or doubled backslash, so that any login shell hands it to sh as it stands.
    // tests/phone_key.rs runs it from here.
    static func setup(_ key: String) -> String { "sh -c '\(replace)' mallee '\(key)' '\(others)'" }

    static let replace = #"set -eu; umask 077; cd "$HOME"; f=.ssh/authorized_keys; stop() { echo "Nothing was changed: $1 Put this line there by hand, in place of any older one with the same key:" >&2; printf "%s\n" "$line" >&2; exit 1; }; line=$1; mkdir -p .ssh; [ -O .ssh ] || stop "~/.ssh belongs to someone else."; if [ -L $f ]; then stop "~/$f is a link."; fi; if [ -e $f ]; then [ -f $f ] && [ -O $f ] && [ -w $f ] || stop "~/$f is not yours to write."; if grep -qiE "^#.*(managed by|do not edit|generated)" $f; then stop "~/$f is kept by another program."; fi; fi; old=$(mktemp $f.XXXXXX); trap "rm -f $old" 0; new=$(mktemp $f.XXXXXX); trap "rm -f $old $new" 0; if [ -e $f ]; then cat $f > $old; fi; key=${line% *}; own="${line%% ssh-ed25519 *}" LC_ALL=C awk -v key="${key##* }" "$2" $old > $new || { [ $? -eq 3 ] && stop "a line of this key in ~/$f has limits of its own. Carry over the ones you want to keep."; stop "~/$f could not be read."; }; printf "%s\n" "$line" >> $new; if [ -e $f ]; then cmp -s $f $old || stop "~/$f changed meanwhile."; if cmp -s $new $f; then :; else was=$(mktemp $f.old-XXXXXX); cat $old > $was; echo "The file as it was is now ~/$was."; fi; fi; chmod 700 .ssh; mv -f $new $f; echo "Done. This line lets the phone run only mallee.""#

    // The lines that are not this key's: its type and key stand first, or after the options. What is quoted isn't looked at.
    // It ends with 3 at one of this key's that has other options than `restrict` or the new line's.
    static let others = #"{ s = $0; sub(/\r$/, "", s); b = sprintf("%c", 92); gsub(b b "\"", "", s); gsub(/"[^"]*"/, "", s); n = split(s, w, /[ \t]+/); i = w[1] == "" ? 2 : 1; if (w[i] ~ /^#/) { print; next } for (j = i; j <= i + 1; j++) if (w[j] == "ssh-ed25519" && w[j + 1] == key) { t = $0; sub(/^[ \t]+/, "", t); if (j == i || w[i] == "restrict" || index(t, ENVIRON["own"] " ") == 1) next; exit 3 } print }"#
}

extension ConnectionError {
    // What went wrong and what to do about it, for the errors people meet while they set this up.
    static func words(for error: any Error, host: String) -> String {
        let silent = "\(host) did not answer. Check that it is awake and on the same network or Tailscale, and that Mallee may use the local network in this iPhone’s Settings."
        switch error {
        case let error as NIOConnectionError:
            guard let first = error.connectionErrors.first else {
                return "No machine named \(host) was found. Check the name, and that Tailscale is on if you use it."
            }
            return words(for: first.error, host: host)
        case let error as IOError where error.errnoCode == ECONNREFUSED:
            return "\(host) is there but refused SSH. On a Mac, turn on Remote Login in System Settings, General, Sharing. Check the port too."
        case is IOError: return silent
        case ChannelError.connectTimeout: return silent
        case ConnectionError.remote(let said) where said.contains("mallee") && (said.contains("not found") || said.contains("env:")):
            return "Mallee is not installed on \(host). Install it there, then connect again."
        case ConnectionError.remote(let said) where said.contains("cd:"):
            return "The project folder was not found on \(host). Check the path, or leave it empty."
        default: return error.localizedDescription
        }
    }
}

// How to replace a line from before, with which the key can run any command.
struct OpenKeyView: View {
    let chat: Chat
    @State private var copied = false
    @State private var problem: String?
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let host = chat.machine?.host ?? "the machine"
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Limit this phone’s key").sized(28, .bold).accessibilityAddTraits(.isHeader)
                Text("The phone needs its key only for mallee, so the key should not be able to run anything else on \(host).")
                    .sized(16).lineSpacing(3).foregroundStyle(Color.second)
                WideButton(copied ? "Copied" : "Copy new key line", main: !copied) { Task { await copy() } }
                if let problem { Text(problem).sized(15).foregroundStyle(Color.amber) }
                step(1, "On \(host), open ~/.ssh/authorized_keys.")
                step(2, "Replace this phone’s line, the one with the same key, with the one you copied. Carry over any limits of your own, such as from=.")
                step(3, "Come back and tap Reconnect.")
                WideButton("Reconnect", main: copied) { chat.connect(); dismiss() }
                WideButton("Not now") { chat.openKeyLater = chat.machine?.host; dismiss() }
            }
            .fixedSize(horizontal: false, vertical: true).padding(24)
        }
        .foregroundStyle(Color.ink).presentationDetents([.large]).presentationBackground(Color.page)
    }

    private func step(_ number: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            Text("\(number).").sized(16, .semibold)
            Text(text).sized(16).lineSpacing(3)
        }
        .accessibilityElement(children: .combine)
    }

    private func copy() async {
        problem = nil
        do {
            UIPasteboard.general.string = try await Identity.line()
            copied = true
        } catch { problem = error.localizedDescription }
    }
}

struct ConnectView: View {
    enum Page { case welcome, key, host }
    @Bindable var chat: Chat
    let cancel: (() -> Void)?
    @State private var page: Page
    @State private var machine: Machine
    @State private var port: String
    @State private var key: String?
    @State private var problem: String?
    @State private var copied = false
    @FocusState private var typing: Bool
    @Environment(\.dynamicTypeSize) private var type

    init(chat: Chat, cancel: (() -> Void)? = nil) {
        self.chat = chat
        self.cancel = cancel
        _page = State(initialValue: chat.machine == nil ? .welcome : .host)
        _machine = State(initialValue: chat.machine ?? Machine())
        _port = State(initialValue: String(chat.machine?.port ?? 22))
    }

    var body: some View {
        VStack(spacing: 0) {
            if page != .welcome { top }
            GeometryReader { area in
                ScrollView {
                    VStack(alignment: .leading, spacing: 0) {
                        switch page {
                        case .welcome: welcome(area.size.height)
                        case .key: keyPage
                        case .host: hostPage
                        }
                    }
                    .padding(.horizontal, 28).padding(.bottom, 20).frame(maxWidth: .infinity, alignment: .leading)
                }
                .scrollBounceBehavior(.basedOnSize).scrollDismissesKeyboard(.interactively)
            }
            foot.padding(.horizontal, 20).padding(.vertical, 8)
        }
        .foregroundStyle(Color.ink).background(Color.page)
    }

    private var top: some View {
        HStack {
            if page == .key || (page == .host && chat.machine == nil) {
                Button { chat.suspend(); problem = nil; chat.notice = nil; page = page == .host ? .key : .welcome } label: { Image(systemName: "chevron.left").roundButton() }
                    .accessibilityLabel("Back")
            } else if let cancel {
                Button(action: cancel) { Image(systemName: "xmark").roundButton() }.accessibilityLabel("Close")
            }
            Spacer()
            if chat.machine == nil { Text(page == .key ? "Step 1 of 2" : "Step 2 of 2").sized(13, .semibold).foregroundStyle(Color.second) }
        }
        .buttonStyle(.plain).padding(.horizontal, 18).padding(.top, 4)
    }

    private enum LaunchMark {
        static let markSize: CGFloat = 118
        static let tileSize: CGFloat = 168
        static let tileRadius: CGFloat = 40
        static let largeMarkSize: CGFloat = 84
        static let largeTileSize: CGFloat = 120
        static let largeTileRadius: CGFloat = 28
        static let tileColor = Color(red: 0x13 / 255, green: 0x19 / 255, blue: 0x16 / 255)
    }

    private func welcome(_ height: CGFloat) -> some View {
        VStack(alignment: .leading, spacing: 0) {
            let large = type.isAccessibilitySize
            let mark = large ? LaunchMark.largeMarkSize : LaunchMark.markSize
            let tile = large ? LaunchMark.largeTileSize : LaunchMark.tileSize
            let radius = large ? LaunchMark.largeTileRadius : LaunchMark.tileRadius
            Image("Mark").resizable().frame(width: mark, height: mark)
                .frame(width: tile, height: tile)
                .background(LaunchMark.tileColor, in: .rect(cornerRadius: radius))
                .environment(\.colorScheme, .dark).accessibilityHidden(true)
                .frame(maxWidth: .infinity).padding(.top, large ? 16 : max(24, height * 0.1))
            Text("Your agents,\nwherever you are").sized(35, .bold).kerning(-1).padding(.top, large ? 24 : 44).accessibilityAddTraits(.isHeader)
            Text("See what they’re doing, answer them, and start new work. mallee talks straight to your own machines over SSH.")
                .sized(17).lineSpacing(3).foregroundStyle(Color.second).padding(.top, 12)
        }
        .fixedSize(horizontal: false, vertical: true)
    }

    private var keyPage: some View {
        VStack(alignment: .leading, spacing: 16) {
            title("Let this phone in")
            Text("This phone made its own key, and the secret half never leaves it. Open Terminal on your Mac, paste this line and press Return.")
                .sized(16).lineSpacing(3).foregroundStyle(Color.second)
            Text("With this key the phone can run only mallee on that computer. Through mallee it can start agents and answer them, and they run commands as you. To take it back, delete the line with this phone’s key from ~/.ssh/authorized_keys.")
                .sized(16).lineSpacing(3)
            if let key {
                let line = Identity.setup(key)
                Text(line).sized(13, .regular, .monospaced).textSelection(.enabled).padding(14).frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.soft, in: .rect(cornerRadius: 14)).accessibilityIdentifier("line")
                let layout = type.isAccessibilitySize ? AnyLayout(VStackLayout(spacing: 10)) : AnyLayout(HStackLayout(spacing: 10))
                layout {
                    WideButton(copied ? "Copied" : "Copy") { UIPasteboard.general.string = line; copied = true }
                    ShareLink(item: line) {
                        Text("Share").sized(16, .semibold).frame(maxWidth: .infinity, minHeight: 50).background(Color.soft, in: .rect(cornerRadius: 25))
                    }.buttonStyle(.plain)
                }
                Text("Also turn on Remote Login on the Mac: System Settings, General, Sharing.").sized(14).foregroundStyle(Color.second)
            } else if let problem {
                Text(problem).sized(15).foregroundStyle(Color.amber)
                WideButton("Try again") { Task { await makeKey() } }
            } else { ProgressView("Making the key…") }
        }
        .fixedSize(horizontal: false, vertical: true).padding(.top, 12)
        .task { if key == nil { await makeKey() } }
    }

    private var hostPage: some View {
        VStack(alignment: .leading, spacing: 14) {
            title("Which machine?")
            Text("The one you pasted the line on. mallee finds your other machines from there.").sized(16).foregroundStyle(Color.second)
            field("Name or address", "macbook.local", $machine.host).keyboardType(.URL)
            field("User name on that machine", "jo", $machine.user)
            field("Port", "22", $port).keyboardType(.numberPad)
            field("Project folder, if you want one", "~/src/project", $machine.project)
            if let text = problem ?? chat.notice { Text(text).sized(15).foregroundStyle(Color.amber).accessibilityIdentifier("problem") }
        }
        .fixedSize(horizontal: false, vertical: true).padding(.top, 12)
    }

    private func title(_ text: String) -> some View { Text(text).sized(28, .bold).accessibilityAddTraits(.isHeader) }

    private func field(_ name: String, _ example: String, _ text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(name).sized(13, .semibold).foregroundStyle(Color.second).accessibilityHidden(true)
            TextField(name, text: text, prompt: Text(example).foregroundStyle(Color.third)).sized(17).textInputAutocapitalization(.never).autocorrectionDisabled().focused($typing)
                .padding(.horizontal, 14).frame(minHeight: 48).background(Color.soft, in: .rect(cornerRadius: 14)).accessibilityLabel(name)
        }
    }

    @ViewBuilder private var foot: some View {
        switch page {
        case .welcome:
            VStack(spacing: 18) {
                HStack(spacing: 12) {
                    Image(systemName: "key").font(.system(size: 17)).rotationEffect(.degrees(-135)).accessibilityHidden(true)
                    Text("This phone makes its own key. You add it to your Mac once.").sized(14).frame(maxWidth: .infinity, alignment: .leading)
                }
                .foregroundStyle(Color.second).padding(.horizontal, 6)
                WideButton("Connect your Mac", main: true) { page = .key }
            }
            .dynamicTypeSize(...DynamicTypeSize.accessibility2)
        case .key: WideButton("I pasted it", main: true) { page = .host; problem = nil }.disabled(key == nil)
        case .host:
            if chat.connecting { WideButton("Connecting… Tap to stop") { chat.suspend() } }
            else { WideButton("Connect", main: true, action: connect) }
        }
    }

    private func makeKey() async {
        problem = nil
        do { key = try await Identity.line() } catch { problem = error.localizedDescription }
    }

    private func connect() {
        typing = false
        chat.notice = nil
        machine.host = machine.host.trimmingCharacters(in: .whitespaces)
        machine.user = machine.user.trimmingCharacters(in: .whitespaces)
        machine.port = Int(port) ?? 0
        problem = machine.host.isEmpty ? "Enter the machine’s name or address." : machine.user.isEmpty ? "Enter your user name on that machine."
            : machine.port == 0 ? "The port is a number. SSH normally uses 22." : machine.valid ? nil : "Check the name, user and folder. They can’t hold line breaks, and the first two no spaces."
        if problem == nil { chat.connect(to: machine) }
    }
}
