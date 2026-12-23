import Foundation

enum TransportError: Error {
    case socketCreationFailed
    case connectionFailed
    case notConnected
    case encodingFailed
    case writeFailed
}

private struct LegacyMessage: Codable {
    let t: String
    let p: String?
    let d: Int64?
    let a: Int64?
    let f: String?
    let i: String?
    let desc: String?
    let sid: String?

    init(adapting event: MonitorEvent) {
        let timestamp = Int64(event.timestamp.timeIntervalSince1970)

        switch event.kind {
        case .foregroundChanged, .sessionStarted:
            self.t = "app"
            self.p = event.app?.name
            self.d = 0
            self.a = timestamp
            self.f = event.app?.executablePath
            self.i = event.app?.iconPath
            self.desc = event.app?.displayName
            self.sid = event.sessionId

        case .sessionTick, .sessionEnded:
            self.t = "app"
            self.p = event.app?.name
            self.d = event.duration.map { Int64($0) }
            self.a = timestamp
            self.f = event.app?.executablePath
            self.i = event.app?.iconPath
            self.desc = event.app?.displayName
            self.sid = event.sessionId

        case .idleDetected:
            self.t = "sleep"
            self.p = nil
            self.d = nil
            self.a = nil
            self.f = nil
            self.i = nil
            self.desc = nil
            self.sid = nil

        case .activityResumed:
            self.t = "wake"
            self.p = nil
            self.d = nil
            self.a = nil
            self.f = nil
            self.i = nil
            self.desc = nil
            self.sid = nil
        }
    }
}

private struct PendingMessage {
    let payload: Data
    let isCurrent: Bool
}

