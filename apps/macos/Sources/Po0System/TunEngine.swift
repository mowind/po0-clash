import CryptoKit
import Darwin
import Foundation
import os

public enum AppIdentity {
    public static let bundleID = "io.github.yuuukicreation.po0clash"
}

private let logger = Logger(subsystem: AppIdentity.bundleID, category: "tun")

/// TUN needs mihomo running as root. Without a Network Extension (ADR 0018) that is a setuid-root copy of the bundled
/// binary in a root-owned folder, installed with one administrator prompt and reinstalled whenever the bundle changes.
public enum TunEngine {
    public static let installedPath = "/Library/Application Support/\(AppIdentity.bundleID)/mihomo"

    struct FileIdentity: Equatable {
        let mode: UInt32
        let uid: UInt32
        let gid: UInt32
        let size: Int64
        let linkCount: UInt32
        let device: Int64
        let inode: UInt64
        let modifiedSeconds: Int
        let modifiedNanoseconds: Int

        init(mode: UInt32, uid: UInt32, gid: UInt32, size: Int64, linkCount: UInt32,
             device: Int64, inode: UInt64, modifiedSeconds: Int = 0, modifiedNanoseconds: Int = 0) {
            self.mode = mode
            self.uid = uid
            self.gid = gid
            self.size = size
            self.linkCount = linkCount
            self.device = device
            self.inode = inode
            self.modifiedSeconds = modifiedSeconds
            self.modifiedNanoseconds = modifiedNanoseconds
        }

        init(_ info: stat) {
            mode = UInt32(info.st_mode)
            uid = UInt32(info.st_uid)
            gid = UInt32(info.st_gid)
            size = Int64(info.st_size)
            linkCount = UInt32(info.st_nlink)
            device = Int64(info.st_dev)
            inode = UInt64(info.st_ino)
            modifiedSeconds = Int(info.st_mtimespec.tv_sec)
            modifiedNanoseconds = Int(info.st_mtimespec.tv_nsec)
        }

        var isRegularFile: Bool { mode & 0o170000 == 0o100000 }
        var isDirectory: Bool { mode & 0o170000 == 0o040000 }
        var isSymbolicLink: Bool { mode & 0o170000 == 0o120000 }
        var permissions: UInt32 { mode & 0o7777 }
    }

    enum InstallPathState: Equatable {
        case valid
        case missing
        case replaceable
        case unsafe
    }

    struct CodeSignatureAssessment: Equatable {
        let isValid: Bool
        let isAdHoc: Bool
        let teamIdentifier: String?
        let authority: String?

        var provesPublisher: Bool {
            isValid && !isAdHoc && (authority != nil || teamIdentifier != nil)
        }
    }

    struct SourcePreflight: Equatable {
        let digest: String
        let size: Int64
        let identity: FileIdentity
        let signature: CodeSignatureAssessment
    }

    enum TunEngineError: LocalizedError {
        case unsafeSource(String)
        case unsafeInstallDirectory
        case signatureInvalid(String)

        var errorDescription: String? {
            switch self {
            case .unsafeSource(let reason): return "TUN engine source failed validation: \(reason)"
            case .unsafeInstallDirectory: return "TUN engine install directory failed validation"
            case .signatureInvalid(let reason): return "TUN engine signature validation failed: \(reason)"
            }
        }
    }

    private static let installLock = NSLock()

    public static func isInstalled(matching bundled: String) -> Bool {
        guard let source = digest(bundled) else { return false }
        return isInstalled(digest: source)
    }

    private static func isInstalled(digest expected: String) -> Bool {
        guard installPathState() == .valid, let info = fileIdentity(installedPath),
              isSafeInstalledFile(info), let installed = digest(installedPath) else { return false }
        return installed == expected
    }

    /// Returns the path to hand the core, or nil when the user cancelled or authorization failed.
    public static func ensureInstalled(from bundled: String) -> String? {
        installLock.lock()
        defer { installLock.unlock() }
        if isInstalled(matching: bundled) { return installedPath }
        do {
            let preflight = try sourcePreflight(bundled)
            if isInstalled(digest: preflight.digest) { return installedPath }
            guard installPathState() != .unsafe else { throw TunEngineError.unsafeInstallDirectory }
            try install(from: bundled, preflight: preflight)
            return isInstalled(digest: preflight.digest) ? installedPath : nil
        } catch {
            logger.error("TUN engine install failed: \(error.localizedDescription, privacy: .public)")
            return nil
        }
    }

    static func fileIdentity(_ path: String) -> FileIdentity? {
        var info = stat()
        guard lstat(path, &info) == 0 else { return nil }
        return FileIdentity(info)
    }

