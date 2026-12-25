import AppKit
import Foundation
import Network
import os
import Po0FFI
import Po0System
import ServiceManagement
import SystemConfiguration

let logger = Logger(subsystem: AppPaths.bundleID, category: "app")

enum AppPaths {
    static let bundleID = AppIdentity.bundleID

    /// The Flutter app was not sandboxed, so its files sit directly in this folder; the native core stays in `core`.
    static let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        .appendingPathComponent(bundleID, isDirectory: true)
    static let data = support.appendingPathComponent("core", isDirectory: true)
    static let primarySystemDNSRecordPath = support.appendingPathComponent("primary-system-dns.json").path

    static var bundledMihomo: String? {
        Bundle.main.url(forAuxiliaryExecutable: "mihomo")?.path
    }

    static var version: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "0.0.0"
    }

    static func coreOptions() throws -> CoreOptions {
        let files = FileManager.default
        try files.createDirectory(at: data, withIntermediateDirectories: true)
        if !tightenPrivatePermissions() {
            logger.error("could not restrict application support permissions")
        }
        let firstRun = !files.fileExists(atPath: data.appendingPathComponent("settings.json").path)
        let database = support.appendingPathComponent("database.sqlite").path
        return CoreOptions(
            dataDir: data.path,
            platform: .macOs,
            mihomoPath: bundledMihomo,
            legacyPrefs: firstRun ? legacyPreferences() : nil,
            legacyDatabase: files.fileExists(atPath: database) ? database : nil,
            appVersion: version
        )
    }

    @discardableResult
    static func tightenPrivatePermissions() -> Bool {
        let files = FileManager.default
        var ok = true
        for directory in [support, data] where files.fileExists(atPath: directory.path) {
            ok = PrivatePermissions.restrictDirectory(directory.path) && ok
        }
        let settings = data.appendingPathComponent("settings.json")
        if files.fileExists(atPath: settings.path) {
            ok = PrivatePermissions.restrictFile(settings.path) && ok
        }
        if files.fileExists(atPath: primarySystemDNSRecordPath) {
            ok = PrivatePermissions.restrictFile(primarySystemDNSRecordPath) && ok
        }
        return ok
    }

    /// On macOS Flutter's shared_preferences lives in this bundle id's user defaults as `flutter.*` keys, not in a
    /// file; dump them in the shared_preferences.json shape the core reads on the other platforms.
    private static func legacyPreferences() -> String? {
        let file = support.appendingPathComponent("shared_preferences.json")
        if FileManager.default.fileExists(atPath: file.path) { return file.path }
        guard let domain = UserDefaults.standard.persistentDomain(forName: bundleID) else { return nil }
        let values = domain.filter { $0.key.hasPrefix("flutter.") && JSONSerialization.isValidJSONObject([$0.value]) }
        guard !values.isEmpty, let json = try? JSONSerialization.data(withJSONObject: values) else { return nil }
        let dump = data.appendingPathComponent("legacy_shared_preferences.json")
        guard (try? json.write(to: dump, options: .atomic)) != nil else { return nil }
        return dump.path
    }
}

/// Reports physical connectivity changes. Virtual interfaces (mihomo's own utun) are ignored so starting TUN does
/// not look like a network change.
final class NetworkWatcher {
    private let monitor = NWPathMonitor()
    private let queue = DispatchQueue(label: "io.github.yuuukicreation.po0clash.network")
    private var state = NetworkPathChangeState()
    private var pending: DispatchWorkItem?
    private var onChange: (() -> Void)?
    private var suspended = false

    func start(_ onChange: @escaping () -> Void) {
        queue.sync {
            self.onChange = onChange
            suspended = false
            monitor.pathUpdateHandler = { [weak self] path in self?.receive(path) }
            monitor.start(queue: queue)
        }
    }

    func stop() {
        queue.sync {
            pending?.cancel()
            pending = nil
            monitor.cancel()
            onChange = nil
        }
    }

    func suspend() {
        queue.sync {
            suspended = true
            pending?.cancel()
            pending = nil
            state.suspend()
        }
    }

    func resume() {
        queue.sync {
            suspended = false
            pending?.cancel()
            pending = nil
            state.resume(Self.snapshot(of: monitor.currentPath))
            scheduleWork()
        }
    }

    private func receive(_ path: NWPath) {
        guard !suspended else { return }
        guard state.observe(Self.snapshot(of: path)) else { return }
        scheduleWork()
    }

    /// Runs on `queue`: cancel any prior candidate and debounce the armed snapshot.
    private func scheduleWork() {
        pending?.cancel()
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            self.pending = nil
            guard self.state.fire() != nil else { return }
            self.onChange?()
        }
        pending = work
        queue.asyncAfter(deadline: .now() + 1, execute: work)
    }

    private static func snapshot(of path: NWPath) -> NetworkPathSnapshot {
        let interfaces = path.availableInterfaces.compactMap { interface -> NetworkPathInterface? in
            let kind: NetworkPathInterface.Kind
            switch interface.type {
            case .wifi: kind = .wifi
            case .wiredEthernet: kind = .wiredEthernet
            case .cellular: kind = .cellular
            default: return nil
            }
            return NetworkPathInterface(name: interface.name, kind: kind)
        }
        let status: NetworkPathStatus
        switch path.status {
        case .satisfied: status = .satisfied
        case .unsatisfied: status = .unsatisfied
        case .requiresConnection: status = .requiresConnection
        @unknown default: status = .unsatisfied
        }
        return NetworkPathSnapshot(
            status: status,
            interfaces: interfaces,
            gateways: path.gateways.map { "\($0)" },
            isExpensive: path.isExpensive,
            isConstrained: path.isConstrained,
            supportsIPv4: path.supportsIPv4,
            supportsIPv6: path.supportsIPv6
        )
    }
}

