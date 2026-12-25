import CryptoKit
import Darwin
import Foundation
import XCTest
@testable import Po0System

final class TunEngineTests: XCTestCase {
    private var root: URL!

    private static func safeTestBase() -> URL {
        let home = URL(fileURLWithPath: NSHomeDirectory()).resolvingSymlinksInPath()
        let cachesURL = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask).first
        let caches = cachesURL?.resolvingSymlinksInPath() ?? home.appendingPathComponent("Library/Caches")
        try? FileManager.default.createDirectory(at: caches, withIntermediateDirectories: true)
        let candidates = [caches, URL(fileURLWithPath: NSTemporaryDirectory()).resolvingSymlinksInPath(), home]
        for candidate in candidates {
            if TunEngine.directoryChainIsSafe(candidate.path, allowedOwners: [0, geteuid()],
                                              allowAdminGroupWrite: true) {
                return candidate
            }
        }
        return caches
    }

    override func setUpWithError() throws {
        root = Self.safeTestBase()
            .appendingPathComponent("TunEngineTests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: root.path)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: root)
    }

    private func writeFile(_ name: String, bytes: [UInt8] = [0x7f, 0x45, 0x4c, 0x46]) throws -> String {
        let url = root.appendingPathComponent(name)
        try Data(bytes).write(to: url)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: url.path)
        return url.path
    }

    private func sha256Hex(_ data: Data) -> String {
        SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
    }

    func testSafeSourceAcceptsRegularFileAndComputesDigest() throws {
        let bytes: [UInt8] = [0x7f, 0x45, 0x4c, 0x46, 0x01, 0x02]
        let path = try writeFile("mihomo", bytes: bytes)
        let info = try XCTUnwrap(TunEngine.fileIdentity(path))
        XCTAssertTrue(TunEngine.isSafeSource(info))
        let preflight = try TunEngine.sourcePreflight(path, verifySignature: false)
        XCTAssertEqual(preflight.digest, sha256Hex(Data(bytes)))
        XCTAssertEqual(preflight.size, Int64(bytes.count))
    }

    func testSourcePreflightRejectsSymlink() throws {
        let target = try writeFile("mihomo")
        let link = root.appendingPathComponent("link").path
        try FileManager.default.createSymbolicLink(atPath: link, withDestinationPath: target)
        let info = try XCTUnwrap(TunEngine.fileIdentity(link))
        XCTAssertTrue(info.isSymbolicLink)
        XCTAssertFalse(TunEngine.isSafeSource(info))
        XCTAssertThrowsError(try TunEngine.sourcePreflight(link, verifySignature: false))
        XCTAssertNil(TunEngine.digest(link))
    }

    func testSafeSourceRejectsGroupOrWorldWritableFile() throws {
        let path = try writeFile("mihomo")
        try FileManager.default.setAttributes([.posixPermissions: 0o666], ofItemAtPath: path)
        let info = try XCTUnwrap(TunEngine.fileIdentity(path))
        XCTAssertFalse(TunEngine.isSafeSource(info))
    }

    func testSafeSourceRejectsEmptyFile() throws {
        let path = try writeFile("empty", bytes: [])
        let info = try XCTUnwrap(TunEngine.fileIdentity(path))
        XCTAssertFalse(TunEngine.isSafeSource(info))
        XCTAssertThrowsError(try TunEngine.sourcePreflight(path, verifySignature: false))
    }

    func testSafeSourceRejectsHardLinkedFile() throws {
        let path = try writeFile("mihomo")
        try FileManager.default.linkItem(atPath: path, toPath: root.appendingPathComponent("other").path)
        let info = try XCTUnwrap(TunEngine.fileIdentity(path))
        XCTAssertEqual(info.linkCount, 2)
        XCTAssertFalse(TunEngine.isSafeSource(info))
    }

    func testSafeSourceRejectsDirectory() throws {
        let dir = root.appendingPathComponent("dir")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let info = try XCTUnwrap(TunEngine.fileIdentity(dir.path))
        XCTAssertTrue(info.isDirectory)
        XCTAssertFalse(TunEngine.isSafeSource(info))
    }

    func testSafeInstalledFileRequiresRootSetuidSingleLink() {
        let good = TunEngine.FileIdentity(mode: 0o100000 | 0o4755, uid: 0, gid: 0, size: 1,
                                           linkCount: 1, device: 1, inode: 1)
        XCTAssertTrue(TunEngine.isSafeInstalledFile(good))
        let notSetuid = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 0, gid: 0, size: 1,
                                               linkCount: 1, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeInstalledFile(notSetuid))
        let notRoot = TunEngine.FileIdentity(mode: 0o100000 | 0o4755, uid: 501, gid: 500, size: 1,
                                             linkCount: 1, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeInstalledFile(notRoot))
        let wrongGroup = TunEngine.FileIdentity(mode: 0o100000 | 0o4755, uid: 0, gid: 20, size: 1,
                                                linkCount: 1, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeInstalledFile(wrongGroup))
        let hardLinked = TunEngine.FileIdentity(mode: 0o100000 | 0o4755, uid: 0, gid: 0, size: 1,
                                                linkCount: 2, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeInstalledFile(hardLinked))
    }

    func testInstalledFileStateAcceptsRootOwnedCopyThatLostSetuid() {
        let expired = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 0, gid: 0, size: 1,
                                             linkCount: 1, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeInstalledFile(expired))
        XCTAssertTrue(TunEngine.isReplaceableInstalledFile(expired))
        XCTAssertEqual(TunEngine.installedFileState(expired), .replaceable)

        let valid = TunEngine.FileIdentity(mode: 0o100000 | 0o4755, uid: 0, gid: 0, size: 1,
                                           linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(valid), .valid)

        let setgid = TunEngine.FileIdentity(mode: 0o100000 | 0o2755, uid: 0, gid: 0, size: 1,
                                            linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(setgid), .unsafe)
        let groupWritable = TunEngine.FileIdentity(mode: 0o100000 | 0o775, uid: 0, gid: 0, size: 1,
                                                   linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(groupWritable), .unsafe)
        let worldWritable = TunEngine.FileIdentity(mode: 0o100000 | 0o757, uid: 0, gid: 0, size: 1,
                                                   linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(worldWritable), .unsafe)
        let notRoot = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 501, gid: 0, size: 1,
                                             linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(notRoot), .unsafe)
        let wrongGroup = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 0, gid: 20, size: 1,
                                                linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(wrongGroup), .unsafe)
        let hardLinked = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 0, gid: 0, size: 1,
                                                linkCount: 2, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(hardLinked), .unsafe)
        let symlink = TunEngine.FileIdentity(mode: 0o120777, uid: 0, gid: 0, size: 1,
                                             linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(symlink), .unsafe)
        let empty = TunEngine.FileIdentity(mode: 0o100000 | 0o755, uid: 0, gid: 0, size: 0,
                                           linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(empty), .unsafe)
        let directory = TunEngine.FileIdentity(mode: 0o040755, uid: 0, gid: 0, size: 1,
                                               linkCount: 1, device: 1, inode: 1)
        XCTAssertEqual(TunEngine.installedFileState(directory), .unsafe)
    }

    func testSafeOwnedDirectoryRejectsGroupWorldWritable() throws {
        let dir = root.appendingPathComponent("dir")
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let info = try XCTUnwrap(TunEngine.fileIdentity(dir.path))
        XCTAssertTrue(TunEngine.isSafeOwnedDirectory(info, allowedOwners: [geteuid()]))
        try FileManager.default.setAttributes([.posixPermissions: 0o777], ofItemAtPath: dir.path)
        let widened = try XCTUnwrap(TunEngine.fileIdentity(dir.path))
        XCTAssertFalse(TunEngine.isSafeOwnedDirectory(widened, allowedOwners: [geteuid()]))
    }

    func testSystemManagedParentAllowsRootAdminGroupWrite() {
        let applications = TunEngine.FileIdentity(mode: 0o040775, uid: 0, gid: 80, size: 96,
                                                  linkCount: 2, device: 1, inode: 1)
        XCTAssertTrue(TunEngine.isSafeDirectory(applications, allowedOwners: [0], allowAdminGroupWrite: true))
        XCTAssertFalse(TunEngine.isSafeDirectory(applications, allowedOwners: [0], allowAdminGroupWrite: false))

        let wheelGroupWrite = TunEngine.FileIdentity(mode: 0o040775, uid: 0, gid: 0, size: 96,
                                                     linkCount: 2, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeDirectory(wheelGroupWrite, allowedOwners: [0], allowAdminGroupWrite: true))

        let worldWritable = TunEngine.FileIdentity(mode: 0o040777, uid: 0, gid: 80, size: 96,
                                                   linkCount: 2, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeDirectory(worldWritable, allowedOwners: [0], allowAdminGroupWrite: true))

        let userOwnedAdminGroup = TunEngine.FileIdentity(mode: 0o040775, uid: 501, gid: 80, size: 96,
                                                         linkCount: 2, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeDirectory(userOwnedAdminGroup, allowedOwners: [0, 501],
                                                 allowAdminGroupWrite: true))

        let rootOwnedSafe = TunEngine.FileIdentity(mode: 0o040755, uid: 0, gid: 80, size: 96,
                                                   linkCount: 2, device: 1, inode: 1)
        XCTAssertTrue(TunEngine.isSafeDirectory(rootOwnedSafe, allowedOwners: [0], allowAdminGroupWrite: false))
    }

    func testAppOwnedDirectoryStaysStrictEvenWhenSystemParentsAllowAdminGroupWrite() {
        let safe = TunEngine.FileIdentity(mode: 0o040755, uid: 501, gid: 20, size: 96,
                                          linkCount: 2, device: 1, inode: 1)
        XCTAssertTrue(TunEngine.isSafeDirectory(safe, allowedOwners: [501], allowAdminGroupWrite: true))
        let groupWritable = TunEngine.FileIdentity(mode: 0o040775, uid: 501, gid: 20, size: 96,
                                                   linkCount: 2, device: 1, inode: 1)
        XCTAssertFalse(TunEngine.isSafeDirectory(groupWritable, allowedOwners: [501], allowAdminGroupWrite: true))
    }

    func testCodeSignatureParserSeparatesAdHocFromPublisherProof() {
        let adHoc = TunEngine.parseCodeSignature(
            verifyStatus: 0,
            displayOutput: "Identifier=io.github.yuuukicreation.po0clash\nSignature=adhoc\nTeamIdentifier=not set\n"
        )
        XCTAssertTrue(adHoc.isValid)
        XCTAssertTrue(adHoc.isAdHoc)
        XCTAssertNil(adHoc.teamIdentifier)
        XCTAssertFalse(adHoc.provesPublisher)

        let developer = TunEngine.parseCodeSignature(
            verifyStatus: 0,
            displayOutput: "Authority=Developer ID Application: Example\nTeamIdentifier=TEAM123\n"
        )
        XCTAssertTrue(developer.isValid)
        XCTAssertFalse(developer.isAdHoc)
        XCTAssertEqual(developer.teamIdentifier, "TEAM123")
        XCTAssertTrue(developer.provesPublisher)

        let invalid = TunEngine.parseCodeSignature(verifyStatus: 1, displayOutput: "Signature=adhoc\n")
        XCTAssertFalse(invalid.isValid)
        XCTAssertFalse(invalid.provesPublisher)
    }

    func testInstallCommandStagesExclusivelyAndRechecksDigestBeforeSetuid() throws {
        let path = try writeFile("mihomo")
        let digest = sha256Hex(try Data(contentsOf: URL(fileURLWithPath: path)))
        let script = TunEngine.installCommand(from: path, digest: digest, size: 4)

        XCTAssertTrue(script.hasPrefix("set -eu\n"))
        XCTAssertTrue(script.contains("umask 022"))
        XCTAssertTrue(script.contains("src="))
        XCTAssertTrue(script.contains("[ -f \"$src\" ] && [ ! -L \"$src\" ] || exit 10"))
        XCTAssertTrue(script.contains("stat -f '%l' \"$src\""))
        XCTAssertTrue(script.contains("stat -f '%Lp' \"$folder\""))
        XCTAssertTrue(script.contains("mktemp"))
        XCTAssertTrue(script.contains(".mihomo.XXXXXX"))
        XCTAssertTrue(script.contains("trap "))
        XCTAssertTrue(script.contains("rm -f"))
        XCTAssertTrue(script.contains("exit 11"))
        XCTAssertFalse(script.contains(TunEngine.installedPath + ".new"))

        let hashes = script.components(separatedBy: "shasum -a 256")
        XCTAssertEqual(hashes.count, 4)
        XCTAssertFalse(hashes[1].contains("chmod 4755"))
        XCTAssertTrue(hashes[2].contains("chmod 4755"))
        XCTAssertEqual(script.components(separatedBy: "chmod 4755").count, 2)
        XCTAssertTrue(script.contains("/usr/bin/stat -f '%Lp'"))
        XCTAssertTrue(script.contains("/usr/bin/stat -f '%p'"))
        XCTAssertTrue(script.contains("& 07777 )) -eq $((04755))"))
        XCTAssertFalse(script.contains("stat -f '%Lp' \"$tmp\") = 4755"))
        XCTAssertTrue(script.contains("mv -f"))
    }

    func testInstallScriptExecutesAndInstallsSetuidCopy() throws {
        let bytes: [UInt8] = [0x7f, 0x45, 0x4c, 0x46, 0x01, 0x02]
        let source = try writeFile("mihomo-source", bytes: bytes)
        let digest = sha256Hex(Data(bytes))
        let folder = root.appendingPathComponent("bin", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        let destination = folder.appendingPathComponent("mihomo").path
        let uid = geteuid()
        let gid = getegid()
        let script = TunEngine.installCommand(
            from: source, digest: digest, size: Int64(bytes.count),
            destination: destination, owner: "\(uid):\(gid)", ownerID: uid
        )
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        process.arguments = ["-c", script]
        let stderr = Pipe()
        process.standardError = stderr
        try process.run()
        process.waitUntilExit()
        let message = String(decoding: stderr.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertEqual(process.terminationStatus, 0, message)
        let info = try XCTUnwrap(TunEngine.fileIdentity(destination))
        XCTAssertEqual(info.permissions, 0o4755)
        XCTAssertEqual(try Data(contentsOf: URL(fileURLWithPath: destination)), Data(bytes))
    }

    func testInstallScriptReplacesExistingCopyWithoutSetuid() throws {
        let bytes: [UInt8] = [0x7f, 0x45, 0x4c, 0x46, 0x03, 0x04]
        let source = try writeFile("mihomo-source", bytes: bytes)
        let digest = sha256Hex(Data(bytes))
        let folder = root.appendingPathComponent("replace-bin", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: folder.path)
        let destination = folder.appendingPathComponent("mihomo").path
        try Data([0x00, 0x01]).write(to: URL(fileURLWithPath: destination))
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: destination)
        let uid = geteuid()
        let gid = getegid()
        let script = TunEngine.installCommand(
            from: source, digest: digest, size: Int64(bytes.count),
            destination: destination, owner: "\(uid):\(gid)", ownerID: uid
        )
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/bin/sh")
        process.arguments = ["-c", script]
        let stderr = Pipe()
        process.standardError = stderr
        try process.run()
        process.waitUntilExit()
        let message = String(decoding: stderr.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        XCTAssertEqual(process.terminationStatus, 0, message)
        let info = try XCTUnwrap(TunEngine.fileIdentity(destination))
        XCTAssertEqual(info.permissions, 0o4755)
        XCTAssertEqual(try Data(contentsOf: URL(fileURLWithPath: destination)), Data(bytes))
    }

    func testSourcePreflightRejectsGroupWritableParentDirectory() throws {
        XCTAssertTrue(TunEngine.directoryChainIsSafe(root.path, allowedOwners: [0, geteuid()],
                                                    allowAdminGroupWrite: true))
        let folder = root.appendingPathComponent("wide", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let source = folder.appendingPathComponent("mihomo")
        try Data([0x7f, 0x45]).write(to: source)
        try FileManager.default.setAttributes([.posixPermissions: 0o600], ofItemAtPath: source.path)
        try FileManager.default.setAttributes([.posixPermissions: 0o777], ofItemAtPath: folder.path)
        XCTAssertThrowsError(try TunEngine.sourcePreflight(source.path, verifySignature: false))
    }

    func testInstallPathStateTreatsMissingLeafUnderSafeChain() throws {
        XCTAssertTrue(TunEngine.directoryChainIsSafe("/"))
        let dir = root.appendingPathComponent("safe-directory", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try FileManager.default.setAttributes([.posixPermissions: 0o700], ofItemAtPath: dir.path)
        XCTAssertTrue(TunEngine.directoryChainIsSafe(dir.path, allowedOwners: [0, geteuid()],
                                                    allowAdminGroupWrite: true))
        let missing = dir.appendingPathComponent("not-there").path
        XCTAssertEqual(TunEngine.installPathState(for: missing, allowedOwners: [0, geteuid()]), .missing)
    }

    func testRunToolDrainsLargeStdoutAndStderrConcurrently() {
        let bytesPerStream = 300 * 1024
        let script = "(dd if=/dev/zero bs=1024 count=300 2>/dev/null; printf 'STDOUT_END') & "
            + "(dd if=/dev/zero bs=1024 count=300 1>&2 2>/dev/null; printf 'STDERR_END' >&2) & wait"
        let started = Date()
        let result = TunEngine.runTool("/bin/sh", ["-c", script], timeout: 5)
        let elapsed = Date().timeIntervalSince(started)
        XCTAssertEqual(result.status, 0)
        XCTAssertLessThan(elapsed, 5)
        let expected = bytesPerStream * 2 + "STDOUT_END".utf8.count + "STDERR_END".utf8.count
        XCTAssertEqual(result.output.utf8.count, expected)
        XCTAssertTrue(result.output.contains("STDOUT_END"))
        XCTAssertTrue(result.output.contains("STDERR_END"))
    }
}
