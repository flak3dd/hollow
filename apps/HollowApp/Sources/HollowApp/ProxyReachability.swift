//
//  ProxyReachability.swift
//  Hollow
//
//  Minimal TCP reachability probe for the Proxies "Test" control (E5).
//
//  The API has no dedicated test-proxy route; launch-time geo verify only runs
//  when a browser starts. This check answers the cheaper question: can we open
//  a TCP connection to host:port from this Mac? It does not speak HTTP CONNECT,
//  SOCKS auth, or WireGuard handshake.
//

import Foundation
import Network

enum ProxyReachability {
    enum Outcome: Sendable {
        case success(Int) // milliseconds
        case failure(String)
    }

    /// Attempts a TCP connect with a short timeout. Returns elapsed ms on success.
    static func checkTCP(host: String, port: Int, timeoutSeconds: TimeInterval = 5) async -> Outcome {
        guard (1...65535).contains(port) else {
            return .failure("Port must be between 1 and 65535.")
        }
        guard let nwPort = NWEndpoint.Port(rawValue: UInt16(port)) else {
            return .failure("Invalid port.")
        }

        return await withCheckedContinuation { (continuation: CheckedContinuation<Outcome, Never>) in
            let box = FinishBox(continuation: continuation)
            let connection = NWConnection(
                host: NWEndpoint.Host(host),
                port: nwPort,
                using: .tcp
            )
            box.connection = connection
            let start = Date()

            connection.stateUpdateHandler = { state in
                switch state {
                case .ready:
                    let ms = max(0, Int(Date().timeIntervalSince(start) * 1000))
                    box.finish(.success(ms))
                case let .failed(error):
                    box.finish(.failure(error.localizedDescription))
                case .cancelled:
                    box.finish(.failure("Connection cancelled."))
                default:
                    break
                }
            }

            connection.start(queue: DispatchQueue.global(qos: .userInitiated))

            DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + timeoutSeconds) {
                box.finish(.failure("Timed out after \(Int(timeoutSeconds))s."))
            }
        }
    }

    /// Serializes a single resume of the continuation and cancels the connection.
    private final class FinishBox: @unchecked Sendable {
        private let lock = NSLock()
        private var finished = false
        private let continuation: CheckedContinuation<Outcome, Never>
        var connection: NWConnection?

        init(continuation: CheckedContinuation<Outcome, Never>) {
            self.continuation = continuation
        }

        func finish(_ outcome: Outcome) {
            lock.lock()
            defer { lock.unlock() }
            guard !finished else { return }
            finished = true
            connection?.cancel()
            continuation.resume(returning: outcome)
        }
    }
}
