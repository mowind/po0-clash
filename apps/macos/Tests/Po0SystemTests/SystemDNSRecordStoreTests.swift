import Foundation
import XCTest
@testable import Po0System

final class SystemDNSRecordStoreTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        root = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
            .appendingPathComponent("SystemDNSRecordStoreTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func patch(_ service: String) -> SystemDNSPatch {
        SystemDNSPatch(service: service, servers: ["1.1.1.1"], applied: ["1.1.1.1", SystemDNSPlanner.fallback])
    }

    private var recordPath: String { root.appendingPathComponent("primary-system-dns.json").path }

    func testLoadMissingReturnsEmpty() throws {
        XCTAssertEqual(try SystemDNSRecordStore.load(recordPath), [])
    }

    func testLegacyRecordJSONDecodesWithoutServiceIDOrRestorePending() throws {
        let json = Data(#"[{"service":"Wi-Fi","servers":["1.1.1.1"],"applied":["1.1.1.1","223.5.5.5"]}]"#.utf8)
        let decoded = try JSONDecoder().decode([SystemDNSPatch].self, from: json)
        XCTAssertEqual(decoded, [patch("Wi-Fi")])
        XCTAssertNil(decoded.first?.serviceID)
        XCTAssertEqual(decoded.first?.restorePending, false)
    }

    func testSaveLoadRoundTripSetsPermissionsAndLeavesNoTemporaryFiles() throws {
        let patches = [patch("Wi-Fi"), patch("USB LAN")]
        try SystemDNSRecordStore.save(patches, to: recordPath)
        XCTAssertEqual(try SystemDNSRecordStore.load(recordPath), patches)
        let attributes = try FileManager.default.attributesOfItem(atPath: recordPath)
        XCTAssertEqual((attributes[.posixPermissions] as? NSNumber)?.intValue, 0o600)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["primary-system-dns.json"])
    }

    func testSaveReplacesExistingRecordAtomically() throws {
        try SystemDNSRecordStore.save([patch("Wi-Fi")], to: recordPath)
        let next = [patch("USB LAN"), patch("Thunderbolt")]
        try SystemDNSRecordStore.save(next, to: recordPath)
        XCTAssertEqual(try SystemDNSRecordStore.load(recordPath), next)
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["primary-system-dns.json"])
    }

    func testLoadRejectsSymlinkWithoutTouchingTarget() throws {
        let target = root.appendingPathComponent("target.json").path
        try Data("[]".utf8).write(to: URL(fileURLWithPath: target))
        let link = root.appendingPathComponent("record.json").path
        try FileManager.default.createSymbolicLink(atPath: link, withDestinationPath: target)
        XCTAssertThrowsError(try SystemDNSRecordStore.load(link))
        XCTAssertEqual(try String(contentsOfFile: target, encoding: .utf8), "[]")
    }

    func testSaveReplacesSymlinkInsteadOfWritingThroughIt() throws {
        let target = root.appendingPathComponent("target.txt").path
        try Data("keep".utf8).write(to: URL(fileURLWithPath: target))
        let link = root.appendingPathComponent("record.json").path
        try FileManager.default.createSymbolicLink(atPath: link, withDestinationPath: target)
        try SystemDNSRecordStore.save([patch("Wi-Fi")], to: link)
        XCTAssertEqual(try String(contentsOfFile: target, encoding: .utf8), "keep")
        XCTAssertEqual(try SystemDNSRecordStore.load(link), [patch("Wi-Fi")])
        let attributes = try FileManager.default.attributesOfItem(atPath: link)
        XCTAssertTrue((attributes[.type] as? FileAttributeType) == .typeRegular)
    }

    func testFailedSaveCleansTemporaryFile() throws {
        let directory = root.appendingPathComponent("record.json", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        XCTAssertThrowsError(try SystemDNSRecordStore.save([patch("Wi-Fi")], to: directory.path))
        XCTAssertEqual(try FileManager.default.contentsOfDirectory(atPath: root.path), ["record.json"])
    }

    func testLoadRejectsOversizedCorruptAndNonRegularFiles() throws {
        let oversized = root.appendingPathComponent("oversized.json").path
        try Data(repeating: 0x20, count: SystemDNSRecordStore.maxBytes + 1).write(to: URL(fileURLWithPath: oversized))
        XCTAssertThrowsError(try SystemDNSRecordStore.load(oversized)) { error in
            XCTAssertEqual(error as? SystemDNSRecordStoreError, .tooLarge)
        }

        let corrupt = root.appendingPathComponent("corrupt.json").path
        try Data("not json".utf8).write(to: URL(fileURLWithPath: corrupt))
        XCTAssertThrowsError(try SystemDNSRecordStore.load(corrupt)) { error in
            XCTAssertEqual(error as? SystemDNSRecordStoreError, .decodeFailed)
        }

        let directory = root.appendingPathComponent("directory", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        XCTAssertThrowsError(try SystemDNSRecordStore.load(directory.path)) { error in
            XCTAssertEqual(error as? SystemDNSRecordStoreError, .notRegularFile)
        }
    }

    func testClearRemovesRecordAndIgnoresMissingFile() throws {
        try SystemDNSRecordStore.save([patch("Wi-Fi")], to: recordPath)
        try SystemDNSRecordStore.clear(recordPath)
        XCTAssertFalse(FileManager.default.fileExists(atPath: recordPath))
        XCTAssertNoThrow(try SystemDNSRecordStore.clear(recordPath))
    }
}
