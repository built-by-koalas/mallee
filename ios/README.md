# Mallee on iPhone

See what your agents are doing on every machine, answer them, start new work, and read plans and changes. The phone opens one SSH session to one Mac or Linux machine, which finds your other machines as mallee does there. A Tailscale name or address works as the SSH host when your phone can reach it.

## Connect

1. On the host, have Git, tmux, a signed-in coding agent, and a Mallee build with [`connect --koala --sessions`](../docs/commands.md#a-chat-over-ssh). To install this checkout, run `cargo install --locked --path .` at the repository root. The app looks in `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin`, `/usr/local/bin` and the SSH account’s PATH, in that order.
2. In Xcode 27, open `ios/Mallee.xcodeproj`, select **Mallee** and run on an iOS 26 iPhone or simulator. Xcode resolves SwiftNIO and SwiftNIO SSH. For a physical phone, select your signing team.
3. Set an iPhone passcode, open the app and tap **Connect your Mac**. The phone makes its own key. Paste the line it shows into Terminal on the machine, signed in as the user the phone will use: it puts the key in `~/.ssh/authorized_keys` in place of any older line for it, and leaves every other line as it is (the file as it was is kept beside it, as `authorized_keys.old-` and six letters). If that file is a link, another program keeps it, or a line for this key has limits of your own such as `from=`, nothing is changed and you are shown the line to add by hand. On a Mac also turn on Remote Login in System Settings, General, Sharing.
4. Tap **I pasted it**, then enter the host, username, port and project folder. A path such as `~/src/shop` sets the default checkout for new koalas. Leaving it blank uses the SSH account’s starting directory. On a simulator, `127.0.0.1` can reach the Mac’s SSH server if it’s enabled.
5. Compare the displayed SHA256 fingerprint with the machine’s own before tapping **Trust and connect**. The app shows the command to run there. A changed host key blocks the connection. Find out why before using **Forget connection** to pair again.

The menu on Home has **Copy SSH public key**, **Change machine** and **Forget connection**.

### Access to your machine

The device-only Keychain requires [user presence](https://developer.apple.com/documentation/security/secaccesscontrolcreateflags/userpresence) to read the Ed25519 private key. Use Face ID, Touch ID or the device passcode. An upgrade adds this check to the existing key. Removing the device passcode [deletes the protected key](https://developer.apple.com/documentation/security/ksecattraccessiblewhenpasscodesetthisdeviceonly).

If an older build created a second key after a downgrade, upgrading again protects both and uses the original protected key. Remove any unused public key from the host.

Keep the [OpenSSH restrictions](https://man.openbsd.org/sshd.8#restrict) on the key. The app uses one SSH command and needs no PTY or forwarding. An example line looks like this, with your own key in place of the placeholder.

```text
restrict,command="exec env \"PATH=$HOME/.local/bin:$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH\" mallee connect --phone" ssh-ed25519 YOUR_PUBLIC_KEY mallee-iphone
```

With this line the key can run only mallee: of what the phone asks for, mallee reads the project folder and refuses anything else. Through mallee the phone can still start agents and answer them, and they run commands as you. A line from before, with `restrict` alone, lets the key run any command until you replace it. Home then says so and shows how, when mallee on the machine can tell. It says nothing where Tailscale SSH or a wrapper let the phone in. Use an account with only the access your agents need. A connected app stays usable until it disconnects. After you leave the app the link closes at once, or with notifications on, when iOS ends the short time it gives. To revoke access, remove the line on the host and close any active session. **Forget connection** only clears the saved host and conversation on the phone.

## Threads

**Home** lists every thread of every connected machine: those that need you, those working, unread ones, and earlier ones. Search it, or show one machine only. Reading a thread marks it read on the desktop too.

A **thread** shows its steps as they happen, its helpers and the files it changed. Write while it works to steer it, or tap **Stop**. A thread at rest is taken up again by your next message.

**Questions** show who asks, on which machine and in which folder. For a command the phone shows all of it, and **Run once** waits until you have scrolled to its end. It only ever picks the choice that allows this one run. Where the phone does not know the whole command or cannot tell the choices apart, it shows the agent’s own choices or asks you to answer on the machine. An answer goes only to the question on your screen: if that changed or closed, nothing is sent.

**New thread** takes a machine, project, worktree, agent, model and effort, or leaves the choice to koala. If the connection drops while it starts, sending the same request again does not start a second one.

**Plan** shows a plan that waits for you. Comment on a step, or start it. Claude then still asks before each edit. What Codex asks is up to its own settings. **Review** walks you through a thread’s changes in reading order, with the findings kept for its checkout, and can ask the agent to fix them.

An agent that a thread runs on another machine keeps its conversation there. The phone then says where to open it.

### Notifications

Turn them on in the menu on Home. mallee has no push server, so they come only while the app still holds its link: for a short time after you leave it. iOS then pauses the app, and what happens later waits until you open it again. A short command that fits the notice whole can be approved from the lock screen, always with Face ID, Touch ID or the passcode first. That notice shows the command, its folder and the machine; set **Show Previews** to **When Unlocked** or **Never** in iOS Settings to hide them on a locked phone. Every other notice shows only the name of the thread.

### Older hosts

A host whose `connect` does not list threads shows its koalas only, as described below. Update Mallee there for the rest.

## Koalas

With such a host the phone opens the active desktop koala on connection. **Back to koalas** shows the machine’s running orchestrator sessions, what they’re doing and which need an answer. With no active desktop, the phone can resume the exact saved conversation or show the list. Switching on the desktop while the phone is connected leaves the phone’s selection alone. The list uses each conversation’s title, then its first real request, then **koala**. Titles can change or repeat.

Use **New koala** to choose an installed agent, model and effort. Mallee supplies the choices for Claude, Codex, agy, OpenCode, pi and Grok. **Start** creates a separate session immediately. Choosing Default lets the agent use its own settings.

Tap a suggestion to edit it. Tap a line such as “Ran 2 commands” to see its steps. **Send** talks to the selected koala. **Stop** interrupts its current turn. The desktop keeps watching and the two Mallee clients serialize input. Update both Mallee binaries to get this protection. Leave a direct Terminal view and clear any draft there before sending from the phone.

A permission hook or tmux’s `pane_output_generation` identifies each appearance. A redraw can invalidate a choice. If the phone cannot verify the active question or the terminal buffers a line before submitting it, finish the question on the desktop.

The phone waits for the pane’s conversation ID before showing a new transcript. Claude, agy and Grok can identify it through the running process. For Codex, Pi and OpenCode, keep mallee’s session hooks enabled. If the agent cannot report a session, open the chat on the desktop first. Matching words alone never select a transcript.

The phone saves the machine, pinned fingerprint and conversation address. Drafts stay in memory per conversation. If a chat had no ID, check the destination before restoring its draft. Losing the link keeps the agents running. A second phone connection retries for up to 47 seconds. Mallee releases the previous connection’s lease 45 seconds after the last ping. If delivery is uncertain, check the chat before using **Restore**. Reconnecting never resends messages automatically.

Replies support Markdown, including scrollable tables and code. Tap **Copy** to copy a code block. Web links show the destination for review before opening. Images are never fetched and HTML is not rendered. The phone formats up to 32 KiB per reply and shows a notice when a reply is shortened. The full transcript remains on the machine.

## Check

From the repository root, with the iOS 26.3.1 runtime installed, run

```sh
cargo test --workspace --locked
cargo build --bin mallee --locked
python3 tests/phone_koala.py target/debug/mallee
python3 tests/phone_home.py target/debug/mallee
node tests/phone_hooks.mjs  # Node 22.18+ and tmux
xcodebuild test -project ios/Mallee.xcodeproj -scheme Mallee \
  -destination 'platform=iOS Simulator,name=iPhone 17 Pro,OS=26.3.1' -parallel-testing-enabled NO -collect-test-diagnostics never
```

For another iOS 26 runtime, find the iPhone in `xcrun simctl list devices available` and use `-destination 'platform=iOS Simulator,id=YOUR-UDID'`.

The Rust tests check the wire format consumed by the Swift tests. After an intentional protocol change, regenerate `ios/MalleeTests/koala.jsonl` and `home.jsonl` with `UPDATE_PHONE_FIXTURE=1 cargo test --lib phone_` and rerun both suites.

`agents.json` contains abbreviated normalized turns from local `mallee thread show --json` captures, including the earlier koala trial for pi. The fixtures preserve tool names, statuses, turn ordering and question associations. Text, paths, output, timestamps and URLs have been replaced with examples.

The koala strips (`idle.png`, `think.png`, `small-idle.png`, `small-think.png`: 128 px frames side by side at 50 ms each, dark row over light row), the `Mark` SVGs and the light, dark and tinted app icons are written by `node design/build.mjs` (needs `rsvg-convert`, `magick` and `iconutil`).
