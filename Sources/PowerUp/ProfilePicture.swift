import Foundation

/// A built-in profile drawn as plain shapes (DESIGN v2.54, #254): the
/// Buttons editor's picture. One shape per control, with a short label, and
/// the body's outline, on an abstract `width` × `height` canvas the view
/// scales with aspect fit. The core builds it (`picture::built_in_picture`);
/// the conversion lives in CoreBridge.swift, so this file never imports the
/// core. It is not a mapping and the config never stores it.
struct ProfilePicture: Equatable {
    enum Shape: Equatable {
        case circle
        case roundedRect
        case capsule
    }

    /// One piece of the body's outline; drawn, never picked.
    struct Part: Equatable {
        var shape: Shape
        var x: Int
        var y: Int
        var width: Int
        var height: Int
    }

    /// One control's shape and short label.
    struct Control: Equatable, Identifiable {
        var controlID: String
        var shape: Shape
        var x: Int
        var y: Int
        var width: Int
        var height: Int
        var label: String
        var id: String { controlID }
    }

    var profileID: String
    var width: Int
    var height: Int
    var body: [Part]
    var controls: [Control]

    /// The picture of a built-in profile, read from the core once; nil for
    /// any other id. A registered device or a profile file has none, so its
    /// editor is the list (ids are compared exactly).
    static func builtIn(forProfileID profileID: String) -> ProfilePicture? {
        cache[profileID]
    }

    private static let cache: [String: ProfilePicture] = {
        var pictures: [String: ProfilePicture] = [:]
        for id in DeviceProfile.builtInIDs {
            pictures[id] = CoreBridge.builtInPicture(profileID: id)
        }
        return pictures
    }()
}
