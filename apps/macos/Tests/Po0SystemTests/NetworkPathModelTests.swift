import XCTest
@testable import Po0System

final class NetworkPathModelTests: XCTestCase {
    private let wifi = NetworkPathInterface(name: "en0", kind: .wifi)
    private let wired = NetworkPathInterface(name: "en1", kind: .wiredEthernet)

    private func snapshot(
        _ status: NetworkPathStatus,
        interfaces: [NetworkPathInterface] = [],
        expensive: Bool = false
    ) -> NetworkPathSnapshot {
        NetworkPathSnapshot(status: status, interfaces: interfaces, isExpensive: expensive)
    }

    func testFirstObservationIsBaselineAndDoesNotFire() {
        var state = NetworkPathChangeState()
        let first = snapshot(.satisfied, interfaces: [wifi])
        XCTAssertFalse(state.observe(first))
        XCTAssertNil(state.fire())
    }

    func testWifiToWiredSwitchFiresOnceAfterDebounce() {
        var state = NetworkPathChangeState()
        let first = snapshot(.satisfied, interfaces: [wifi])
        _ = state.observe(first)
        let second = snapshot(.satisfied, interfaces: [wired])
        XCTAssertTrue(state.observe(second))
        XCTAssertEqual(state.fire(), second)
        XCTAssertFalse(state.observe(second))
        XCTAssertNil(state.fire())
    }

    func testChangedAndBackBeforeDebounceClearsCandidate() {
        var state = NetworkPathChangeState()
        let first = snapshot(.satisfied, interfaces: [wifi])
        _ = state.observe(first)
        XCTAssertTrue(state.observe(snapshot(.satisfied, interfaces: [wired])))
        XCTAssertFalse(state.observe(first))
        XCTAssertNil(state.fire())
    }

    func testUnsatisfiedPathArmsButDoesNotFireThenRecoveryDoes() {
        var state = NetworkPathChangeState()
        let first = snapshot(.satisfied, interfaces: [wifi])
        _ = state.observe(first)
        XCTAssertTrue(state.observe(snapshot(.unsatisfied)))
        XCTAssertNil(state.fire())
        XCTAssertTrue(state.observe(first))
        XCTAssertEqual(state.fire(), first)
    }

    func testExpensiveFlagAndSortingArePartOfSignature() {
        var state = NetworkPathChangeState()
        _ = state.observe(snapshot(.satisfied, interfaces: [wifi]))
        XCTAssertTrue(state.observe(snapshot(.satisfied, interfaces: [wifi], expensive: true)))
        let sorted = NetworkPathSnapshot(status: .satisfied, interfaces: [wired, wifi])
        XCTAssertEqual(sorted.interfaces.map(\.name), ["en0", "en1"])
        XCTAssertEqual(NetworkPathSnapshot(status: .satisfied, interfaces: [wifi, wired]), sorted)
    }

    func testPhysicalServiceSkipsVirtualInterfacesInServiceOrder() {
        let records = [
            "1": NetworkServiceRecord(id: "1", interfaceName: "utun4"),
            "2": NetworkServiceRecord(id: "2", interfaceName: "en0", router: "192.168.1.1"),
            "3": NetworkServiceRecord(id: "3", interfaceName: "en1"),
        ]
        XCTAssertEqual(PhysicalNetworkService.preferred(inOrder: ["1", "2", "3"], records: records), records["2"])
        XCTAssertTrue(PhysicalNetworkService.isVirtualInterface("awdl0"))
        XCTAssertTrue(PhysicalNetworkService.isVirtualInterface("bridge0"))
        XCTAssertFalse(PhysicalNetworkService.isVirtualInterface("en0"))
    }

    func testPhysicalServiceParsesIPv4State() {
        let record = NetworkServiceRecord(
            id: "2",
            ipv4State: ["InterfaceName": "en0", "Router": "192.168.1.1", "UserDefinedName": "Ignored"],
            setup: ["UserDefinedName": "  Wi-Fi  "]
        )
        XCTAssertEqual(record?.interfaceName, "en0")
        XCTAssertEqual(record?.router, "192.168.1.1")
        XCTAssertEqual(record?.userDefinedName, "Wi-Fi")
        let stale = NetworkServiceRecord(
            id: "2",
            ipv4State: ["InterfaceName": "en0", "UserDefinedName": "Wi-Fi"]
        )
        XCTAssertNil(stale?.userDefinedName)
        let blank = NetworkServiceRecord(
            id: "2",
            ipv4State: ["InterfaceName": "en0"],
            setup: ["UserDefinedName": " \t\n"]
        )
        XCTAssertNil(blank?.userDefinedName)
        XCTAssertNil(NetworkServiceRecord(id: "2", ipv4State: [:]))
    }

    func testSynchronizeMakesCurrentSnapshotTheNewBaseline() {
        var state = NetworkPathChangeState()
        let before = snapshot(.satisfied, interfaces: [wifi])
        let current = snapshot(.satisfied, interfaces: [wired])
        _ = state.observe(before)
        XCTAssertTrue(state.observe(current))
        state.synchronize(to: current)
        XCTAssertFalse(state.observe(current))
        XCTAssertNil(state.fire())
    }

