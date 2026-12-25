import Foundation
import os

public final class PrimarySystemDNSController {
    public typealias Runner = ([String]) -> (status: Int32, output: String)
    public typealias ServiceNameResolver = (String) -> String?

    private enum RestoreOutcome {
        case restored
        case retry
    }

    private let queue = DispatchQueue(label: "io.github.yuuukicreation.po0clash.systemdns")
    private let networksetup = "/usr/sbin/networksetup"
    private let storePath: String
    private let runTool: Runner
    private let serviceNameResolver: ServiceNameResolver?
    private let logger = Logger(subsystem: AppIdentity.bundleID, category: "dns")
    private var records: [String: SystemDNSPatch] = [:]
    private var userControlled: Set<String> = []
    private var loaded = false
    private var stopped = false

    public convenience init(storePath: String, serviceNameResolver: ServiceNameResolver? = nil) {
        self.init(
            storePath: storePath,
            runner: { Self.networksetupRunner($0) },
            serviceNameResolver: serviceNameResolver
        )
    }

    public init(
        storePath: String,
        runner: @escaping Runner,
        serviceNameResolver: ServiceNameResolver? = nil
    ) {
        self.storePath = storePath
        runTool = runner
        self.serviceNameResolver = serviceNameResolver
    }

    public func reconcile(active: Bool, service: NetworkServiceRecord?) {
        queue.async { [weak self] in
            guard let self, !self.stopped else { return }
            self.reconcileOnQueue(active: active, service: service)
        }
    }

    public func stop() {
        queue.sync {
            stopped = true
            guard loadRecordsIfNeeded() else { return }
            restoreAll()
        }
    }

    func waitForPendingWork() {
        queue.sync {}
    }

    private func loadRecordsIfNeeded() -> Bool {
        guard !loaded else { return true }
        do {
            let saved = try SystemDNSRecordStore.load(storePath)
            records = Dictionary(saved.map { ($0.identityKey, $0) }, uniquingKeysWith: { _, latest in latest })
            loaded = true
            return true
        } catch {
            logger.error("could not load system DNS restore records: \(error.localizedDescription, privacy: .public)")
            return false
        }
    }

    private func reconcileOnQueue(active: Bool, service: NetworkServiceRecord?) {
        guard loadRecordsIfNeeded() else { return }
        guard active else {
            restoreAll()
            return
        }
        guard let service, let name = SystemDNSPlanner.serviceName(for: service) else { return }
        let stableID = service.id.isEmpty ? nil : service.id
        let targetKey = SystemDNSPatch.identityKey(serviceID: stableID, service: name)
        guard adoptLegacyTarget(serviceID: stableID, name: name, targetKey: targetKey) else { return }
        refreshTargetName(name: name, targetKey: targetKey)
        restoreOtherServices(except: targetKey)
        guard !records.keys.contains(where: { $0 != targetKey }) else { return }
        if userControlled.contains(targetKey) {
            if let patch = records[targetKey] { _ = removeRecord(patch) }
            return
        }
        if let patch = records[targetKey] {
            guard let current = read(name) else { return }
            if current == patch.servers {
                if patch.restorePending {
                    guard removeRecord(patch) else { return }
                } else {
                    userControlled.insert(targetKey)
                    _ = removeRecord(patch)
                    return
                }
            } else if current == patch.applied {
                return
            } else {
                userControlled.insert(targetKey)
                _ = removeRecord(patch)
                return
            }
        }
        guard let current = read(name),
              let patch = SystemDNSPlanner.makePatch(serviceID: stableID, service: name, current: current)
        else { return }
        guard commit({ $0[targetKey] = patch }) else { return }
        guard write(name, patch.applied) else {
            _ = commit { $0.removeValue(forKey: targetKey) }
            return
        }
    }

    private func adoptLegacyTarget(serviceID: String?, name: String, targetKey: String) -> Bool {
        let legacyKeys = records.filter { $0.value.serviceID == nil && $0.value.service == name }.keys
        guard !legacyKeys.isEmpty else { return true }
        if let target = records[targetKey] {
            guard commit({ next in legacyKeys.forEach { next.removeValue(forKey: $0) } }) else { return false }
            for key in legacyKeys where userControlled.remove(key) != nil {
                userControlled.insert(targetKey)
            }
            return true
        }
        guard let legacyKey = legacyKeys.first, let legacy = records[legacyKey] else { return true }
        let migrated = SystemDNSPatch(
            serviceID: serviceID,
            service: name,
            servers: legacy.servers,
            applied: legacy.applied,
            restorePending: legacy.restorePending
        )
        guard commit({ next in
            next.removeValue(forKey: legacyKey)
            next[targetKey] = migrated
        }) else { return false }
        if userControlled.remove(legacyKey) != nil {
            userControlled.insert(targetKey)
        }
        return true
    }

