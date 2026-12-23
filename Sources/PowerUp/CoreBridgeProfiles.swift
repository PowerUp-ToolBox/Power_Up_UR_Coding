import Foundation
import PowerUpCore

/// Profile files (DESIGN v2.24): a device profile a person drops in their
/// profiles folder, read by the core (`profile_file`).

/// How a profile recognises its hardware; every rule given must hold.
struct ProfileMatch: Equatable {
    var vendorID: Int64?
    var productID: Int64?
    var productCategory: String?
    var namePattern: String?
}

/// One profile file, read.
struct ProfileFile: Equatable {
    var profile: DeviceProfile
    /// The layout used while the person has stored none for this profile.
    var defaultMapping: DeviceMapping
    var match: ProfileMatch?
    /// The reserved report object's JSON text, kept and never interpreted.
    var reportJSON: String?
}

/// A profile the loader kept, and a file it skipped.
struct LoadedProfile: Equatable, Identifiable {
    var fileName: String
    var file: ProfileFile
    var id: String { file.profile.id }
}

struct ProfileProblem: Equatable, Identifiable {
    var fileName: String
    var message: String
    var id: String { fileName }
}

/// What the platform knows about a connected device, for the match rule.
struct DeviceIdentity: Equatable {
    var vendorID: Int64?
    var productID: Int64?
    var productCategory: String?
    var name: String
}

extension CoreBridge {

    /// One profile file's text read: the file, or the sentence to show
    /// beside its name. A core failure reads as a problem too.
    static func parseProfileFile(_ text: String) -> Result<ProfileFile, ProfileFileError> {
        call("parseProfileFile", fallback: .failure(ProfileFileError(message: "PowerUp couldn't read it."))) {
            let parse = try PowerUpCore.parseProfileFile(text: text)
            if let file = parse.file { return .success(ProfileFile(file)) }
            return .failure(ProfileFileError(message: parse.error ?? "PowerUp couldn't read it."))
        }
    }

    /// The profiles folder's files loaded (`profile_file::load_profiles`):
    /// which are read, in name order, and why any were skipped.
    static func loadProfiles(_ files: [(name: String, bytes: Data)]) -> (profiles: [LoadedProfile], problems: [ProfileProblem]) {
        call("loadProfiles", fallback: ([], [])) {
            let load = try PowerUpCore.loadProfiles(sources: files.map {
                CoreProfileSource(fileName: $0.name, bytes: $0.bytes)
            })
            return (load.profiles.map { LoadedProfile(fileName: $0.fileName, file: ProfileFile($0.file)) },
                    load.problems.map { ProfileProblem(fileName: $0.fileName, message: $0.message) })
        }
    }

    /// The id of the profile, given in load order, that attaches to a
    /// device; nil for none or when the core fails.
    static func matchingProfileID(_ profiles: [LoadedProfile], device: DeviceIdentity) -> String? {
        call("matchingProfileID", fallback: nil) {
            try PowerUpCore.matchingProfileId(
                candidates: profiles.map {
                    CoreProfileCandidate(profileId: $0.file.profile.id, matchRule: $0.file.match.map(CoreProfileMatch.init))
                },
                device: CoreDeviceIdentity(vendorId: device.vendorID, productId: device.productID,
                                           productCategory: device.productCategory, name: device.name))
        }
    }
}

struct ProfileFileError: Error, Equatable {
    var message: String
}

extension ProfileFile {
    /// The core's profile file record as the app's.
    init(_ core: CoreProfileFile) {
        self.init(profile: DeviceProfile(core.profile),
                  defaultMapping: core.defaultMapping.mapValues(Action.init),
                  match: core.matchRule.map(ProfileMatch.init),
                  reportJSON: core.reportJson)
    }
}

private extension ProfileMatch {
    init(_ core: CoreProfileMatch) {
        self.init(vendorID: core.vendorId, productID: core.productId,
                  productCategory: core.productCategory, namePattern: core.namePattern)
    }
}

private extension CoreProfileMatch {
    init(_ match: ProfileMatch) {
        self.init(vendorId: match.vendorID, productId: match.productID,
                  productCategory: match.productCategory, namePattern: match.namePattern)
    }
}

/// The person's profiles folder, scanned at start-up and on Rescan
/// (DESIGN v2.24): `~/Library/Application Support/PowerUp/Profiles/` on
/// macOS. Only reads; a missing folder is an empty one.
@MainActor
final class ProfileLibrary: ObservableObject {
    @Published private(set) var profiles: [LoadedProfile] = []
    @Published private(set) var problems: [ProfileProblem] = []

    let directory: URL

    /// The folder PowerUp looks in.
    nonisolated static var defaultDirectory: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent("Library/Application Support")
        return base.appendingPathComponent("PowerUp/Profiles", isDirectory: true)
    }

    /// - Parameter directory: nil is the real folder; a test passes a sandbox.
    init(directory: URL? = nil) {
        self.directory = directory ?? Self.defaultDirectory
    }

    /// Reads the folder again. Files are read directly in it, not in
    /// subfolders; one that cannot be read is reported like an invalid one.
    func rescan() {
        let names = (try? FileManager.default.contentsOfDirectory(atPath: directory.path)) ?? []
        var files: [(name: String, bytes: Data)] = []
        var unreadable: [ProfileProblem] = []
        for name in names where name.lowercased().hasSuffix(".json") && !name.hasPrefix(".") {
            let url = directory.appendingPathComponent(name)
            var isDirectory: ObjCBool = false
            guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDirectory),
                  !isDirectory.boolValue else { continue }
            if let data = try? Data(contentsOf: url) {
                files.append((name, data))
            } else {
                unreadable.append(ProfileProblem(fileName: name, message: "PowerUp couldn't open it."))
            }
        }
        let load = CoreBridge.loadProfiles(files)
        profiles = load.profiles
        problems = (load.problems + unreadable).sorted { Array($0.fileName.utf8).lexicographicallyPrecedes(Array($1.fileName.utf8)) }
    }

    /// The loaded profile with this id, if any.
    func profile(id: String) -> LoadedProfile? {
        profiles.first { $0.id == id }
    }
}