actor TransportClient {
    private let socketPath: String
    private let maxPending = 1024
    private var fileDescriptor: Int32?
    private var pending: [PendingMessage] = []
    private var wakeContinuation: AsyncStream<Void>.Continuation?
    private var sendTask: Task<Void, Never>?
    private var isStopped = false
    private let encoder: JSONEncoder = {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return encoder
    }()

    init(socketPath: String) {
        self.socketPath = socketPath
    }

    func start() {
        guard sendTask == nil else { return }
        isStopped = false
        var continuation: AsyncStream<Void>.Continuation!
        let stream = AsyncStream<Void>(bufferingPolicy: .bufferingNewest(1)) { cont in
            continuation = cont
        }
        wakeContinuation = continuation
        sendTask = Task { [weak self] in
            for await _ in stream {
                guard !Task.isCancelled else { break }
                await self?.pump()
            }
        }
        wakeContinuation?.yield(())
    }

    func stop() {
        isStopped = true
        wakeContinuation?.finish()
        wakeContinuation = nil
        sendTask?.cancel()
        sendTask = nil
        pending.removeAll()
        disconnect()
    }

    func send(_ event: MonitorEvent) {
        let legacy = LegacyMessage(adapting: event)

        guard let data = try? encoder.encode(legacy) else {
            Logger.error("Transport encoding failed")
            return
        }

        if let json = String(data: data, encoding: .utf8) {
            Logger.debug("Transport enqueue: \(json)")
        }

        enqueue(data, current: false)
    }

    /// M4 心跳消息（与 Windows monitor 同一 JSON 形状）
    func sendCurrent(app: AppInfo?, since: Date, sessionId: String) {
        struct CurrentMessage: Encodable {
            let t: String
            let p: String?
            let f: String?
            let i: String?
            let s: Int64
            let sid: String
        }
        let exePath = app?.executablePath
        let message = CurrentMessage(
            t: "current",
            p: app?.name,
            f: (exePath?.isEmpty == false) ? exePath : nil,
            i: app?.iconPath,
            s: Int64(since.timeIntervalSince1970),
            sid: sessionId
        )
        guard let data = try? encoder.encode(message) else {
            Logger.error("Current message encoding failed")
            return
        }
        Logger.debug("Transport enqueue current: \(String(data: data, encoding: .utf8) ?? "")")
        enqueue(data, current: true)
    }

    /// 睡眠/唤醒状态消息（与 Windows monitor 同一 JSON：`{"t":"sleep"}` / `{"t":"wake"}`）。
    /// server 据此置 continuousSince=null / 重开连续段，插件睡眠期间冻结评估
    func sendLifecycle(sleeping: Bool) {
        struct LifecycleMessage: Encodable {
            let t: String
        }
        let message = LifecycleMessage(t: sleeping ? "sleep" : "wake")
        guard let data = try? encoder.encode(message) else {
            Logger.error("Lifecycle message encoding failed")
            return
        }
        Logger.debug("Transport enqueue lifecycle: \(message.t)")
        enqueue(data, current: false)
    }

    private func enqueue(_ data: Data, current: Bool) {
        guard !isStopped else { return }
        var payload = data
        payload.append(10)
        if current {
            pending.removeAll { $0.isCurrent }
        }
        if pending.count >= maxPending {
            if current {
                Logger.error("Transport pending overflow, dropped incoming current message")
                return
            }
            if let index = pending.firstIndex(where: { $0.isCurrent }) {
                pending.remove(at: index)
                Logger.error("Transport pending overflow, dropped one current message")
            } else {
                pending.removeFirst()
                Logger.error("Transport pending overflow, dropped oldest message")
            }
        }
        pending.append(PendingMessage(payload: payload, isCurrent: current))
        wakeContinuation?.yield(())
    }

    private func takeBatch() -> Data? {
        if pending.isEmpty {
            return nil
        }
        let total = pending.reduce(0) { $0 + $1.payload.count }
        var payload = Data()
        payload.reserveCapacity(total)
        for message in pending {
            payload.append(message.payload)
        }
        pending.removeAll(keepingCapacity: true)
        Logger.debug("Transport batch: \(payload.count) bytes")
        return payload
    }

    private func pump() async {
        var backoffMs: UInt64 = 500
        while !isStopped && !Task.isCancelled {
            guard let payload = takeBatch() else { return }
            var sent = false
            while !isStopped && !Task.isCancelled {
                if sendOnce(payload) {
                    sent = true
                    backoffMs = 500
                    break
                }
                try? await Task.sleep(nanoseconds: backoffMs * 1_000_000)
                backoffMs = min(backoffMs * 2, 10_000)
            }
            if !sent {
                return
            }
        }
    }

    private func sendOnce(_ data: Data) -> Bool {
        if fileDescriptor == nil {
            do {
                try connect()
            } catch {
                Logger.error("Transport connect failed: \(error)")
                return false
            }
        }

        do {
            try sendRaw(data)
            Logger.debug("Transport sent \(data.count) bytes")
            return true
        } catch {
            Logger.error("Transport send failed: \(error)")
            disconnect()
            return false
        }
    }

    private func sendRaw(_ data: Data) throws {
        guard let fd = fileDescriptor else {
            throw TransportError.notConnected
        }

        var offset = 0
        while offset < data.count {
            let written = data.withUnsafeBytes { buffer -> Int in
                guard let baseAddress = buffer.baseAddress else { return -1 }
                return Darwin.send(
                    fd,
                    baseAddress.advanced(by: offset),
                    data.count - offset,
                    0
                )
            }
            if written > 0 {
                offset += written
            } else if written < 0 && errno == EINTR {
                continue
            } else {
                throw TransportError.writeFailed
            }
        }
    }

    private func connect() throws {
        Logger.info("Connecting to Unix socket: \(socketPath)")

        var address = sockaddr_un()
        address.sun_family = sa_family_t(AF_UNIX)

        let path = socketPath.utf8CString
        guard path.count <= MemoryLayout.size(ofValue: address.sun_path) else {
            Logger.error("Socket path too long: \(socketPath)")
            throw TransportError.connectionFailed
        }

        _ = path.withUnsafeBufferPointer { source in
            withUnsafeMutablePointer(to: &address.sun_path.0) { destination in
                destination.withMemoryRebound(to: CChar.self, capacity: path.count) { ptr in
                    memcpy(ptr, source.baseAddress!, path.count - 1)
                }
            }
        }

        let fd = socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            Logger.error("Socket creation failed")
            throw TransportError.socketCreationFailed
        }

        let result = withUnsafePointer(to: &address) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { addrPtr in
                Darwin.connect(fd, addrPtr, socklen_t(MemoryLayout<sockaddr_un>.size))
            }
        }

        guard result == 0 else {
            close(fd)
            Logger.error("Socket connection failed to \(socketPath)")
            throw TransportError.connectionFailed
        }

        var noSigPipe: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))

        self.fileDescriptor = fd
        Logger.info("Socket connected successfully")
    }

    private func disconnect() {
        if let fd = fileDescriptor {
            close(fd)
            fileDescriptor = nil
            Logger.info("Socket disconnected")
        }
    }
}
