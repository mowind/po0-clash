import XCTest
@testable import Po0System

final class SystemDNSPlannerTests: XCTestCase {
    func testParseServersReadsNetworksetupOutput() {
        let output = "There aren't any DNS Servers set on Wi-Fi.\n"
        XCTAssertEqual(SystemDNSPlanner.parseServers(output), [])
        XCTAssertEqual(
            SystemDNSPlanner.parseServers("192.168.1.1\n1.1.1.1\n2001:4860:4860::8888\n"),
            ["192.168.1.1", "1.1.1.1", "2001:4860:4860::8888"]
        )
        XCTAssertEqual(SystemDNSPlanner.parseServers("not an address\n"), [])
    }

    func testMakePatchAppendsFallbackOnlyOnce() {
        let patch = SystemDNSPlanner.makePatch(service: "Wi-Fi", current: ["1.1.1.1"])
        XCTAssertEqual(patch?.servers, ["1.1.1.1"])
        XCTAssertEqual(patch?.applied, ["1.1.1.1", "223.5.5.5"])
        XCTAssertNil(SystemDNSPlanner.makePatch(service: "Wi-Fi", current: ["223.5.5.5"]))
    }

    func testShouldRestoreOnlyWhenCurrentEqualsApplied() {
        let patch = SystemDNSPlanner.makePatch(service: "Wi-Fi", current: ["1.1.1.1"])!
        XCTAssertTrue(SystemDNSPlanner.shouldRestore(current: patch.applied, patch: patch))
        XCTAssertFalse(SystemDNSPlanner.shouldRestore(current: ["9.9.9.9"], patch: patch))
        XCTAssertFalse(SystemDNSPlanner.shouldRestore(current: patch.servers, patch: patch))
    }

    func testServiceNameRequiresNonEmptyUserDefinedName() {
        XCTAssertEqual(
            SystemDNSPlanner.serviceName(for: NetworkServiceRecord(id: "2", interfaceName: "en0", userDefinedName: "  Wi-Fi  ")),
            "Wi-Fi"
        )
        XCTAssertNil(SystemDNSPlanner.serviceName(for: NetworkServiceRecord(id: "2", interfaceName: "en0")))
        XCTAssertNil(
            SystemDNSPlanner.serviceName(for: NetworkServiceRecord(id: "2", interfaceName: "en0", userDefinedName: " \n"))
        )
    }

    func testPatchIdentityPrefersStableServiceID() {
        let stable = SystemDNSPatch(
            serviceID: "1",
            service: "Wi-Fi",
            servers: ["1.1.1.1"],
            applied: ["1.1.1.1", SystemDNSPlanner.fallback]
        )
        XCTAssertEqual(stable.identityKey, "id:1")
        let legacy = SystemDNSPatch(
            service: "Wi-Fi",
            servers: ["1.1.1.1"],
            applied: ["1.1.1.1", SystemDNSPlanner.fallback]
        )
        XCTAssertEqual(legacy.identityKey, "name:Wi-Fi")
        XCTAssertEqual(SystemDNSPatch.identityKey(serviceID: "", service: "Wi-Fi"), "name:Wi-Fi")
    }

    func testMakePatchStoresStableServiceIDAndResetState() {
        let patch = SystemDNSPlanner.makePatch(serviceID: "1", service: "Wi-Fi", current: ["1.1.1.1"])
        XCTAssertEqual(patch?.serviceID, "1")
        XCTAssertEqual(patch?.service, "Wi-Fi")
        XCTAssertEqual(patch?.servers, ["1.1.1.1"])
        XCTAssertEqual(patch?.applied, ["1.1.1.1", SystemDNSPlanner.fallback])
        XCTAssertEqual(patch?.restorePending, false)
    }

    func testIsActiveRequiresCoreSettingRunningEngineAndTun() {
        XCTAssertTrue(SystemDNSPlanner.isActive(autoSetSystemDns: true, running: true, usesTun: true))
        XCTAssertFalse(SystemDNSPlanner.isActive(autoSetSystemDns: false, running: true, usesTun: true))
        XCTAssertFalse(SystemDNSPlanner.isActive(autoSetSystemDns: true, running: false, usesTun: true))
        XCTAssertFalse(SystemDNSPlanner.isActive(autoSetSystemDns: true, running: true, usesTun: false))
        XCTAssertTrue(SystemDNSPlanner.isActive(autoSetSystemDns: true, running: true, usesTun: true))
    }

}
