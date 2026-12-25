import Darwin
import Foundation

public enum PrivatePermissions {
    public static func restrictDirectory(_ path: String) -> Bool {
        restrict(path, type: 0o040000, mode: 0o700)
    }

    public static func restrictFile(_ path: String) -> Bool {
        restrict(path, type: 0o100000, mode: 0o600)
    }

    private static func restrict(_ path: String, type: UInt32, mode: mode_t) -> Bool {
        var before = stat()
        guard lstat(path, &before) == 0, UInt32(before.st_mode) & 0o170000 == type else { return false }
        if UInt32(before.st_mode) & 0o7777 == UInt32(mode) { return true }
        let fd = open(path, O_RDONLY | O_NOFOLLOW | O_CLOEXEC)
        guard fd >= 0 else { return false }
        defer { close(fd) }
        var after = stat()
        guard fstat(fd, &after) == 0,
              after.st_dev == before.st_dev, after.st_ino == before.st_ino,
              UInt32(after.st_mode) & 0o170000 == type else { return false }
        guard fchmod(fd, mode) == 0 else { return false }
        var done = stat()
        return fstat(fd, &done) == 0 && UInt32(done.st_mode) & 0o7777 == UInt32(mode)
    }
}