    static func fileIdentity(fd: Int32) -> FileIdentity? {
        var info = stat()
        guard fstat(fd, &info) == 0 else { return nil }
        return FileIdentity(info)
    }

    static func isSafeSource(_ identity: FileIdentity) -> Bool {
        identity.isRegularFile && !identity.isSymbolicLink && identity.linkCount == 1 && identity.size > 0
            && (identity.uid == 0 || identity.uid == geteuid())
            && (identity.permissions & 0o022) == 0
    }

    static func isSafeInstalledFile(_ identity: FileIdentity) -> Bool {
        identity.isRegularFile && identity.linkCount == 1 && identity.size > 0
            && identity.uid == 0 && identity.gid == 0 && identity.permissions == 0o4755
    }

    /// A root-owned single-link file that lost setuid (for example 0755) remains safe to replace after revalidation.
    static func isReplaceableInstalledFile(_ identity: FileIdentity) -> Bool {
        identity.isRegularFile && identity.linkCount == 1 && identity.size > 0
            && identity.uid == 0 && identity.gid == 0
            && (identity.permissions & 0o6000) == 0
            && (identity.permissions & 0o022) == 0
    }

    static func installedFileState(_ identity: FileIdentity) -> InstallPathState {
        if isSafeInstalledFile(identity) { return .valid }
        return isReplaceableInstalledFile(identity) ? .replaceable : .unsafe
    }

    static func isSafeOwnedDirectory(_ identity: FileIdentity, allowedOwners: Set<uid_t>) -> Bool {
        isSafeDirectory(identity, allowedOwners: allowedOwners, allowAdminGroupWrite: false)
    }

    /// macOS ships /Applications as root:admin 0775. System-managed parents may be group-writable only by the
    /// root-owned admin group; app-owned folders and all world-writable folders stay strict.
    static func isSafeDirectory(_ identity: FileIdentity, allowedOwners: Set<uid_t>,
                                allowAdminGroupWrite: Bool) -> Bool {
        guard identity.isDirectory, !identity.isSymbolicLink, allowedOwners.contains(identity.uid),
              (identity.permissions & 0o002) == 0 else { return false }
        guard (identity.permissions & 0o020) != 0 else { return true }
        return allowAdminGroupWrite && identity.uid == 0 && identity.gid == 80
    }

    static func directoryChainIsSafe(_ folder: String, allowedOwners: Set<uid_t> = [0],
                                     allowAdminGroupWrite: Bool = false) -> Bool {
        guard folder.hasPrefix("/") else { return false }
        guard let root = fileIdentity("/"),
              isSafeDirectory(root, allowedOwners: allowedOwners, allowAdminGroupWrite: allowAdminGroupWrite)
        else { return false }
        let parts = folder.split(separator: "/").map(String.init)
        var current = ""
        for part in parts {
            current += "/" + part
            guard let identity = fileIdentity(current),
                  isSafeDirectory(identity, allowedOwners: allowedOwners, allowAdminGroupWrite: allowAdminGroupWrite)
            else { return false }
        }
        return true
    }

    static func installPathState(for path: String = TunEngine.installedPath,
                                 allowedOwners: Set<uid_t> = [0]) -> InstallPathState {
        let folder = (path as NSString).deletingLastPathComponent
        let parent = (folder as NSString).deletingLastPathComponent
        guard directoryChainIsSafe(parent, allowedOwners: allowedOwners, allowAdminGroupWrite: true) else { return .unsafe }
        if let folderIdentity = fileIdentity(folder) {
            guard isSafeOwnedDirectory(folderIdentity, allowedOwners: allowedOwners) else { return .unsafe }
        } else {
            return .missing
        }
        guard let identity = fileIdentity(path) else { return .missing }
        return installedFileState(identity)
    }

    static func digest(_ path: String) -> String? {
        guard let result = readDigest(path) else { return nil }
        return result.digest
    }

