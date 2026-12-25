import Foundation
import XCTest
@testable import Po0System

final class PrimarySystemDNSControllerTests: XCTestCase {
    private var root: URL!
    private var storePath: String { root.appendingPathComponent("primary-system-dns.json").path }

    override func setUpWithError() throws {
        root = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
            .appendingPathComponent("PrimarySystemDNSControllerTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private final class FakeDNS {
        var servers: [String: [String]] = [:]
        var writes: [[String]] = []
        var failWrites = false
        var failNextReadAfterWrite = false
        private var failRead = false

        func runner(_ arguments: [String]) -> (status: Int32, output: String) {
            guard let command = arguments.first else { return (-1, "") }
            if command == "-getdnsservers" {
                guard arguments.count == 2 else { return (-1, "") }
                if failRead {
                    failRead = false
                    return (1, "")
                }
                guard let current = servers[arguments[1]] else { return (1, "") }
                if current.isEmpty {
                    return (0, "There aren't any DNS Servers set on \(arguments[1]).\n")
                }
                return (0, current.joined(separator: "\n") + "\n")
            }
            if command == "-setdnsservers" {
                guard arguments.count >= 3 else { return (-1, "") }
                writes.append(arguments)
                if failWrites { return (1, "") }
                if failNextReadAfterWrite {
                    failNextReadAfterWrite = false
                    failRead = true
                }
                let values = Array(arguments.dropFirst(2))
                servers[arguments[1]] = values == ["Empty"] ? [] : values
                return (0, "")
            }
            return (-1, "")
        }
    }

    private let wifi = NetworkServiceRecord(id: "1", interfaceName: "en0", userDefinedName: "Wi-Fi")
    private let wired = NetworkServiceRecord(id: "2", interfaceName: "en9", userDefinedName: "USB LAN")
    private let fallback = SystemDNSPlanner.fallback

    private func controller(
        _ fake: FakeDNS,
        storePath: String? = nil,
        serviceNameResolver: PrimarySystemDNSController.ServiceNameResolver? = nil
    ) -> PrimarySystemDNSController {
        PrimarySystemDNSController(
            storePath: storePath ?? self.storePath,
            runner: fake.runner,
            serviceNameResolver: serviceNameResolver
        )
    }

    private func apply(_ fake: FakeDNS, _ controller: PrimarySystemDNSController, service: NetworkServiceRecord? = nil) {
        controller.reconcile(active: true, service: service ?? wifi)
        controller.waitForPendingWork()
    }

    private func storedRecords() throws -> [SystemDNSPatch] {
        try SystemDNSRecordStore.load(storePath)
    }

    func testApplyPersistsBeforeWritingAndRestoreClearsRecord() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(fake.writes, [["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback]])
        XCTAssertEqual(
            try storedRecords(),
            [SystemDNSPatch(
                serviceID: "1",
                service: "Wi-Fi",
                servers: ["1.1.1.1"],
                applied: ["1.1.1.1", fallback]
            )]
        )
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
        XCTAssertEqual(fake.writes.count, 2)
    }

    func testRestoreFailureKeepsRecordAndRetriesViaStop() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        fake.failWrites = true
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertTrue(FileManager.default.fileExists(atPath: storePath))
        XCTAssertEqual(try storedRecords().map(\.service), ["Wi-Fi"])
        fake.failWrites = false
        controller.stop()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testRestartVerifiesPersistedRecordAndStopRestoresIt() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        apply(fake, controller(fake))
        let restarted = controller(fake)
        apply(fake, restarted)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(fake.writes.count, 1)
        XCTAssertTrue(FileManager.default.fileExists(atPath: storePath))
        restarted.stop()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testTargetThatAlreadyContainsFallbackDoesNotCreateRecord() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1", fallback]
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.writes.count, 0)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testUserTakeoverIsRememberedForSession() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        let writesAfterApply = fake.writes.count
        fake.servers["Wi-Fi"] = ["9.9.9.9"]
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.writes.count, writesAfterApply)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.writes.count, writesAfterApply)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testTunReconnectRestoresThenReapplies() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertTrue(FileManager.default.fileExists(atPath: storePath))
    }

    func testSwitchingServiceRestoresOldBeforeApplyingNew() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        fake.servers["USB LAN"] = []
        let controller = controller(fake)
        apply(fake, controller)
        apply(fake, controller, service: wired)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(fake.servers["USB LAN"], [fallback])
        XCTAssertEqual(try storedRecords().map(\.service), ["USB LAN"])
        XCTAssertEqual(
            fake.writes,
            [
                ["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback],
                ["-setdnsservers", "Wi-Fi", "1.1.1.1"],
                ["-setdnsservers", "USB LAN", fallback],
            ]
        )
    }

    func testMissingVisibleServiceKeepsRecordUntilRestore() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        controller.reconcile(active: true, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertTrue(FileManager.default.fileExists(atPath: storePath))
        let unnamed = NetworkServiceRecord(id: "1", interfaceName: "en0")
        controller.reconcile(active: true, service: unnamed)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertTrue(FileManager.default.fileExists(atPath: storePath))
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testPersistenceFailurePreventsDNSPatch() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let missingDirectory = root.appendingPathComponent("missing", isDirectory: true)
        let controller = controller(fake, storePath: missingDirectory.appendingPathComponent("records.json").path)
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(fake.writes.count, 0)
    }

    func testWriteFailureRemovesPersistedRecord() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        fake.failWrites = true
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(fake.writes.count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testUserModifiedDNSIsNotOverwrittenDuringRestore() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        let writesAfterApply = fake.writes.count
        fake.servers["Wi-Fi"] = ["9.9.9.9"]
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.writes.count, writesAfterApply)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testCorruptRecordFilePreventsAnyChange() throws {
        try Data("corrupt".utf8).write(to: URL(fileURLWithPath: storePath))
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.writes.count, 0)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(try String(contentsOfFile: storePath, encoding: .utf8), "corrupt")
    }

    func testStopIsTerminalForLaterReconciles() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        controller.stop()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
        let writes = fake.writes.count
        controller.reconcile(active: true, service: wifi)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.writes.count, writes)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testRenamedServiceRestoresByCurrentDisplayName() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake, serviceNameResolver: { $0 == "1" ? "Home Wi-Fi" : nil })
        apply(fake, controller)
        fake.servers["Home Wi-Fi"] = fake.servers.removeValue(forKey: "Wi-Fi")
        let renamed = NetworkServiceRecord(id: "1", interfaceName: "en0", userDefinedName: "Home Wi-Fi")
        apply(fake, controller, service: renamed)
        XCTAssertEqual(fake.servers["Home Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(try storedRecords().first?.service, "Home Wi-Fi")
        XCTAssertEqual(try storedRecords().first?.serviceID, "1")
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Home Wi-Fi"], ["1.1.1.1"])
        XCTAssertNil(fake.servers["Wi-Fi"])
        XCTAssertEqual(
            fake.writes,
            [
                ["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback],
                ["-setdnsservers", "Home Wi-Fi", "1.1.1.1"],
            ]
        )
    }

    func testRenamedOldServiceRestoredBeforeApplyingNew() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        fake.servers["USB LAN"] = []
        let controller = controller(fake, serviceNameResolver: { $0 == "1" ? "Home Wi-Fi" : nil })
        apply(fake, controller)
        fake.servers["Home Wi-Fi"] = fake.servers.removeValue(forKey: "Wi-Fi")
        apply(fake, controller, service: wired)
        XCTAssertEqual(fake.servers["Home Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(fake.servers["USB LAN"], [fallback])
        XCTAssertNil(fake.servers["Wi-Fi"])
        XCTAssertEqual(fake.writes.count, 3)
        XCTAssertEqual(fake.writes[1], ["-setdnsservers", "Home Wi-Fi", "1.1.1.1"])
        XCTAssertEqual(try storedRecords().map(\.service), ["USB LAN"])
        XCTAssertEqual(try storedRecords().first?.serviceID, "2")
    }

    func testRemovedServiceDoesNotBlockOrWriteOldName() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        fake.servers["USB LAN"] = []
        let controller = controller(fake, serviceNameResolver: { _ in nil })
        apply(fake, controller)
        fake.servers["Wi-Fi"] = ["9.9.9.9"]
        apply(fake, controller, service: wired)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.servers["USB LAN"], [fallback])
        XCTAssertEqual(fake.writes.count, 2)
        XCTAssertEqual(fake.writes[1], ["-setdnsservers", "USB LAN", fallback])
        XCTAssertEqual(try storedRecords().map(\.service), ["USB LAN"])
    }

    func testLegacyUnreadableServiceIsIsolatedFromNewTarget() throws {
        try SystemDNSRecordStore.save(
            [
                SystemDNSPatch(
                    service: "Gone Wi-Fi",
                    servers: ["1.1.1.1"],
                    applied: ["1.1.1.1", fallback]
                ),
            ],
            to: storePath
        )
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(fake.writes, [["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback]])
        XCTAssertEqual(
            try storedRecords(),
            [SystemDNSPatch(
                serviceID: "1",
                service: "Wi-Fi",
                servers: ["1.1.1.1"],
                applied: ["1.1.1.1", fallback]
            )]
        )
    }

    func testUserDeletedFallbackThenSwitchingDoesNotReapply() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = []
        fake.servers["USB LAN"] = []
        let controller = controller(fake, serviceNameResolver: {
            switch $0 {
            case "1": return "Wi-Fi"
            case "2": return "USB LAN"
            default: return nil
            }
        })
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], [fallback])
        fake.servers["Wi-Fi"] = []
        apply(fake, controller, service: wired)
        XCTAssertEqual(fake.servers["Wi-Fi"], [])
        XCTAssertEqual(fake.servers["USB LAN"], [fallback])
        XCTAssertEqual(fake.writes.count, 2)
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], [])
        XCTAssertEqual(fake.servers["USB LAN"], [])
        XCTAssertEqual(fake.writes.count, 3)
        XCTAssertEqual(fake.writes.last, ["-setdnsservers", "USB LAN", "Empty"])
        XCTAssertTrue(try storedRecords().isEmpty)
    }

    func testRestorePendingIsNotMistakenForUserTakeover() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake, serviceNameResolver: { $0 == "1" ? "Wi-Fi" : nil })
        apply(fake, controller)
        fake.failNextReadAfterWrite = true
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])
        XCTAssertEqual(try storedRecords().first?.restorePending, true)
        let writesBeforeReapply = fake.writes.count
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(fake.writes.count, writesBeforeReapply + 1)
        XCTAssertEqual(try storedRecords().first?.restorePending, false)
        XCTAssertEqual(try storedRecords().first?.serviceID, "1")
    }

    func testUserTakeoverDuringRestoreBlocksReapply() throws {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = controller(fake, serviceNameResolver: { $0 == "1" ? "Wi-Fi" : nil })
        apply(fake, controller)
        fake.servers["Wi-Fi"] = ["9.9.9.9"]
        controller.reconcile(active: false, service: nil)
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.writes.count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
        apply(fake, controller)
        XCTAssertEqual(fake.servers["Wi-Fi"], ["9.9.9.9"])
        XCTAssertEqual(fake.writes.count, 1)
        XCTAssertFalse(FileManager.default.fileExists(atPath: storePath))
    }

    func testLegacyRecordIsMigratedToStableServiceID() throws {
        try SystemDNSRecordStore.save(
            [
                SystemDNSPatch(
                    service: "Wi-Fi",
                    servers: ["1.1.1.1"],
                    applied: ["1.1.1.1", fallback]
                ),
            ],
            to: storePath
        )
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1", fallback]
        let controller = controller(fake)
        apply(fake, controller)
        XCTAssertEqual(fake.writes.count, 0)
        XCTAssertEqual(
            try storedRecords(),
            [SystemDNSPatch(
                serviceID: "1",
                service: "Wi-Fi",
                servers: ["1.1.1.1"],
                applied: ["1.1.1.1", fallback]
            )]
        )
    }
}
