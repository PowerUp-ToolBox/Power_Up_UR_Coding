import Foundation

/// A built-in profile drawn as an original illustration (DESIGN v2.73,
/// #299; first v2.54): the button editor's picture. The body's art, then
/// per control one hit shape (what a click picks), its details and a short
/// label, on a `width` × `height` canvas the view scales with aspect fit.
/// Every colour is a `Role` the view maps to a `Theme` colour. The core
/// builds it (`picture::built_in_picture`); the conversion lives in
/// CoreBridge.swift, so this file never imports the core. It is not a
/// mapping and the config never stores it.
struct ProfilePicture: Equatable {
    /// The colour a piece of art is drawn in, by what it is.
    enum Role: Equatable {
        case shell
        case shellLight
        case shellDark
        case well
        case line
        case keyFill
        case keyStroke
        case label
        case accent
    }

    /// What the view does with a piece of body art beyond drawing it.
    enum Tag: Equatable {
        /// A light-bar strip: the light bar's colour while the pad shows
        /// one, else the line colour (v2.72 C.2).
        case lightbar
        /// A plate under keys, shortened by what a crop leaves out.
        case deck
    }

    /// One piece of a path, in canvas units.
    enum Segment: Equatable {
        case move(CGPoint)
        case line(CGPoint)
        case quad(control: CGPoint, to: CGPoint)
        case cubic(control1: CGPoint, control2: CGPoint, to: CGPoint)
        case close
    }

    /// A shape, in canvas units.
    enum Geometry: Equatable {
        case path([Segment])
        case circle(center: CGPoint, radius: CGFloat)
        case ellipse(CGRect)
        case rect(CGRect, cornerRadius: CGFloat)
    }

    /// One shape and how it is painted. A missing fill or stroke is not
    /// painted; the opacities multiply.
    struct Art: Equatable {
        var geometry: Geometry
        var fill: Role?
        var stroke: Role?
        var strokeWidth: CGFloat
        var opacity: Double
        var fillOpacity: Double
        var strokeOpacity: Double
        var dash: [CGFloat]
        var roundCaps: Bool
        var roundJoins: Bool
        var tag: Tag?
        /// Body art drawn only when this control is (a key's keycap).
        var controlID: String?
        var bounds: CGRect
    }

    /// One control: its hit shape, the details over it and its label,
    /// centred on `labelCenter`.
    struct Control: Equatable, Identifiable {
        var controlID: String
        var hit: Art
        var details: [Art]
        var label: String
        var labelCenter: CGPoint
        var labelSize: CGFloat
        var labelOpacity: Double
        /// The hit shape's bounds.
        var bounds: CGRect
        var id: String { controlID }
    }

    var profileID: String
    var width: CGFloat
    var height: CGFloat
    var body: [Art]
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