    private func refreshTargetName(name: String, targetKey: String) {
        guard let patch = records[targetKey], patch.service != name else { return }
        let renamed = SystemDNSPatch(
            serviceID: patch.serviceID,
            service: name,
            servers: patch.servers,
            applied: patch.applied,
            restorePending: patch.restorePending
        )
        _ = commit { $0[targetKey] = renamed }
    }

    private func restoreOtherServices(except targetKey: String) {
        let others = records.filter { $0.key != targetKey }.sorted { $0.key < $1.key }
        for entry in others {
            guard records[entry.key] != nil else { continue }
            if userControlled.contains(entry.key) {
                _ = removeRecord(entry.value)
            } else {
                _ = restore(entry.value)
            }
        }
    }

    private func restoreAll() {
        for patch in records.values.sorted(by: { $0.identityKey < $1.identityKey }) {
            _ = restore(patch)
        }
    }

    private func restore(_ patch: SystemDNSPatch) -> RestoreOutcome {
        let key = patch.identityKey
        if userControlled.contains(key) {
            return removeRecord(patch) ? .restored : .retry
        }
        let name: String
        if let serviceID = patch.serviceID, !serviceID.isEmpty {
            if let serviceNameResolver {
                guard let currentName = serviceNameResolver(serviceID), !currentName.isEmpty else {
                    _ = removeRecord(patch)
                    return .restored
                }
                name = currentName
            } else {
                name = patch.service
            }
        } else {
            name = patch.service
        }
        guard let current = read(name) else {
            if patch.serviceID == nil || patch.serviceID?.isEmpty == true {
                _ = removeRecord(patch)
                return .restored
            }
            return .retry
        }
        if current == patch.servers {
            if patch.restorePending {
                return removeRecord(patch) ? .restored : .retry
            }
            userControlled.insert(key)
            return removeRecord(patch) ? .restored : .retry
        }
        guard SystemDNSPlanner.shouldRestore(current: current, patch: patch) else {
            userControlled.insert(key)
            _ = removeRecord(patch)
            return .restored
        }
        if !patch.restorePending {
            let pending = SystemDNSPatch(
                serviceID: patch.serviceID,
                service: patch.service,
                servers: patch.servers,
                applied: patch.applied,
                restorePending: true
            )
            guard commit({ $0[key] = pending }) else { return .retry }
        }
        guard write(name, patch.servers) else { return .retry }
        guard let confirmed = read(name), confirmed == patch.servers else { return .retry }
        return removeRecord(patch) ? .restored : .retry
    }

    @discardableResult
    private func removeRecord(_ patch: SystemDNSPatch) -> Bool {
        let key = patch.identityKey
        guard records[key] != nil else { return true }
        return commit { $0.removeValue(forKey: key) }
    }

    @discardableResult
    private func commit(_ mutate: (inout [String: SystemDNSPatch]) -> Void) -> Bool {
        var next = records
        mutate(&next)
        do {
            if next.isEmpty {
                try SystemDNSRecordStore.clear(storePath)
            } else {
                try SystemDNSRecordStore.save(next.values.sorted { $0.identityKey < $1.identityKey }, to: storePath)
            }
            records = next
            return true
        } catch {
            logger.error("could not persist system DNS restore records: \(error.localizedDescription, privacy: .public)")
            return false
        }
    }

    private func read(_ service: String) -> [String]? {
        let result = runTool(["-getdnsservers", service])
        guard result.status == 0 else { return nil }
        return SystemDNSPlanner.parseServers(result.output)
    }

    private func write(_ service: String, _ servers: [String]) -> Bool {
        var arguments = ["-setdnsservers", service]
        arguments.append(contentsOf: servers.isEmpty ? ["Empty"] : servers)
        return runTool(arguments).status == 0
    }

    private static func networksetupRunner(_ arguments: [String]) -> (status: Int32, output: String) {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/networksetup")
        process.arguments = arguments
        let output = Pipe()
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do { try process.run() } catch { return (-1, "") }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        return (process.terminationStatus, String(decoding: data, as: UTF8.self))
    }
}
