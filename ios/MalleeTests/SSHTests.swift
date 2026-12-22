import CryptoKit
import LocalAuthentication
import Foundation
import NIOCore
import NIOPosix
import NIOSSH
import Testing
@testable import Mallee

private final class AcceptPhone: NIOSSHServerUserAuthenticationDelegate {
    let supportedAuthenticationMethods: NIOSSHAvailableUserAuthenticationMethods = .publicKey
    let key: NIOSSHPublicKey

    init(_ key: NIOSSHPublicKey) { self.key = key }

    func requestReceived(request: NIOSSHUserAuthenticationRequest,
                         responsePromise: EventLoopPromise<NIOSSHUserAuthenticationOutcome>) {
        if case .publicKey(let offered) = request.request, request.username == "tester", offered.publicKey == key {
            responsePromise.succeed(.success)
        } else { responsePromise.succeed(.failure) }
    }
}

// No shell or subprocess. A single SSH exec channel greets the app and echoes its first line.
private final class LoopbackSession: ChannelInboundHandler {
    typealias InboundIn = SSHChannelData
    typealias OutboundOut = SSHChannelData

    func userInboundEventTriggered(context: ChannelHandlerContext, event: Any) {
        guard let exec = event as? SSHChannelRequestEvent.ExecRequest else { return }
        if exec.command == "drop" {
            context.channel.parent?.close(promise: nil)
            return
        }
        if exec.command == "silent" { return }
        guard exec.command == "test" else {
            context.triggerUserOutboundEvent(ChannelFailureEvent(), promise: nil)
            return
        }
        if exec.wantReply { context.triggerUserOutboundEvent(ChannelSuccessEvent(), promise: nil) }
        let notice = SSHChannelData(type: .stdErr, data: .byteBuffer(.init(string: "startup warning")))
        let hello = SSHChannelData(type: .channel, data: .byteBuffer(.init(string: "{\"connect\":1,\"koala\":1}\n")))
        context.write(wrapOutboundOut(notice), promise: nil)
        context.writeAndFlush(wrapOutboundOut(hello), promise: nil)
    }

    func channelRead(context: ChannelHandlerContext, data: NIOAny) {
        let channel = context.channel
        context.writeAndFlush(data).whenComplete { _ in channel.close(promise: nil) }
    }
}