    func testWakeWhileOfflineThenRecoveryNotifiesOnce() {
        var state = NetworkPathChangeState()
        let online = snapshot(.satisfied, interfaces: [wifi])
        let offline = snapshot(.unsatisfied)
        XCTAssertFalse(state.observe(online))
        state.suspend()
        XCTAssertTrue(state.resume(offline))
        XCTAssertNil(state.fire())
        XCTAssertTrue(state.observe(online))
        XCTAssertEqual(state.fire(), online)
        XCTAssertFalse(state.observe(online))
        XCTAssertNil(state.fire())
    }

    func testWakeWhileOnlineNotifiesOnceAndKeepsPendingAcrossSamePathEvent() {
        var state = NetworkPathChangeState()
        let online = snapshot(.satisfied, interfaces: [wifi])
        XCTAssertFalse(state.observe(online))
        state.suspend()
        XCTAssertTrue(state.resume(online))
        XCTAssertFalse(state.observe(online))
        XCTAssertEqual(state.fire(), online)
        XCTAssertFalse(state.observe(online))
        XCTAssertNil(state.fire())
    }

    func testStaleSatisfiedWakeReplacedByOfflineBeforeDebounceFiresOnRecovery() {
        var state = NetworkPathChangeState()
        let online = snapshot(.satisfied, interfaces: [wifi])
        let offline = snapshot(.unsatisfied)
        XCTAssertFalse(state.observe(online))
        state.suspend()
        XCTAssertTrue(state.resume(online))
        XCTAssertTrue(state.observe(offline))
        XCTAssertNil(state.fire())
        XCTAssertTrue(state.observe(online))
        XCTAssertEqual(state.fire(), online)
    }

    func testWakeOfflineThenPathSatisfiedBeforeDebounceFiresOnce() {
        var state = NetworkPathChangeState()
        let online = snapshot(.satisfied, interfaces: [wifi])
        let offline = snapshot(.unsatisfied)
        XCTAssertFalse(state.observe(online))
        state.suspend()
        XCTAssertTrue(state.resume(offline))
        XCTAssertTrue(state.observe(online))
        XCTAssertEqual(state.fire(), online)
        XCTAssertFalse(state.observe(online))
        XCTAssertNil(state.fire())
    }

    func testNetstatDefaultRoutesAreParsedInOrder() {
        let output = """
        Routing tables

        Internet:
        Destination        Gateway            Flags               Netif Expire
        default            192.168.1.1        UGScg                 en0
        default            192.168.1.1        UGScg                 en0
        default            10.0.0.1           U                     en2
        default            fe80::1%en1        UGScg                 en1
        10.0.0.0/8         192.168.1.1        UGSc                  en0
        """
        XCTAssertEqual(DefaultRouteTable.defaultInterfaces(fromNetstat: output), ["en0", "en1"])
    }

    func testPreferredFollowsDefaultRouteOverServiceOrder() {
        let records = [
            "1": NetworkServiceRecord(id: "1", interfaceName: "en1", router: "10.0.0.1", userDefinedName: "LAN"),
            "2": NetworkServiceRecord(id: "2", interfaceName: "en0", router: "192.168.1.1", userDefinedName: "Wi-Fi"),
        ]
        let selected = PhysicalNetworkService.preferred(
            inOrder: ["1", "2"], records: records, defaultInterfaces: ["en0"]
        )
        XCTAssertEqual(selected, records["2"])
    }

    func testPreferredWithoutServiceOrderUsesDefaultRouteThenSortedRecords() {
        let records = [
            "1": NetworkServiceRecord(id: "1", interfaceName: "en1"),
            "2": NetworkServiceRecord(id: "2", interfaceName: "en0", router: "192.168.1.1"),
        ]
        XCTAssertEqual(
            PhysicalNetworkService.preferred(inOrder: [], records: records, defaultInterfaces: ["en0"]),
            records["2"]
        )
        XCTAssertEqual(
            PhysicalNetworkService.preferred(inOrder: [], records: records, defaultInterfaces: []),
            records["2"]
        )
        let unrouted = [
            "2": NetworkServiceRecord(id: "2", interfaceName: "en0"),
            "1": NetworkServiceRecord(id: "1", interfaceName: "en1"),
        ]
        XCTAssertEqual(PhysicalNetworkService.preferred(inOrder: [], records: unrouted), unrouted["1"])
    }

    func testPreferredIgnoresVirtualDefaultInterfaces() {
        let records = [
            "1": NetworkServiceRecord(id: "1", interfaceName: "utun4", router: "10.0.0.1"),
            "2": NetworkServiceRecord(id: "2", interfaceName: "en0"),
        ]
        let selected = PhysicalNetworkService.preferred(
            inOrder: ["1", "2"], records: records, defaultInterfaces: ["utun4"]
        )
        XCTAssertEqual(selected, records["2"])
    }
}
