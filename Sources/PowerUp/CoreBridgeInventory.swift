import Foundation
import PowerUpCore

// The plugin inventory over the bridge (DESIGN v2.28): the list Settings
// shows and the pickers filter by, projected in the core.

extension CoreBridge {
    typealias PluginEntry = CorePluginEntry
    typealias PluginKind = CorePluginKind
    typealias PluginSource = CorePluginSource
    typealias PluginState = CorePluginState

    /// Every profile and harness adapter, in the core's order; empty when the
    /// core fails.
    static func pluginInventory(disabled: [String], trusted: [String],
                                profiles: [LoadedProfile], problems: [ProfileProblem],
                                registered: [(connection: UInt64, profile: DeviceProfile)],
                                unavailable: [String: String] = [:]) -> [PluginEntry] {
        let input = CoreInventoryInput(
            disabled: disabled, trusted: trusted,
            userProfiles: profiles.map {
                CoreUserProfile(fileName: $0.fileName, id: $0.file.profile.id,
                                displayName: $0.file.profile.displayName)
            },
            problems: problems.map { CoreProfileProblem(fileName: $0.fileName, message: $0.message) },
            registered: registered.map {
                CoreRegisteredDevice(connection: $0.connection, profileId: $0.profile.id,
                                     displayName: $0.profile.displayName)
            },
            unavailable: unavailable)
        return call("pluginInventory", fallback: []) { try PowerUpCore.pluginInventory(input: input) }
    }

    /// `<kind>:<id>`, the key `disabledPlugins` holds.
    static func pluginKey(_ kind: PluginKind, _ id: String) -> String {
        call("pluginKey", fallback: "\(kind == .profile ? "profile" : "harness"):\(id)") {
            try PowerUpCore.pluginKey(kind: kind, id: id)
        }
    }
}

extension CorePluginEntry {
    /// A row's identity in a list: its key and where it came from, since one
    /// profile id can arrive from a file and a connection at once.
    var rowID: String {
        switch source {
        case .builtIn: return key
        case .userFile(let fileName): return "\(key)@file:\(fileName)"
        case .connection(let connection): return "\(key)@connection:\(connection)"
        }
    }
}

extension AppConfig {
    /// Whether pickers show the plugin with this key.
    func isPluginEnabled(_ key: String) -> Bool { !disabledPlugins.contains(key) }

    /// Whether pickers show this profile.
    func isProfileEnabled(_ profileID: String) -> Bool {
        isPluginEnabled(CoreBridge.pluginKey(.profile, profileID))
    }

    /// Whether pickers show this harness (`claude`, `acp:<agent>`).
    func isHarnessEnabled(_ harnessID: String) -> Bool {
        isPluginEnabled(CoreBridge.pluginKey(.harness, harnessID))
    }

    /// Turns a plugin on or off through the core; unchanged when it fails.
    mutating func setPlugin(_ key: String, enabled: Bool) {
        if let next = CoreBridge.settingPlugin(self, key: key, enabled: enabled) { self = next }
    }

    /// Trusts a registered device's profile or not, through the core;
    /// unchanged when it fails.
    mutating func setDeviceTrust(_ profileID: String, trusted: Bool) {
        if let next = CoreBridge.settingDeviceTrust(self, profileID: profileID, trusted: trusted) { self = next }
    }
}