@MainActor @Test func sshAuthenticatesPinsAndExchangesLinesOnLoopback() async throws {
    let host = NIOSSHPrivateKey(ed25519Key: .init())
    let phone = NIOSSHPrivateKey(ed25519Key: .init())
    let server = try await ServerBootstrap(group: .singletonMultiThreadedEventLoopGroup)
        .childChannelInitializer { channel in
            channel.eventLoop.makeCompletedFuture {
                let role = SSHServerConfiguration(hostKeys: [host], userAuthDelegate: AcceptPhone(phone.publicKey))
                try channel.pipeline.syncOperations.addHandler(NIOSSHHandler(
                    role: .server(role), allocator: channel.allocator
                ) { child, _ in
                    child.eventLoop.makeCompletedFuture {
                        try child.pipeline.syncOperations.addHandler(LoopbackSession())
                    }
                })
                channel.eventLoop.scheduleTask(in: .seconds(5)) { channel.close(promise: nil) }
            }
        }
        .bind(host: "127.0.0.1", port: 0).get()
    defer { server.close(promise: nil) }

    var machine = Machine(host: "127.0.0.1", user: "tester", port: try #require(server.localAddress?.port))
    let client = SSH(startupTimeout: .seconds(1)) { phone }
    let message = Data(#"{"method":"say","params":{"text":"Hello 🐨"}}"#.utf8)
    var lines: [Data] = []
    func run(_ command: String = "test") async throws -> ConnectionError {
        do {
            try await client.run(machine, command: command) { line in
                lines.append(line)
                if lines.count == 1 {
                    Task {
                        do { try await client.send(message) }
                        catch { Issue.record(error) }
                    }
                }
            }
        } catch let error as ConnectionError { return error }
        throw CancellationError()
    }

    guard case .verify(let fingerprint) = try await run() else {
        Issue.record("The first connection must ask before trusting a key")
        return
    }
    machine.fingerprint = "wrong"
    #expect(try await run() == .hostChanged)
    machine.fingerprint = fingerprint
    machine.user = "refused"
    #expect(try await run() == .unauthorized)
    machine.user = "tester"
    #expect(try await run("blocked") == .remote("SSH refused to run Mallee."))
    #expect(try await run("drop") == .closed)
    let start = ContinuousClock.now
    #expect(try await run("silent") == .closed)
    #expect(ContinuousClock.now - start < .seconds(4))
    #expect(lines.isEmpty)
    #expect(try await run() == .closed)
    #expect(lines == [Data(#"{"connect":1,"koala":1}"#.utf8), message])

    let (ready, signal) = AsyncStream<Void>.makeStream()
    let listener = Task {
        defer { signal.finish() }
        do { try await client.run(machine, command: "test") { _ in signal.yield(()) } }
        catch { if !Task.isCancelled { Issue.record(error) } }
    }
    var iterator = ready.makeAsyncIterator()
    #expect(await iterator.next() != nil)
    listener.cancel()
    await listener.value
    await #expect(throws: ConnectionError.closed) { try await client.send(message) }
}

@Test func phoneRequiresFaceIDUsageAndOnlyTargetsIPhone() {
    let info = Bundle.main.infoDictionary
    #expect(info?["NSFaceIDUsageDescription"] as? String != nil)
    #expect(info?["NSMicrophoneUsageDescription"] == nil)
    #expect(info?["NSSpeechRecognitionUsageDescription"] == nil)
    #expect(info?["UIDeviceFamily"] as? [Int] == [1])
}

enum KeyHistory: CaseIterable { case fresh, upgrade, downgradeThenUpgrade }

@Test(arguments: KeyHistory.allCases) func newAndUpgradedSSHKeysRequireUserPresence(history: KeyHistory) throws {
    let service = UUID().uuidString
    let search: [CFString: Any] = [kSecClass: kSecClassGenericPassword, kSecAttrService: service]
    defer { SecItemDelete(search as CFDictionary) }
    let previous = Curve25519.Signing.PrivateKey()
    let required = try #require(SecAccessControlCreateWithFlags(nil, kSecAttrAccessibleWhenPasscodeSetThisDeviceOnly, .userPresence, nil))
    if history == .downgradeThenUpgrade {
        let current = search.merging([kSecAttrAccount: "ed25519-presence", kSecValueData: previous.rawRepresentation,
                                      kSecAttrAccessControl: required]) { _, value in value }
        #expect(SecItemAdd(current as CFDictionary, nil) == errSecSuccess)
    }
    if history != .fresh {
        let legacy = history == .upgrade ? previous : Curve25519.Signing.PrivateKey()
        let old = search.merging([kSecAttrAccount: "ed25519", kSecValueData: legacy.rawRepresentation,
                                  kSecAttrAccessible: kSecAttrAccessibleWhenUnlockedThisDeviceOnly]) { _, value in value }
        #expect(SecItemAdd(old as CFDictionary, nil) == errSecSuccess)
    }
    let context = LAContext()
    context.interactionNotAllowed = true
    do {
        // Some simulators return data without presenting the system challenge. Inspect the actual stored ACL below.
        let key = try Identity.load(service: service, context: context)
        if history != .fresh { #expect(key.publicKey == NIOSSHPrivateKey(ed25519Key: previous).publicKey) }
        #expect(try Identity.load(service: service, context: context).publicKey == key.publicKey)
    } catch ConnectionError.keychain(let status) {
        #expect(status == errSecInteractionNotAllowed || status == errSecAuthFailed)
    }
    let lookup = search.merging([kSecReturnAttributes: true, kSecMatchLimit: kSecMatchLimitAll]) { _, value in value }
    var result: CFTypeRef?
    #expect(SecItemCopyMatching(lookup as CFDictionary, &result) == errSecSuccess)
    let entries = try #require(result as? [[CFString: Any]])
    #expect(entries.count == (history == .downgradeThenUpgrade ? 2 : 1))
    for entry in entries {
        let stored = try #require(entry[kSecAttrAccessControl])
        #expect(CFEqual(stored as CFTypeRef, required))
    }
}

@Test func copiedSSHKeyRunsOnlyMalleeWithoutForwardingOrPTYs() {
    let key = NIOSSHPrivateKey(ed25519Key: .init()).publicKey
    #expect(Identity.authorizedKey(key) == Identity.only + String(openSSHPublicKey: key) + " mallee-iphone")
    #expect(Identity.only.hasPrefix(#"restrict,command=""#) && Identity.only.hasSuffix(#"mallee connect --koala --sessions --phone" "#))
}
