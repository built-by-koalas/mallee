import Foundation
import NIOCore
import NIOPosix
import NIOSSH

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

private typealias Output = AsyncThrowingStream<Data, Error>.Continuation

private final class Login: NIOSSHClientUserAuthenticationDelegate, NIOSSHClientServerAuthenticationDelegate, ChannelInboundHandler {
    typealias InboundIn = Never
    let machine: Machine
    let output: Output
    var key: NIOSSHPrivateKey?

    init(_ machine: Machine, key: NIOSSHPrivateKey, output: Output) {
        self.machine = machine
        self.key = key
        self.output = output
    }

    func validateHostKey(hostKey: NIOSSHPublicKey, validationCompletePromise: EventLoopPromise<Void>) {
        do {
            try machine.verify(hostKey)
            validationCompletePromise.succeed(())
        } catch {
            output.finish(throwing: error)
            validationCompletePromise.fail(error)
        }
    }

    func nextAuthenticationType(availableMethods: NIOSSHAvailableUserAuthenticationMethods,
                                nextChallengePromise: EventLoopPromise<NIOSSHUserAuthenticationOffer?>) {
        guard let key, availableMethods.contains(.publicKey) else {
            output.finish(throwing: ConnectionError.unauthorized)
            nextChallengePromise.fail(ConnectionError.unauthorized)
            return
        }
        self.key = nil
        nextChallengePromise.succeed(.init(username: machine.user, serviceName: "", offer: .privateKey(.init(privateKey: key))))
    }

    func errorCaught(context: ChannelHandlerContext, error: Error) {
        output.finish(throwing: error)
        context.close(promise: nil)
    }
}

private final class Exec: ChannelInboundHandler {
    typealias InboundIn = SSHChannelData
    let output: Output
    var lines = Lines()
    var stderr = ""

    init(output: Output) {
        self.output = output
    }

    func channelRead(context: ChannelHandlerContext, data: NIOAny) {
        let packet = unwrapInboundIn(data)
        guard case .byteBuffer(let bytes) = packet.data else { return }
        if packet.type == .stdErr {
            stderr = String((stderr + String(decoding: bytes.readableBytesView, as: UTF8.self)).suffix(512))
            return
        }
        do {
            try lines.read(bytes) { [output] line in
                if case .dropped = output.yield(line) { throw ConnectionError.tooLong }
            }
        } catch {
            errorCaught(context: context, error: error)
        }
    }

    func errorCaught(context: ChannelHandlerContext, error: Error) {
        output.finish(throwing: error)
        context.close(promise: nil)
    }

    func channelInactive(context: ChannelHandlerContext) {
        output.finish(throwing: stderr.isEmpty ? ConnectionError.closed : ConnectionError.remote(stderr))
    }
}

@MainActor
final class SSH {
    private var channel: Channel?

    func run(_ machine: Machine, command: String, receive: (Data) throws -> Void) async throws {
        let key = try Identity.key()
        let (lines, output) = AsyncThrowingStream<Data, Error>.makeStream(bufferingPolicy: .bufferingOldest(4096))
        let root = try await ClientBootstrap(group: .singletonMultiThreadedEventLoopGroup)
            .connectTimeout(.seconds(12))
            .channelInitializer { root in
                root.eventLoop.makeCompletedFuture {
                    let login = Login(machine, key: key, output: output)
                    let config = SSHClientConfiguration(userAuthDelegate: login, serverAuthDelegate: login)
                    let ssh = NIOSSHHandler(role: .client(config), allocator: root.allocator, inboundChildChannelInitializer: nil)
                    try root.pipeline.syncOperations.addHandler(ssh)
                    try root.pipeline.syncOperations.addHandler(login)
                }
            }.connect(host: machine.host, port: machine.port).get()
        defer {
            channel = nil
            root.close(promise: nil)
        }
        try await withTaskCancellationHandler {
            let opened = root.eventLoop.makePromise(of: Channel.self)
            root.eventLoop.execute {
                do {
                    let ssh = try root.pipeline.syncOperations.handler(type: NIOSSHHandler.self)
                    ssh.createChannel(opened) { child, _ in
                        child.eventLoop.makeCompletedFuture {
                            try child.pipeline.syncOperations.addHandler(Exec(output: output))
                        }
                    }
                } catch { opened.fail(error) }
            }
            let timeout = root.eventLoop.scheduleTask(in: .seconds(15)) { root.close(promise: nil) }
            defer { timeout.cancel() }
            do {
                let session = try await opened.futureResult.get()
                try await session.triggerUserOutboundEvent(SSHChannelRequestEvent.ExecRequest(command: command, wantReply: false)).get()
                channel = session
            } catch {
                output.finish(throwing: error)
            }
            for try await line in lines {
                timeout.cancel()
                try Task.checkCancellation()
                try receive(line)
            }
        } onCancel: {
            root.close(promise: nil)
        }
    }

    func send(_ bytes: Data) async throws {
        guard let channel else { throw ConnectionError.closed }
        var buffer = channel.allocator.buffer(capacity: bytes.count + 1)
        buffer.writeBytes(bytes)
        buffer.writeInteger(UInt8(10))
        try await channel.writeAndFlush(SSHChannelData(type: .channel, data: .byteBuffer(buffer))).get()
    }
}
