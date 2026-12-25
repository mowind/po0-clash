import Foundation
import XCTest
@testable import Po0System

final class SystemDNSAutoSwitchTests: XCTestCase {
    private var root: URL!
    private var storePath: String { root.appendingPathComponent("primary-system-dns.json").path }

    override func setUpWithError() throws {
        root = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
            .appendingPathComponent("SystemDNSAutoSwitchTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private final class FakeDNS {
        var servers: [String: [String]] = [:]
        var writes: [[String]] = []

        func runner(_ arguments: [String]) -> (status: Int32, output: String) {
            guard let command = arguments.first else { return (-1, "") }
            if command == "-getdnsservers" {
                guard arguments.count == 2 else { return (-1, "") }
                guard let current = servers[arguments[1]] else { return (1, "") }
                if current.isEmpty {
                    return (0, "There aren't any DNS Servers set on \(arguments[1]).\n")
                }
                return (0, current.joined(separator: "\n") + "\n")
            }
            if command == "-setdnsservers" {
                guard arguments.count >= 3 else { return (-1, "") }
                writes.append(arguments)
                let values = Array(arguments.dropFirst(2))
                servers[arguments[1]] = values == ["Empty"] ? [] : values
                return (0, "")
            }
            return (-1, "")
        }
    }

    private final class AutoDNSOptions {
        var autoSet = true
        var reads = 0

        func read() -> Bool {
            reads += 1
            return autoSet
        }
    }

    private final class ContinuationBox {
        var continuations: [CheckedContinuation<Bool, Never>] = []
    }

    private final class ReconcileRecorder {
        var items: [(Bool, NetworkServiceRecord?)] = []
    }

    private let wifi = NetworkServiceRecord(id: "1", interfaceName: "en0", userDefinedName: "Wi-Fi")
    private let fallback = SystemDNSPlanner.fallback

    @MainActor
    private func makeController(_ fake: FakeDNS) -> PrimarySystemDNSController {
        PrimarySystemDNSController(
            storePath: storePath,
            runner: fake.runner,
            serviceNameResolver: { $0 == "1" ? "Wi-Fi" : nil }
        )
    }

    @MainActor
    func testAutoDNSEngineOptionsOnOffOnDrivesSystemDNS() async {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = makeController(fake)
        let autoSwitch = SystemDNSAutoSwitch(
            serviceProvider: { self.wifi },
            reconcile: { active, service in controller.reconcile(active: active, service: service) }
        )
        let options = AutoDNSOptions()

        autoSwitch.refresh(running: true, usesTun: true) {
            options.read()
        }
        await autoSwitch.waitForPendingWork()
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])

        options.autoSet = false
        autoSwitch.refresh(running: true, usesTun: true) {
            options.read()
        }
        await autoSwitch.waitForPendingWork()
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1"])

        options.autoSet = true
        autoSwitch.refresh(running: true, usesTun: true) {
            options.read()
        }
        await autoSwitch.waitForPendingWork()
        controller.waitForPendingWork()
        XCTAssertEqual(fake.servers["Wi-Fi"], ["1.1.1.1", fallback])
        XCTAssertEqual(
            fake.writes,
            [
                ["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback],
                ["-setdnsservers", "Wi-Fi", "1.1.1.1"],
                ["-setdnsservers", "Wi-Fi", "1.1.1.1", fallback],
            ]
        )
        XCTAssertEqual(options.reads, 3)
    }

    @MainActor
    func testStaleEngineOptionsReadCannotOverrideNewestDecision() async {
        let fake = FakeDNS()
        fake.servers["Wi-Fi"] = ["1.1.1.1"]
        let controller = makeController(fake)
        let recorder = ReconcileRecorder()
        let observed = SystemDNSAutoSwitch(
            serviceProvider: { self.wifi },
            reconcile: { active, service in
                recorder.items.append((active, service))
                controller.reconcile(active: active, service: service)
            }
        )
        let box = ContinuationBox()
        observed.refresh(running: true, usesTun: true) {
            return await withCheckedContinuation { (continuation: CheckedContinuation<Bool, Never>) in
                box.continuations.append(continuation)
            }
        }
        while box.continuations.isEmpty {
            await Task.yield()
        }

        let options = AutoDNSOptions()
        options.autoSet = false
        observed.refresh(running: true, usesTun: true) {
            options.read()
        }
        while recorder.items.isEmpty {
            await Task.yield()
        }

        box.continuations[0].resume(returning: true)
        await observed.waitForPendingWork()
        controller.waitForPendingWork()
        XCTAssertEqual(recorder.items.map { $0.0 }, [false])
        XCTAssertEqual(options.reads, 1)
        XCTAssertTrue(fake.writes.isEmpty)
    }
}
