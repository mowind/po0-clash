import XCTest
@testable import Po0System

final class SettingsSaveDrainerTests: XCTestCase {
    @MainActor
    func testChangeDuringPostSaveWaitIsNotDropped() async {
        var pending: Int? = 1
        var saved: [Int] = []
        var afterDrainCount = 0
        await SettingsSaveDrainer.drain(
            takePending: { () -> Int? in
                guard let next = pending else { return nil }
                pending = nil
                return next
            },
            save: { (next: Int) in
                saved.append(next)
            },
            afterDrain: {
                afterDrainCount += 1
                if afterDrainCount == 1 {
                    pending = 2
                }
            },
            hasPending: { pending != nil }
        )
        XCTAssertEqual(saved, [1, 2])
        XCTAssertEqual(afterDrainCount, 2)
        XCTAssertNil(pending)
    }

    @MainActor
    func testLatestChangeDuringSaveReplacesEarlierPendingValue() async {
        var pending: Int? = 1
        var saved: [Int] = []
        await SettingsSaveDrainer.drain(
            takePending: { () -> Int? in
                guard let next = pending else { return nil }
                pending = nil
                return next
            },
            save: { (next: Int) in
                saved.append(next)
                if next == 1 {
                    pending = 2
                    pending = 3
                }
            },
            afterDrain: {},
            hasPending: { pending != nil }
        )
        XCTAssertEqual(saved, [1, 3])
        XCTAssertNil(pending)
    }
}
