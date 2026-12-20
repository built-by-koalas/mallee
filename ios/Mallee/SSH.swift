import Foundation
import NIOCore
import NIOPosix
import NIOSSH
import Synchronization

// Keep bytes together until LF, including a UTF-8 scalar split between SSH packets.
struct Lines {
    private var buffer = Data()

    mutating func read(_ bytes: ByteBuffer, emit: (Data) throws -> Void) throws {
        var input = bytes.readableBytesView
        while !input.isEmpty {
            let end = input.firstIndex(of: 10) ?? input.endIndex
            guard buffer.count + end - input.startIndex <= 8 * 1024 * 1024 else { throw ConnectionError.tooLong }
            buffer.append(contentsOf: input[..<end])
            if end == input.endIndex { break }
            if !buffer.isEmpty { try emit(buffer) }
            buffer = Data()
            input = input[(end + 1)...]
        }
    }
}

private final class Login: NIOSSHClientUserAuthenticationDelegate, NIOSSHClientServerAuthenticationDelegate, ChannelInboundHandler {
    typealias InboundIn = Never
    let machine: Machine
    let opened: EventLoopPromise<Channel>
    var key: NIOSSHPrivateKey?

    init(_ machine: Machine, key: NIOSSHPrivateKey?, opened: EventLoopPromise<Channel>) {
        self.machine = machine
        self.key = key
        self.opened = opened
    }

    func validateHostKey(hostKey: NIOSSHPublicKey, validationCompletePromise: EventLoopPromise<Void>) {
        do {
            try machine.verify(hostKey)
            validationCompletePromise.succeed(())
        } catch {
            opened.fail(error)
            validationCompletePromise.fail(error)
        }
    }

    func nextAuthenticationType(availableMethods: NIOSSHAvailableUserAuthenticationMethods,
                                nextChallengePromise: EventLoopPromise<NIOSSHUserAuthenticationOffer?>) {
        guard let key, availableMethods.contains(.publicKey) else {
            opened.fail(ConnectionError.unauthorized)
            nextChallengePromise.fail(ConnectionError.unauthorized)
            return
        }
        self.key = nil
        nextChallengePromise.succeed(.init(username: machine.user, serviceName: "", offer: .privateKey(.init(privateKey: key))))
    }

    func errorCaught(context: ChannelHandlerContext, error: Error) {
        opened.fail(error)
        context.close(promise: nil)
    }
}

// One hop to the UI per socket read. SSH may frame every turn of a history replay separately.
private final class Output: ChannelInboundHandler {
    typealias InboundIn = SSHChannelData
    typealias InboundOut = [Data]
    private var lines = Lines()
    private var batch: [Data] = []
    private var stderr = ""

    func userInboundEventTriggered(context: ChannelHandlerContext, event: Any) {
        if event is ChannelFailureEvent {
            context.fireErrorCaught(ConnectionError.remote("SSH refused to run Mallee."))
        } else { context.fireUserInboundEventTriggered(event) }
    }

    func channelRead(context: ChannelHandlerContext, data: NIOAny) {
        let packet = unwrapInboundIn(data)
        guard case .byteBuffer(let bytes) = packet.data else { return }
        if packet.type == .stdErr {
            stderr = String((stderr + String(decoding: bytes.readableBytesView, as: UTF8.self)).suffix(512))
            return
        }
        do { try lines.read(bytes) { batch.append($0) } }
        catch { context.fireErrorCaught(error) }
    }

    func channelReadComplete(context: ChannelHandlerContext) {
        if !batch.isEmpty {
            stderr = ""
            context.fireChannelRead(wrapInboundOut(batch))
            batch = []
        }
        context.fireChannelReadComplete()
    }

    func channelInactive(context: ChannelHandlerContext) {
        if !stderr.isEmpty { context.fireErrorCaught(ConnectionError.remote(stderr)) }
        context.fireChannelInactive()
    }
}

@MainActor
final class SSH: ChatTransport {
    private var writer: NIOAsyncChannelOutboundWriter<SSHChannelData>?
    private let identity: () async throws -> NIOSSHPrivateKey
    private let startupTimeout: TimeAmount

    init(startupTimeout: TimeAmount = .seconds(15), identity: @escaping () async throws -> NIOSSHPrivateKey = Identity.key) {
        self.identity = identity
        self.startupTimeout = startupTimeout
    }

    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws {
        let key = machine.fingerprint == nil ? nil : try await identity()
        try Task.checkCancellation()
        // A hostname can race IPv6 and IPv4 connections. Cancel both even before one wins.
        let attempts = Mutex<[Channel]?>([])
        do {
            try await withTaskCancellationHandler {
                let (root, opened) = try await ClientBootstrap(group: .singletonMultiThreadedEventLoopGroup)
                    .connectTimeout(.seconds(12))
                    .connect(host: machine.host, port: machine.port) { root in
                        root.eventLoop.makeCompletedFuture {
                            try attempts.withLock { channels in
                                guard channels != nil else { throw CancellationError() }
                                channels?.append(root)
                            }
                            let opened = root.eventLoop.makePromise(of: Channel.self)
                            let login = Login(machine, key: key, opened: opened)
                            let config = SSHClientConfiguration(userAuthDelegate: login, serverAuthDelegate: login)
                            let ssh = NIOSSHHandler(role: .client(config), allocator: root.allocator, inboundChildChannelInitializer: nil)
                            try root.pipeline.syncOperations.addHandler(ssh)
                            try root.pipeline.syncOperations.addHandler(login)
                            ssh.createChannel(opened) { child, _ in
                                child.eventLoop.makeCompletedFuture { try child.pipeline.syncOperations.addHandler(Output()) }
                            }
                            return (root, opened.futureResult)
                        }
                    }
                defer {
                    writer = nil
                    root.close(promise: nil)
                }
                var timeout: Scheduled<Void>? = root.eventLoop.scheduleTask(in: startupTimeout) { root.close(promise: nil) }
                defer { timeout?.cancel() }
                // Bound buffered packets with NIO's read backpressure, even for a long history replay.
                let session = try await opened.flatMapThrowing {
                    try NIOAsyncChannel<[Data], SSHChannelData>(wrappingChannelSynchronously: $0)
                }.get()
                try await session.executeThenClose { input, output in
                    try Task.checkCancellation()
                    let exec = SSHChannelRequestEvent.ExecRequest(command: command, wantReply: true)
                    try await session.channel.triggerUserOutboundEvent(exec).get()
                    writer = output
                    for try await batch in input {
                        try Task.checkCancellation()
                        timeout?.cancel()
                        timeout = nil
                        for line in batch { try receive(line) }
                    }
                    throw ConnectionError.closed
                }
            } onCancel: {
                let channels = attempts.withLock { channels in
                    defer { channels = nil }
                    return channels ?? []
                }
                for channel in channels { channel.close(promise: nil) }
            }
        } catch ChannelError.eof {
            throw ConnectionError.closed
        } catch let error as NIOSSHError where error.type == .tcpShutdown {
            throw ConnectionError.closed
        }
    }

    func send(_ bytes: Data) async throws {
        guard let writer else { throw ConnectionError.closed }
        var buffer = ByteBuffer(bytes: bytes)
        buffer.writeInteger(UInt8(10))
        try await writer.write(SSHChannelData(type: .channel, data: .byteBuffer(buffer)))
    }
}
