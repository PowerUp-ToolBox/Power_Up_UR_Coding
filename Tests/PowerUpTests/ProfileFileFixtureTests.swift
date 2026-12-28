import XCTest
@testable import PowerUp

/// Plays `Tests/Fixtures/device/profile-file.json`, `profile-load.json`,
/// `profile-match.json` and `pad-profile.json` (DESIGN v2.24, v2.61)
/// through the bridge; the Rust core plays the same files
/// (`rust/powerup-core/tests/profile_file.rs`).
final class ProfileFileFixtureTests: XCTestCase {

    private static let area = "device"

    private func matchValue(_ match: ProfileMatch?) -> JSONValue {
        guard let match else { return .null }
        var object: [String: JSONValue] = [:]
        if let id = match.vendorID { object["vendorID"] = .integer(id) }
        if let id = match.productID { object["productID"] = .integer(id) }
        if let category = match.productCategory { object["productCategory"] = .string(category) }
        if let pattern = match.namePattern { object["namePattern"] = .string(pattern) }
        return .object(object)
    }

    private func normalized(_ file: ProfileFile) throws -> JSONValue {
        let report: JSONValue = try file.reportJSON.map {
            try JSONDecoder().decode(JSONValue.self, from: Data($0.utf8))
        } ?? .null
        // Each element binding is written back on its control.
        var profile = try JSONValue(encoding: file.profile)
        if case .object(var fields) = profile, case .array(let controls)? = fields["controls"] {
            fields["controls"] = .array(controls.map { control in
                guard case .object(var object) = control, let id = control["id"]?.stringValue,
                      let element = file.elementControls.first(where: { $0.value == id })?.key else { return control }
                object["element"] = .string(element)
                return .object(object)
            })
            profile = .object(fields)
        }
        return .object([
            "formatVersion": .integer(1),
            "profile": profile,
            "defaultMapping": .object(try file.defaultMapping.mapValues { action in
                try JSONDecoder().decode(JSONValue.self, from: Data((CoreBridge.wireJSON(of: action) ?? "null").utf8))
            }),
            "match": matchValue(file.match),
            "report": report,
        ])
    }

