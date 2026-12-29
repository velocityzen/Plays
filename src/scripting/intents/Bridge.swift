// The way from the actions to Plays, whose program is in Rust: see
// src/scripting/shortcuts+macos.rs.

import AppIntents
import Foundation

/// Takes an answer as JSON, with what was given with the request.
typealias Reply = @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> Void
/// Takes a request as JSON, what to give with the answer, and what takes it.
typealias Ask = @convention(c) (UnsafePointer<CChar>, UnsafeMutableRawPointer, Reply) -> Void

/// Set once, as Plays starts, before macOS can run an action.
nonisolated(unsafe) private var ask: Ask?

/// Plays calls this once, as it starts, with the function that takes requests.
@_cdecl("plays_intents_start")
public func start(
    _ function: @escaping @convention(c) (
        UnsafePointer<CChar>, UnsafeMutableRawPointer,
        @convention(c) (UnsafeMutableRawPointer, UnsafePointer<CChar>) -> Void
    ) -> Void
) {
    ask = function
}

/// Why an action failed. Shortcuts shows the message.
struct Failure: Error, CustomLocalizedStringResourceConvertible {
    let message: String

    var localizedStringResource: LocalizedStringResource { "\(message)" }
}

/// No file is open in Plays.
struct NothingOpen: Error, CustomLocalizedStringResourceConvertible {
    let localizedStringResource: LocalizedStringResource = "Nothing is open in Plays"
}

/// A command of Plays, as the action Run Command lists it.
struct Command: Decodable {
    let id: String
    let title: String
    let description: String
}

/// Plays, which runs the commands of actions.
enum Plays {
    /// Runs a command, which returns nothing that the action needs.
    static func run(_ command: String, with arguments: [String: Any] = [:]) async throws {
        _ = try await value(of: command, with: arguments)
    }

    /// Runs a command, and returns its value as JSON.
    static func value(
        of command: String, with arguments: [String: Any] = [:]
    ) async throws -> Data {
        var request: [String: Any] = ["ask": "run", "command": command]
        if !arguments.isEmpty {
            request["args"] = arguments
        }
        return try await answer(to: request)
    }

    /// Returns every command.
    static func commands() async throws -> [Command] {
        try JSONDecoder().decode([Command].self, from: await answer(to: ["ask": "commands"]))
    }

    private static func answer(to request: [String: Any]) async throws -> Data {
        guard let ask else {
            throw Failure(message: "Plays is not ready")
        }
        let request = String(decoding: try JSONSerialization.data(withJSONObject: request), as: UTF8.self)
        let text = await withCheckedContinuation { (waiting: CheckedContinuation<String, Never>) in
            let context = Unmanaged.passRetained(Waiting(waiting)).toOpaque()
            // Plays answers each request once, on any thread.
            ask(request, context) { context, answer in
                Unmanaged<Waiting>.fromOpaque(context).takeRetainedValue()
                    .continuation.resume(returning: String(cString: answer))
            }
        }
        let answer = try JSONSerialization.jsonObject(with: Data(text.utf8)) as? [String: Any]
        if let message = answer?["message"] as? String {
            // An action acts on the block in front. Without one, no file is open.
            let missing = answer?["what"] as? String
            if missing == "block" || missing == "window" {
                throw NothingOpen()
            }
            throw Failure(message: message)
        }
        return try JSONSerialization.data(
            withJSONObject: answer?["value"] ?? NSNull(),
            options: [.fragmentsAllowed, .prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
    }
}

/// An action that waits for its answer.
private final class Waiting {
    let continuation: CheckedContinuation<String, Never>

    init(_ continuation: CheckedContinuation<String, Never>) {
        self.continuation = continuation
    }
}
