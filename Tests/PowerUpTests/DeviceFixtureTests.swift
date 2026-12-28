import XCTest
@testable import PowerUp

/// Plays the `Tests/Fixtures/device/` case tables (spec #97, slice 2.2)
/// against the Swift app: the control-kind rule, profile decoding, the
/// built-in DualSense profile, the Controller slot rule and the hold rule. The Rust core plays the same files
/// (`rust/powerup-core/tests/device.rs`).
final class DeviceFixtureTests: XCTestCase {

    private static let area = "device"

    // MARK: control-kind.json

    /// Through a whole control, as a profile file holds it. The kind written
    /// back is checked too: the legacy `hold` must never reappear.
    func testControlKindTable() throws {
        let fileName = "control-kind.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: String.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            let control: JSONValue = .object([
                "id": .string("c"), "kind": .string(fixtureCase.input),
                "displayName": .string("C"), "symbolName": .string("circle"),
            ])
            let decoded = try? JSONDecoder().decode(ControlDescriptor.self,
                                                    from: JSONEncoder().encode(control))
            let actual: JSONValue = decoded.map { .string($0.kind.rawValue) } ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
            if let decoded {
                XCTAssertEqual(try JSONValue(encoding: decoded)["kind"], actual,
                               "\(fileName) case \(fixtureCase.name): the kind written back")
            }
        }
    }

    // MARK: profile-decode.json

    func testProfileDecodeTable() throws {
        let fileName = "profile-decode.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: JSONValue.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            let profile = try? JSONDecoder().decode(DeviceProfile.self,
                                                    from: JSONEncoder().encode(fixtureCase.input))
            let actual = try profile.map { try JSONValue(encoding: $0) } ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    // MARK: dualsense-profile.json

    func testDualSenseProfileTable() throws {
        let fileName = "dualsense-profile.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: JSONValue.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        let actual = try JSONValue(encoding: DeviceProfile.dualSense)
        for fixtureCase in file.cases {
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
            // The table's order is the enum's, so the editor lists the
            // controls the same way on both sides.
            guard case .array(let controls)? = fixtureCase.expected["controls"] else {
                return XCTFail("\(fileName) case \(fixtureCase.name): no controls list")
            }
            XCTAssertEqual(controls.compactMap { $0["id"]?.stringValue },
                           ControllerButton.allCases.map(\.rawValue))
        }
    }

    // MARK: built-in-profiles.json

    private struct BuiltInInput: Decodable {
        let profileID: String
    }

    func testBuiltInProfileTable() throws {
        let fileName = "built-in-profiles.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: BuiltInInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            let profile = DeviceProfile.builtIn(id: fixtureCase.input.profileID)
            let actual = try profile.map { try JSONValue(encoding: $0) } ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
            guard fixtureCase.expected != .null else { continue }
            // Round trip: the stored object reads back as the same profile.
            let read = try JSONDecoder().decode(DeviceProfile.self,
                                                from: JSONEncoder().encode(fixtureCase.expected))
            XCTAssertEqual(read, profile, "\(fileName) case \(fixtureCase.name): round trip")
        }
    }

    // MARK: profile-pictures.json

    private struct PictureExpected: Decodable, Equatable {
        let width: Int
        let height: Int
        let bodyArt: Int
        let lightBarArt: Int
        let deckArt: Int
        let controlIds: [String]
        let labels: [String]
    }

    func testProfilePictureTable() throws {
        let fileName = "profile-pictures.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: BuiltInInput.self, expected: PictureExpected?.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        XCTAssertFalse(file.cases.isEmpty)
        for fixtureCase in file.cases {
            let id = fixtureCase.input.profileID
            let actual = ProfilePicture.builtIn(forProfileID: id).map {
                PictureExpected(width: Int($0.width), height: Int($0.height), bodyArt: $0.body.count,
                                lightBarArt: $0.body.filter { $0.tag == .lightbar }.count,
                                deckArt: $0.body.filter { $0.tag == .deck }.count,
                                controlIds: $0.controls.map(\.controlID), labels: $0.controls.map(\.label))
            }
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
            // The cache and the bridge give the same picture.
            XCTAssertEqual(CoreBridge.builtInPicture(profileID: id), ProfilePicture.builtIn(forProfileID: id),
                           "\(fileName) case \(fixtureCase.name)")
        }
    }

    // MARK: element-controls.json

    private struct ElementInput: Decodable {
        let profileID: String
        let element: String
    }

    func testElementControlTable() throws {
        let fileName = "element-controls.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: ElementInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            let control = CoreBridge.control(forElement: fixtureCase.input.element,
                                             profileID: fixtureCase.input.profileID)
            let actual = control.map(JSONValue.string) ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    // MARK: key-sequence.json

    private struct KeySequenceInput: Decodable {
        struct Event: Decodable {
            let key: String
            let down: Bool
            let isRepeat: Bool
            let hasCommandModifier: Bool
        }
        let profileID: String
        let events: [Event]
        let releaseAll: Bool
    }

    func testKeySequenceTable() throws {
        let fileName = "key-sequence.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: KeySequenceInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        func descriptor(_ control: String, _ phase: ControlPhase) -> JSONValue {
            .object(["control": .string(control), "phase": .string(phase == .began ? "began" : "ended")])
        }
        for fixtureCase in file.cases {
            var state = CoreBridge.KeyState()
            var phases: [JSONValue] = []
            for event in fixtureCase.input.events {
                let step = CoreBridge.keyStep(
                    profileID: fixtureCase.input.profileID, state: state,
                    event: CoreBridge.KeyEvent(key: event.key, down: event.down,
                                               isRepeat: event.isRepeat,
                                               hasCommandModifier: event.hasCommandModifier))
                state = step.state
                if let phase = step.phase { phases.append(descriptor(phase.control, phase.phase)) }
            }
            if fixtureCase.input.releaseAll {
                for control in CoreBridge.keyReleaseAll(state) { phases.append(descriptor(control, .ended)) }
            }
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: .array(phases)) {
                XCTFail(failure)
            }
        }
    }

    func testNoXboxControlIDIsADualSenseID() throws {
        let xbox = try XCTUnwrap(DeviceProfile.builtIn(id: DeviceProfile.xboxID))
        let dualSense = Set(DeviceProfile.dualSense.controls.map(\.id))
        XCTAssertFalse(xbox.controls.isEmpty)
        for control in xbox.controls {
            XCTAssertFalse(dualSense.contains(control.id), "xbox reuses the DualSense id \(control.id)")
        }
    }

    func testTheBuiltInIDsMatchTheCore() {
        for id in DeviceProfile.builtInIDs {
            XCTAssertEqual(DeviceProfile.builtIn(id: id)?.id, id)
        }
    }

    // MARK: slot-selection.json

    func testSlotSelectionTable() throws {
        let fileName = "slot-selection.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: JSONValue.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            guard case .array(let listed)? = fixtureCase.input["mostRecentlyConnectedFirst"] else {
                throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): no controller list")
            }
            let pinnedID: String?
            switch fixtureCase.input["pinnedID"] {
            case .null?: pinnedID = nil
            case .string(let id)?: pinnedID = id
            default:
                throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): pinnedID must be a string or null")
            }
            let slot = ControllerSlotSelector(
                mostRecentlyConnectedFirst: try listed.map { try ConnectedController(fixture: $0) },
                pinnedID: pinnedID
            )
            let actual = slot.active?.fixtureDescriptor ?? .null
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    // MARK: connection-identity.json

    struct IdentityInput: Decodable {
        let kind: String
        let name: String
        let taken: [String]
    }

    func testConnectionIdentityTable() throws {
        let fileName = "connection-identity.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: IdentityInput.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        for fixtureCase in file.cases {
            let input = fixtureCase.input
            let identity = ControllerService.connectionIdentity(kind: input.kind, name: input.name,
                                                                taken: Set(input.taken))
            let actual = JSONValue.object(["id": .string(identity.id), "displayName": .string(identity.displayName)])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
    }

    // MARK: hold-rule.json

    /// One tracker per case, starting idle; the steps play in order, as the
    /// AppState adapter feeds presses, releases and the forced release.
    func testHoldRuleTable() throws {
        let fileName = "hold-rule.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: JSONValue.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        var seen = Set<String>()
        for fixtureCase in file.cases {
            guard case .array(let steps)? = fixtureCase.input["steps"] else {
                throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): no steps")
            }
            var tracker = HoldTracker()
            var effects: [JSONValue] = []
            for step in steps {
                let effect: HoldEffect
                if step["releaseAll"] == .bool(true) {
                    effect = tracker.releaseAll()
                } else {
                    guard let action = step["action"], let control = step["control"]?.stringValue,
                          let phase = step["phase"]?.stringValue,
                          case .bool(let toggle)? = step["toggleCaptureActive"] else {
                        throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): bad step \(step)")
                    }
                    effect = tracker.effect(for: try Action(fixture: action), control: control,
                                            phase: try ControlPhase(fixture: phase),
                                            toggleCaptureActive: toggle)
                }
                effects.append(effect.fixtureDescriptor)
                if let name = effect.fixtureDescriptor["effect"]?.stringValue { seen.insert(name) }
            }
            let actual: JSONValue = .object([
                "effects": .array(effects),
                "owner": tracker.owner.map { .string($0) } ?? .null,
            ])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
        // The table speaks the whole effect vocabulary, so the Rust side
        // playing it checks every name.
        XCTAssertEqual(seen, ["beginCapture", "endCapture", "cancelCapture", "deliver", "ignore"])
    }

    // MARK: test-mode.json

    /// One test tracker per case, starting idle with nothing down; the steps
    /// play in order, as the AppState adapter reports presses in test mode
    /// (DESIGN v2.55).
    func testTestModeTable() throws {
        let fileName = "test-mode.json"
        let file = try TextSafetyFixtures.load(fileName, area: Self.area,
                                               input: JSONValue.self, expected: JSONValue.self)
        TextSafetyFixtures.assertWellFormed(file, fileName)
        var seen = Set<String>()
        for fixtureCase in file.cases {
            guard case .array(let steps)? = fixtureCase.input["steps"] else {
                throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): no steps")
            }
            var tracker = TestModeTracker()
            var effects: [JSONValue] = []
            for step in steps {
                guard let action = step["action"], let control = step["control"]?.stringValue,
                      let phase = step["phase"]?.stringValue,
                      case .bool(let toggle)? = step["toggleCaptureActive"] else {
                    throw FixtureValueError(description: "\(fileName) case \(fixtureCase.name): bad step \(step)")
                }
                let effect = tracker.report(for: try Action(fixture: action), control: control,
                                            phase: try ControlPhase(fixture: phase),
                                            toggleCaptureActive: toggle)
                effects.append(effect.fixtureDescriptor)
                if let name = effect.fixtureDescriptor["effect"]?.stringValue { seen.insert(name) }
            }
            let actual: JSONValue = .object([
                "effects": .array(effects),
                "owner": tracker.owner.map { .string($0) } ?? .null,
                "down": .array(tracker.down.map { .string($0) }),
            ])
            if let failure = TextSafetyFixtures.mismatch(in: fileName, fixtureCase, actual: actual) {
                XCTFail(failure)
            }
        }
        XCTAssertEqual(seen, ["beginCapture", "endCapture", "cancelCapture", "deliver", "ignore"])
    }
}