    func testProfileFileTable() throws {
        let fileName = "profile-file.json"
        let table = try TextSafetyFixtures.load(fileName, area: Self.area, input: String.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        for fixtureCase in table.cases {
            let actual: JSONValue
            switch CoreBridge.parseProfileFile(fixtureCase.input) {
            case .success(let file): actual = try normalized(file)
            case .failure(let error): actual = .object(["error": .string(error.message)])
            }
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    private struct LoadInput: Decodable {
        struct File: Decodable {
            let name: String
            let text: JSONValue
        }
        let files: [File]
    }

    func testProfileLoadTable() throws {
        let fileName = "profile-load.json"
        let table = try TextSafetyFixtures.load(fileName, area: Self.area, input: LoadInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        for fixtureCase in table.cases {
            let files = try fixtureCase.input.files.map { (name: $0.name, bytes: try FixtureLine.bytes($0.text)) }
            let load = CoreBridge.loadProfiles(files)
            let actual: JSONValue = .object([
                "profiles": .array(load.profiles.map { .object(["file": .string($0.fileName), "id": .string($0.id)]) }),
                "problems": .array(load.problems.map { .object(["file": .string($0.fileName), "message": .string($0.message)]) }),
            ])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    private struct MatchInput: Decodable {
        struct Candidate: Decodable {
            let id: String
            let match: JSONValue
        }
        let profiles: [Candidate]
        let device: JSONValue
    }

    func testProfileMatchTable() throws {
        let fileName = "profile-match.json"
        let table = try TextSafetyFixtures.load(fileName, area: Self.area, input: MatchInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        func integer(_ value: JSONValue?) -> Int64? {
            if case .integer(let n)? = value { return n }
            return nil
        }
        for fixtureCase in table.cases {
            let profiles = fixtureCase.input.profiles.map { candidate -> LoadedProfile in
                var match: ProfileMatch?
                if case .object = candidate.match {
                    match = ProfileMatch(vendorID: integer(candidate.match["vendorID"]),
                                         productID: integer(candidate.match["productID"]),
                                         productCategory: candidate.match["productCategory"]?.stringValue,
                                         namePattern: candidate.match["namePattern"]?.stringValue)
                }
                return LoadedProfile(fileName: "", file: ProfileFile(
                    profile: DeviceProfile(id: candidate.id, displayName: "", controls: []),
                    defaultMapping: [:], match: match, reportJSON: nil))
            }
            let device = fixtureCase.input.device
            let identity = DeviceIdentity(vendorID: integer(device["vendorID"]),
                                          productID: integer(device["productID"]),
                                          productCategory: device["productCategory"]?.stringValue,
                                          name: device["name"]?.stringValue ?? "")
            let actual: JSONValue = CoreBridge.matchingProfileID(profiles, device: identity).map { .string($0) } ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }
}

extension ProfileFileFixtureTests {

    private struct PadInput: Decodable {
        struct Candidate: Decodable {
            let file: String
            let id: String
            let match: JSONValue
            let elements: [String: String]
        }
        let builtIn: String
        let device: JSONValue
        let profiles: [Candidate]
        let disabled: [String]
        let picked: String?
        let current: String?
    }

    func testPadProfileTable() throws {
        let fileName = "pad-profile.json"
        let table = try TextSafetyFixtures.load(fileName, area: "device", input: PadInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(table, fileName)
        func integer(_ value: JSONValue?) -> Int64? {
            if case .integer(let n)? = value { return n }
            return nil
        }
        for fixtureCase in table.cases {
            let input = fixtureCase.input
            let profiles = input.profiles.map { candidate -> LoadedProfile in
                var match: ProfileMatch?
                if case .object = candidate.match {
                    match = ProfileMatch(vendorID: integer(candidate.match["vendorID"]),
                                         productID: integer(candidate.match["productID"]),
                                         productCategory: candidate.match["productCategory"]?.stringValue,
                                         namePattern: candidate.match["namePattern"]?.stringValue)
                }
                return LoadedProfile(fileName: candidate.file, file: ProfileFile(
                    profile: DeviceProfile(id: candidate.id, displayName: "", controls: []),
                    defaultMapping: [:], match: match, reportJSON: nil, elementControls: candidate.elements))
            }
            let identity = DeviceIdentity(vendorID: integer(input.device["vendorID"]),
                                          productID: integer(input.device["productID"]),
                                          productCategory: input.device["productCategory"]?.stringValue,
                                          name: input.device["name"]?.stringValue ?? "")
            let resolved = CoreBridge.padProfile(builtInID: input.builtIn, device: identity, profiles: profiles,
                                                 disabled: input.disabled, picked: input.picked,
                                                 current: input.current)
            let actual: JSONValue = .object([
                "profile": .string(resolved.profileID),
                "source": .string(resolved.source.rawValue),
                "file": resolved.fileName.map(JSONValue.string) ?? .null,
                "reason": .string(resolved.reason),
            ])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
            if let file = input.profiles.first(where: { $0.file == resolved.fileName }) {
                XCTAssertEqual(resolved.elementControls, file.elements, fixtureCase.name)
            } else {
                XCTAssertEqual(resolved.elementControls, PadProfile.builtIn(resolved.profileID).elementControls,
                               fixtureCase.name)
            }
        }
    }
}

/// The profiles folder on disk: a sandbox folder, never the real one.
@MainActor
final class ProfileLibraryTests: XCTestCase {

    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("powerup-profiles-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: folder)
    }

    private func write(_ name: String, _ text: String) throws {
        try Data(text.utf8).write(to: folder.appendingPathComponent(name))
    }

    private let pedal = """
    {"formatVersion": 1, "id": "acme-pedal", "displayName": "Acme Pedal",
     "controls": [{"id": "left", "kind": "button", "displayName": "Left", "symbolName": "l.circle"}],
     "defaultMapping": {"left": {"pushToTalk": {}}}}
    """

    func testAMissingFolderIsEmpty() {
        let library = ProfileLibrary(directory: folder.appendingPathComponent("absent"))
        library.rescan()
        XCTAssertEqual(library.profiles, [])
        XCTAssertEqual(library.problems, [])
    }

    func testRescanPicksUpNewAndBrokenFiles() throws {
        let library = ProfileLibrary(directory: folder)
        library.rescan()
        XCTAssertEqual(library.profiles.count, 0)

        try write("pedal.json", pedal)
        try write("broken.json", "{")
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("sub.json"), withIntermediateDirectories: true)
        library.rescan()
        XCTAssertEqual(library.profiles.map(\.id), ["acme-pedal"])
        XCTAssertEqual(library.profile(id: "acme-pedal")?.file.defaultMapping["left"], .pushToTalk)
        XCTAssertEqual(library.problems, [ProfileProblem(fileName: "broken.json",
                                                         message: "It isn't valid JSON (line 1, column 1).")])

        try FileManager.default.removeItem(at: folder.appendingPathComponent("pedal.json"))
        library.rescan()
        XCTAssertEqual(library.profiles, [], "a removed file goes away on rescan")
    }

    func testTheRealFolderIsUnderPowerUpsSupportFolder() {
        XCTAssertTrue(ProfileLibrary.defaultDirectory.path.hasSuffix("Application Support/PowerUp/Profiles"))
    }
}