enum NetworkServiceProbe {
    static func primary() -> NetworkServiceRecord? {
        guard let store = SCDynamicStoreCreate(nil, "po0-clash" as CFString, nil, nil) else { return nil }
        let global = SCDynamicStoreCopyValue(store, "Setup:/Network/Global/IPv4" as CFString) as? [String: Any]
        let order = (global?["ServiceOrder"] as? [String]) ?? []
        var ids: [String] = []
        var seen = Set<String>()
        for id in order + discoveredServiceIDs(from: store) where seen.insert(id).inserted {
            ids.append(id)
        }
        var records: [String: NetworkServiceRecord] = [:]
        for id in ids {
            let stateKey = "State:/Network/Service/\(id)/IPv4" as CFString
            let setupKey = "Setup:/Network/Service/\(id)" as CFString
            guard let state = SCDynamicStoreCopyValue(store, stateKey) as? [String: Any] else { continue }
            let setup = SCDynamicStoreCopyValue(store, setupKey) as? [String: Any]
            guard let record = NetworkServiceRecord(id: id, ipv4State: state, setup: setup) else { continue }
            records[id] = record
        }
        return PhysicalNetworkService.preferred(
            inOrder: order,
            records: records,
            defaultInterfaces: defaultRouteInterfaces()
        )
    }

    static func serviceName(forID id: String) -> String? {
        guard !id.isEmpty,
              let store = SCDynamicStoreCreate(nil, "po0-clash" as CFString, nil, nil)
        else { return nil }
        let setupKey = "Setup:/Network/Service/\(id)" as CFString
        guard let setup = SCDynamicStoreCopyValue(store, setupKey) as? [String: Any],
              let raw = setup["UserDefinedName"] as? String
        else { return nil }
        let name = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return name.isEmpty ? nil : name
    }

    private static func discoveredServiceIDs(from store: SCDynamicStore) -> [String] {
        let pattern = "State:/Network/Service/[^/]+/IPv4" as CFString
        let keys = (SCDynamicStoreCopyKeyList(store, pattern) as? [String]) ?? []
        let prefix = "State:/Network/Service/"
        let suffix = "/IPv4"
        return keys.compactMap { key -> String? in
            guard key.hasPrefix(prefix), key.hasSuffix(suffix) else { return nil }
            let id = key.dropFirst(prefix.count).dropLast(suffix.count)
            guard !id.isEmpty, !id.contains("/") else { return nil }
            return String(id)
        }.sorted()
    }

    private static func defaultRouteInterfaces() -> [String] {
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/sbin/netstat")
        process.arguments = ["-rn", "-f", "inet"]
        let output = Pipe()
        process.standardOutput = output
        process.standardError = FileHandle.nullDevice
        do {
            try process.run()
        } catch {
            return []
        }
        let data = output.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0 else { return [] }
        return DefaultRouteTable.defaultInterfaces(fromNetstat: String(decoding: data, as: UTF8.self))
    }
}

enum LaunchAtLogin {
    static var isEnabled: Bool { SMAppService.mainApp.status == .enabled }
    static var needsApproval: Bool { SMAppService.mainApp.status == .requiresApproval }

    static func set(_ enabled: Bool) throws {
        if enabled {
            try SMAppService.mainApp.register()
        } else {
            try SMAppService.mainApp.unregister()
        }
    }

    static func openSystemSettings() {
        SMAppService.openSystemSettingsLoginItems()
    }

    /// Valid only while the launch's open-application event is being handled; `-launchedAtLogin YES` stands in for CI.
    static var launchedAtLogin: Bool {
        if UserDefaults.standard.bool(forKey: "launchedAtLogin") { return true }
        guard let event = NSAppleEventManager.shared().currentAppleEvent,
              event.eventID == AEEventID(kAEOpenApplication)
        else { return false }
        return event.paramDescriptor(forKeyword: AEKeyword(keyAEPropData))?.enumCodeValue == OSType(keyAELaunchedAsLogInItem)
    }
}

enum AppLanguage {
    static func store(_ code: String?) {
        if let code {
            UserDefaults.standard.set([code == "zh_CN" ? "zh-Hans" : code], forKey: "AppleLanguages")
        } else {
            UserDefaults.standard.removeObject(forKey: "AppleLanguages")
        }
    }

    /// The new copy waits for this one to exit, since the core and the engine port allow one instance.
    static func relaunch() {
        let waiter = Process()
        waiter.executableURL = URL(fileURLWithPath: "/bin/sh")
        waiter.arguments = [
            "-c", "while kill -0 \"$1\" 2>/dev/null; do sleep 0.2; done; /usr/bin/open \"$0\"",
            Bundle.main.bundlePath, String(ProcessInfo.processInfo.processIdentifier),
        ]
        try? waiter.run()
        NSApp.terminate(nil)
    }
}
