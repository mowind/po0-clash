import Darwin
import Foundation

public enum SystemDNSRecordStoreError: Error, Equatable {
    case openFailed(Int32)
    case readFailed(Int32)
    case writeFailed(Int32)
    case encodeFailed
    case decodeFailed
    case notRegularFile
    case tooLarge
    case renameFailed(Int32)
    case removeFailed(Int32)
}

public enum SystemDNSRecordStore {
    public static let maxBytes = 64 * 1024

    public static func load(_ path: String) throws -> [SystemDNSPatch] {
        let fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else {
            if errno == ENOENT { return [] }
            throw SystemDNSRecordStoreError.openFailed(errno)
        }
        defer { close(fd) }
        var info = stat()
        guard fstat(fd, &info) == 0 else { throw SystemDNSRecordStoreError.readFailed(errno) }
        guard (info.st_mode & 0o170000) == 0o100000 else { throw SystemDNSRecordStoreError.notRegularFile }
        guard info.st_size <= Int64(maxBytes) else { throw SystemDNSRecordStoreError.tooLarge }
        var data = Data()
        var buffer = [UInt8](repeating: 0, count: 4096)
        while true {
            let count = buffer.withUnsafeMutableBytes { read(fd, $0.baseAddress, $0.count) }
            if count < 0 {
                if errno == EINTR { continue }
                throw SystemDNSRecordStoreError.readFailed(errno)
            }
            if count == 0 { break }
            data.append(contentsOf: buffer[0..<count])
            if data.count > maxBytes { throw SystemDNSRecordStoreError.tooLarge }
        }
        do {
            return try JSONDecoder().decode([SystemDNSPatch].self, from: data)
        } catch {
            throw SystemDNSRecordStoreError.decodeFailed
        }
    }

    public static func save(_ records: [SystemDNSPatch], to path: String) throws {
        let data: Data
        do {
            data = try JSONEncoder().encode(records)
        } catch {
            throw SystemDNSRecordStoreError.encodeFailed
        }
        guard data.count <= maxBytes else { throw SystemDNSRecordStoreError.tooLarge }
        let url = URL(fileURLWithPath: path)
        let directory = url.deletingLastPathComponent().path
        let tempPath = directory + "/." + url.lastPathComponent + "." + UUID().uuidString
        let fd = open(tempPath, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, 0o600)
        guard fd >= 0 else { throw SystemDNSRecordStoreError.openFailed(errno) }
        var handleOpen = true
        var renamed = false
        defer {
            if handleOpen { close(fd) }
            if !renamed { unlink(tempPath) }
        }
        try data.withUnsafeBytes { raw in
            guard let base = raw.baseAddress else { return }
            var offset = 0
            while offset < raw.count {
                let count = write(fd, base.advanced(by: offset), raw.count - offset)
                if count < 0 {
                    if errno == EINTR { continue }
                    throw SystemDNSRecordStoreError.writeFailed(errno)
                }
                offset += count
            }
        }
        guard fchmod(fd, 0o600) == 0 else { throw SystemDNSRecordStoreError.writeFailed(errno) }
        guard fsync(fd) == 0 else { throw SystemDNSRecordStoreError.writeFailed(errno) }
        let closeCode = close(fd)
        handleOpen = false
        guard closeCode == 0 else { throw SystemDNSRecordStoreError.writeFailed(errno) }
        guard rename(tempPath, path) == 0 else { throw SystemDNSRecordStoreError.renameFailed(errno) }
        renamed = true
    }

    public static func clear(_ path: String) throws {
        guard unlink(path) == 0 || errno == ENOENT else {
            throw SystemDNSRecordStoreError.removeFailed(errno)
        }
    }
}
