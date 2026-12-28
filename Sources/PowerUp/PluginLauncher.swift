import Foundation

/// Starts a plugin process that talks to PowerUp over the protocol (DESIGN
/// v2.27, spec #108): it gets the listener's port and the plugin token in
/// its environment, never in its arguments and never through the
/// configuration file. Scripts a person starts use the listener token
/// instead, as before.
@MainActor
enum PluginLauncher {
    /// The environment variable holding the listener's port.
    static let portVariable = "POWERUP_PORT"
    /// The environment variable holding the plugin token.
    static let tokenVariable = "POWERUP_TOKEN"

    enum LaunchError: Error, Equatable, CustomStringConvertible {
        /// The listener isn't running, so there is nothing to connect to.
        case listenerStopped
        /// An argument carries the plugin token, which would show in `ps`.
        case tokenInArguments

        var description: String {
            switch self {
            case .listenerStopped: return "Turn on the listener in Settings → Plugins → Local Listener before starting a plugin."
            case .tokenInArguments: return "A plugin's arguments must not carry the plugin token."
            }
        }
    }

    /// The environment a plugin starts with: `base` (normally this app's),
    /// less any port or token it already had, plus the port and the token.
    static func environment(base: [String: String], port: UInt16, token: String) -> [String: String] {
        var environment = base
        environment[portVariable] = String(port)
        environment[tokenVariable] = token
        return environment
    }

    /// Starts `executable` with `arguments` and the listener's port and
    /// plugin token in its environment. The caller owns the process.
    @discardableResult
    static func launch(executable: URL, arguments: [String] = [], listener: RemoteListener,
                       baseEnvironment: [String: String] = ProcessInfo.processInfo.environment,
                       configure: ((Process) -> Void)? = nil) throws -> Process {
        guard let port = listener.activePort, listener.isRunning else { throw LaunchError.listenerStopped }
        let token = listener.pluginToken
        guard !arguments.contains(where: { $0.contains(token) }) else { throw LaunchError.tokenInArguments }
        let process = Process()
        process.executableURL = executable
        process.arguments = arguments
        process.environment = environment(base: baseEnvironment, port: port, token: token)
        configure?(process)
        try process.run()
        return process
    }
}
