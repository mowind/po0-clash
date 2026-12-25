import Darwin
import Foundation
import XCTest
@testable import Po0System

final class PrivatePermissionsTests: XCTestCase {
    private var root: URL!

    override func setUpWithError() throws {
        root = URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath()
            .appendingPathComponent("PrivatePermissionsTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func permissions(_ path: String) throws -> UInt32 {
        var info = stat()
        XCTAssertEqual(lstat(path, &info), 0)
        return UInt32(info.st_mode) & 0o7777
    }

    func testRestrictDirectoryAndFile() throws {
        let directory = root.appendingPathComponent("core", isDirectory: true)
        try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: directory.path)
        let file = directory.appendingPathComponent("settings.json")
        try Data("{}".utf8).write(to: file)
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: file.path)

        XCTAssertTrue(PrivatePermissions.restrictDirectory(directory.path))
        XCTAssertEqual(try permissions(directory.path), 0o700)
        XCTAssertTrue(PrivatePermissions.restrictFile(file.path))
        XCTAssertEqual(try permissions(file.path), 0o600)
    }

    func testRestrictFileRejectsSymlinkWithoutTouchingTarget() throws {
        let target = root.appendingPathComponent("target")
        try Data("secret".utf8).write(to: target)
        try FileManager.default.setAttributes([.posixPermissions: 0o644], ofItemAtPath: target.path)
        let link = root.appendingPathComponent("settings.json")
        try FileManager.default.createSymbolicLink(atPath: link.path, withDestinationPath: target.path)

        XCTAssertFalse(PrivatePermissions.restrictFile(link.path))
        XCTAssertEqual(try permissions(target.path), 0o644)
    }

    func testRestrictRejectsWrongTypeAndMissingPath() throws {
        let file = root.appendingPathComponent("file")
        try Data().write(to: file)
        XCTAssertFalse(PrivatePermissions.restrictDirectory(file.path))
        XCTAssertFalse(PrivatePermissions.restrictFile(root.path))
        XCTAssertFalse(PrivatePermissions.restrictFile(root.appendingPathComponent("missing").path))
    }
}