    static func readDigest(_ path: String) -> (digest: String, identity: FileIdentity)? {
        let fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return nil }
        defer { close(fd) }
        guard let first = fileIdentity(fd: fd), first.isRegularFile else { return nil }
        var hasher = SHA256()
        var total: Int64 = 0
        var buffer = [UInt8](repeating: 0, count: 64 * 1024)
        while true {
            let readCount = buffer.withUnsafeMutableBytes { read(fd, $0.baseAddress, $0.count) }
            if readCount < 0 { return nil }
            if readCount == 0 { break }
            hasher.update(data: Data(buffer[0..<readCount]))
            total += Int64(readCount)
        }
        guard let second = fileIdentity(fd: fd), second == first, total == first.size else { return nil }
        let hex = hasher.finalize().map { String(format: "%02x", $0) }.joined()
        return (hex, first)
    }

    static func sourcePreflight(_ path: String, verifySignature: Bool = true) throws -> SourcePreflight {
        let parent = (path as NSString).deletingLastPathComponent
        guard directoryChainIsSafe(parent, allowedOwners: [0, geteuid()], allowAdminGroupWrite: true) else {
            throw TunEngineError.unsafeSource("parent directory is not owned by root or the user or is group/world writable")
        }
        guard let before = fileIdentity(path) else {
            throw TunEngineError.unsafeSource("missing or unreadable")
        }
        guard isSafeSource(before) else {
            throw TunEngineError.unsafeSource("must be a single-link regular file without group or world write")
        }
        guard let read = readDigest(path), read.identity == before else {
            throw TunEngineError.unsafeSource("file changed while reading")
        }
        var signature = CodeSignatureAssessment(isValid: true, isAdHoc: false, teamIdentifier: nil, authority: nil)
        if verifySignature {
            signature = verifyCodeSignature(path)
            guard signature.isValid else { throw TunEngineError.signatureInvalid("codesign --verify failed") }
        }
        return SourcePreflight(digest: read.digest, size: before.size, identity: before, signature: signature)
    }

    static func parseCodeSignature(verifyStatus: Int32, displayOutput: String) -> CodeSignatureAssessment {
        let lines = displayOutput.split(whereSeparator: \.isNewline).map(String.init)
        func value(_ key: String) -> String? {
            let prefix = key + "="
            guard let line = lines.first(where: { $0.hasPrefix(prefix) }) else { return nil }
            let result = String(line.dropFirst(prefix.count)).trimmingCharacters(in: .whitespaces)
            return result.isEmpty ? nil : result
        }
        let signatureValue = value("Signature")?.lowercased()
        let team = value("TeamIdentifier")
        let authority = value("Authority")
        return CodeSignatureAssessment(isValid: verifyStatus == 0,
                                       isAdHoc: signatureValue == "adhoc",
                                       teamIdentifier: team == "not set" ? nil : team,
                                       authority: authority)
    }

    static func verifyCodeSignature(_ path: String) -> CodeSignatureAssessment {
        let verify = runTool("/usr/bin/codesign", ["--verify", "--strict", "--verbose=2", path])
        let display = runTool("/usr/bin/codesign", ["-dv", "--verbose=4", path])
        return parseCodeSignature(verifyStatus: verify.status, displayOutput: display.output)
    }

    struct ToolResult {
        let status: Int32
        let output: String
    }

    private final class ToolOutput: @unchecked Sendable {
        private let lock = NSLock()
        private var data = Data()

        func append(_ chunk: Data) {
            lock.lock()
            data.append(chunk)
            lock.unlock()
        }

        var combined: Data {
            lock.lock()
            defer { lock.unlock() }
            return data
        }
    }

    static func runTool(_ executable: String, _ arguments: [String], timeout: TimeInterval? = nil) -> ToolResult {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: executable)
        process.arguments = arguments
        let outPipe = Pipe()
        let errPipe = Pipe()
        process.standardOutput = outPipe
        process.standardError = errPipe
        do {
            try process.run()
        } catch {
            return ToolResult(status: -1, output: "\(error)")
        }
        let output = ToolOutput()
        let group = DispatchGroup()
        group.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            output.append(outPipe.fileHandleForReading.readDataToEndOfFile())
            group.leave()
        }
        group.enter()
        DispatchQueue.global(qos: .userInitiated).async {
            output.append(errPipe.fileHandleForReading.readDataToEndOfFile())
            group.leave()
        }
        if let timeout {
            let deadline = DispatchTime.now() + timeout
            if group.wait(timeout: deadline) == .timedOut {
                kill(process.processIdentifier, SIGKILL)
                _ = group.wait(timeout: .now() + 2)
                process.waitUntilExit()
                return ToolResult(status: 124, output: String(decoding: output.combined, as: UTF8.self))
            }
        } else {
            group.wait()
        }
        process.waitUntilExit()
        return ToolResult(status: process.terminationStatus,
                          output: String(decoding: output.combined, as: UTF8.self))
    }

    /// The root shell command that installs the copy; CI runs the same command with sudo.
    public static func installCommand(from bundled: String) -> String {
        guard let preflight = try? sourcePreflight(bundled) else { return "exit 1" }
        return installCommand(from: bundled, digest: preflight.digest, size: preflight.size)
    }

    static func installCommand(
        from bundled: String,
        digest: String,
        size: Int64,
        destination: String = TunEngine.installedPath,
        owner: String = "root:wheel",
        ownerID: uid_t = 0
    ) -> String {
        let folder = (destination as NSString).deletingLastPathComponent
        let template = folder + "/.mihomo.XXXXXX"
        return [
            "set -eu",
            "umask 022",
            "src=\(shellQuote(bundled))",
            "folder=\(shellQuote(folder))",
            "dst=\(shellQuote(destination))",
            "owner=\(shellQuote(owner))",
            "ownerID=\(ownerID)",
            "expected=\(shellQuote(digest))",
            "bytes=\(shellQuote(String(size)))",
            "if [ ! -e \"$folder\" ] && [ ! -L \"$folder\" ]; then /bin/mkdir -m 755 \"$folder\" && /usr/sbin/chown \"$owner\" \"$folder\"; fi",
            "[ -d \"$folder\" ] && [ ! -L \"$folder\" ] || exit 20",
            "[ \"$(/usr/bin/stat -f '%u' \"$folder\")\" = \"$ownerID\" ] || exit 21",
            "[ $(( 0$(/usr/bin/stat -f '%Lp' \"$folder\") & 022 )) -eq 0 ] || exit 21",
            "[ -f \"$src\" ] && [ ! -L \"$src\" ] || exit 10",
            "[ \"$(/usr/bin/stat -f '%l' \"$src\")\" = 1 ] || exit 10",
            "tmp=\"$(/usr/bin/mktemp \(shellQuote(template)))\"",
            "trap '[ -z \"$tmp\" ] || /bin/rm -f \"$tmp\"' EXIT",
            "/bin/cp -fX \"$src\" \"$tmp\" || exit 22",
            "/usr/sbin/chown \"$owner\" \"$tmp\" || exit 23",
            "/bin/chmod 755 \"$tmp\" || exit 24",
            "[ -f \"$tmp\" ] && [ ! -L \"$tmp\" ] || exit 25",
            "[ \"$(/usr/bin/stat -f '%l' \"$tmp\")\" = 1 ] || exit 26",
            "[ \"$(/usr/bin/stat -f '%z' \"$tmp\")\" = \"$bytes\" ] || exit 27",
            "first=$(/usr/bin/shasum -a 256 \"$tmp\" | /usr/bin/awk '{print $1}')",
            "[ \"$first\" = \"$expected\" ] || exit 11",
            "[ \"$(/usr/bin/stat -f '%u' \"$tmp\")\" = \"$ownerID\" ] || exit 28",
            "[ \"$(/usr/bin/stat -f '%Lp' \"$tmp\")\" = 755 ] || exit 29",
            "second=$(/usr/bin/shasum -a 256 \"$tmp\" | /usr/bin/awk '{print $1}')",
            "[ \"$second\" = \"$expected\" ] || exit 11",
            "/bin/chmod 4755 \"$tmp\" || exit 30",
            "[ $(( 0$(/usr/bin/stat -f '%p' \"$tmp\") & 07777 )) -eq $((04755)) ] || exit 31",
            "third=$(/usr/bin/shasum -a 256 \"$tmp\" | /usr/bin/awk '{print $1}')",
            "[ \"$third\" = \"$expected\" ] || exit 11",
            "if [ -e \"$dst\" ] && [ ! -f \"$dst\" ]; then exit 32; fi",
            "if [ -L \"$dst\" ]; then exit 32; fi",
            "/bin/mv -f \"$tmp\" \"$dst\" || exit 33",
            "trap - EXIT",
        ].joined(separator: "\n")
    }

    private static func install(from bundled: String, preflight: SourcePreflight) throws {
        let shell = installCommand(from: bundled, digest: preflight.digest, size: preflight.size)
        let prompt = String(localized: "po0-clash needs administrator permission to install its TUN engine.")
        let script = "do shell script \"\(appleScriptQuote(shell))\" with prompt \"\(appleScriptQuote(prompt))\" with administrator privileges"
        let result = runTool("/usr/bin/osascript", ["-e", script])
        guard result.status == 0 else {
            throw CocoaError(.userCancelled, userInfo: [NSLocalizedDescriptionKey: result.output])
        }
    }

    private static func shellQuote(_ value: String) -> String {
        "'" + value.replacingOccurrences(of: "'", with: "'\\''") + "'"
    }

    private static func appleScriptQuote(_ value: String) -> String {
        value.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
    }
}
