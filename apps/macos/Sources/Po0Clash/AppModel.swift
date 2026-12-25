import AppKit
import Foundation
import Po0FFI
import Po0System

@MainActor
final class MenuTraffic: ObservableObject {
    @Published var speed: Traffic?
    @Published var icon = MenuBarIcon.mark
}

@MainActor
final class AppModel: ObservableObject {
    static let shared = AppModel()

    @Published private(set) var status: Status?
    let menuTraffic = MenuTraffic()
    @Published private(set) var exitIp: ExitIp?
    @Published private(set) var appSettings: AppSettings? {
        didSet {
            Theme.apply(appSettings)
            Hotkeys.shared.register(appSettings?.hotkeys ?? [])
            updateTrafficTimer()
            updateTrafficActiveState()
        }
    }
    @Published private(set) var profiles: [Profile] = []
    @Published private(set) var groups: [ProxyGroup] = []
    @Published private(set) var whitelist: WhitelistState?
    @Published private(set) var testingGroups: Set<String> = []
    @Published private(set) var busy = false
    @Published private(set) var launchError: String?
    @Published var notice: String? {
        didSet {
            if let notice { MainWindow.shared.emit("shell-error", notice) }
        }
    }
    @Published private var proxyPort: UInt16?
    var showsMenuBarSpeed: Bool { appSettings?.traySpeed ?? true }

    var proxyCommand: String? {
        guard let port = proxyPort, port != 0 else { return nil }
        let proxy = "http://127.0.0.1:\(port)"
        return "export https_proxy=\(proxy) http_proxy=\(proxy) all_proxy=\(proxy)"
    }

    private var client: CoreClient?
    private var readyWaiters: [CheckedContinuation<Void, Never>] = []
    private var launchNotice: LaunchCheck?
    private let network = NetworkWatcher()
    private var trafficTimer: Timer?
    private var traffic: Traffic?
    private var trafficPollInFlight = false
    private var trafficGeneration = 0
    private var exitIpTask: Task<Result<ExitIp, Error>, Never>?
    private var exitIpEpoch: UInt64 = 0
    private var exitIpFetchedEpoch: UInt64 = 0
    private var exitIpFetchedAt: Date?
    private var exitIpDirty = false
    private var menuVisible = false
    private var windowVisible = false
    private var monitorActiveState: Bool?
    private var monitorActiveTask: Task<Void, Never>?
    private var trafficActiveState: Bool?
    private var trafficActiveTask: Task<Void, Never>?
    private var busyCount = 0
    private var settingsSaveTask: Task<Void, Never>?
    private var pendingSettings: AppSettings?
    private var settingsRevision: UInt64 = 0
    private var lastPortRevision: UInt64 = 0
    private var lastPortGroupsEpoch: UInt64 = 0
    private var measuredDelays: [String: UInt32] = [:]
    private var pendingDelayNodes: Set<String> = []
    private var delayIndex: [String: [(Int, Int)]] = [:]
    private var delayIndexValid = false
    private var delayQueue: [String] = []
    private var delayActiveGroup: String?
    private var delayToken: UUID?
    private var delayBatch: DelayTestBatch?
    private var delayStartTask: Task<Void, Never>?
    private var delayCursor: UInt32 = 0
    private var delayPollTask: Task<Void, Never>?
    private var delayPollToken: UUID?
    private var delayPollPending = false
    private var delayPageBatchID: UInt32?
    private var delayOwnership: UInt64 = 0
    private var statusEpoch: UInt64 = 0
    private var groupsEpoch: UInt64 = 0
    private var profilesEpoch: UInt64 = 0
    private var whitelistEpoch: UInt64 = 0
    private var routeEpoch: UInt64 = 0
    private var statusDirty = false
    private var groupsDirty = false
    private var profilesDirty = false
    private var whitelistDirty = false
    private var forceFullRefresh = false
    private var statusFetchedEpoch: UInt64?
    private var groupsFetchedEpoch: UInt64?
    private var profilesFetchedEpoch: UInt64?
    private var whitelistFetchedEpoch: UInt64?
    private var refreshTask: Task<Void, Never>?
    private var acceptsLinks = false
    private var pendingLinks: [URL] = []
    private var workspaceObservers: [NSObjectProtocol] = []
    private let primarySystemDNS = PrimarySystemDNSController(
        storePath: AppPaths.primarySystemDNSRecordPath,
        serviceNameResolver: { NetworkServiceProbe.serviceName(forID: $0) }
    )
    private lazy var systemDNSAutoSwitch = SystemDNSAutoSwitch(
        serviceProvider: { NetworkServiceProbe.primary() },
        reconcile: { [weak self] active, service in
            self?.primarySystemDNS.reconcile(active: active, service: service)
        }
    )

    private static let tunDenied = String(
        localized: "TUN was not authorized, so po0-clash keeps using the system proxy."
    )

    var isOn: Bool {
        switch status?.engine {
        case .starting?, .running?: return true
        default: return false
        }
    }

    var isRunning: Bool {
        if case .running? = status?.engine { return true }
        return false
    }

    func launch(atLogin: Bool) {
        observeWorkspace()
        Task {
            do {
                let options = try await background { try AppPaths.coreOptions() }
                let forwarder = ChangeForwarder { change in
                    Task { @MainActor in AppModel.shared.handle(change) }
                }
                let client = try await CoreClient.open(options, listener: forwarder)
                self.client = client
                updateMonitorActiveState()
                updateTrafficActiveState()
                logger.notice("core ready")
                let launchCheck = try await client.launchStarted()
                if launchCheck.recovery != .normal {
                    logger.notice("previous launch did not finish: \(String(describing: launchCheck.recovery), privacy: .public)")
                    launchNotice = launchCheck
                }
                await refreshAll()
                releaseWaiters()
                adoptLegacySettings()
                AppLanguage.store(appSettings?.language)
                if appSettings?.disclaimerAccepted == false, !Showcase.isScripted, !confirmDisclaimer() {
                    NSApp.terminate(nil)
                    return
                }
                if !atLogin, !Showcase.keepsWindowClosed, appSettings?.silentLaunch != true { MainWindow.shared.show() }
                acceptsLinks = true
                let links = pendingLinks
                pendingLinks = []
                openLinks(links)
                await adoptInstalledTunEngine()
                network.start {
                    Task { @MainActor in AppModel.shared.handleNetworkChange(client) }
                }
                let resume = atLogin ? (try? await client.wasConnected()) == true : false
                if launchCheck.recovery == .normal, resume || appSettings?.autoConnect == true {
                    await connect()?.value
                }
                try? await client.launchFinished()
            } catch {
                launchError = describe(error)
                releaseWaiters()
                logger.error("core failed to start: \(self.launchError ?? "", privacy: .public)")
                if !Showcase.keepsWindowClosed { MainWindow.shared.show() }
            }
        }
    }

    func shutdown(then done: @escaping () -> Void) {
        logger.notice("shutting down")
        for observer in workspaceObservers {
            NSWorkspace.shared.notificationCenter.removeObserver(observer)
        }
        workspaceObservers = []
        network.stop()
        primarySystemDNS.stop()
        trafficTimer?.invalidate()
        trafficTimer = nil
        refreshTask?.cancel()
        refreshTask = nil
        delayPollTask?.cancel()
        delayPollTask = nil
        exitIpTask?.cancel()
        exitIpTask = nil
        guard let client else { return done() }
        var finished = false
        let finish = {
            guard !finished else { return }
            finished = true
            logger.notice("shutdown finished")
            done()
        }
        client.shutdown(then: finish)
        DispatchQueue.global().asyncAfter(deadline: .now() + 8) { onMainRunLoop(finish) }
    }

    var hasCore: Bool { client != nil }

    /// The page can load before the core has opened; its commands wait here instead of failing.
    func coreClient() async throws -> CoreClient {
        if client == nil, launchError == nil {
            await withCheckedContinuation { readyWaiters.append($0) }
        }
        guard let client else { throw MessageError(launchError ?? "the core is not available") }
        return client
    }

    private func releaseWaiters() {
        let waiters = readyWaiters
        readyWaiters = []
        for waiter in waiters { waiter.resume() }
    }

    func takeLaunchNotice() -> LaunchCheck? {
        defer { launchNotice = nil }
        return launchNotice
    }

    // MARK: Connection

    func setConnected(_ on: Bool) {
        if on {
            connect()
        } else {
            command { try await $0.stop() }
        }
    }

    func reconnect() {
        command { client in
            try await client.stop()
            try await self.prepareRoute(client)
            try await client.start()
        }
    }

    @discardableResult
    private func connect() -> Task<Void, Never>? {
        command { client in
            try await self.prepareRoute(client)
            try await client.start()
        }
    }

    func setMode(_ mode: Mode) {
        command { try await $0.setMode(mode) }
    }

    func setRouteMode(_ mode: RouteMode) {
        command { client in
            if try await !self.applyRoute(mode, client) { self.notice = Self.tunDenied }
        }
    }

    func selectProfile(_ id: String) {
        command { try await $0.selectProfile(id) }
    }

    func start() async throws {
        try await engineCommand { client in
            try await self.prepareRoute(client)
            try await client.start()
        }
    }

    func changeRoute(_ mode: RouteMode) async throws {
        try await engineCommand { client in
            if try await !self.applyRoute(mode, client) { throw MessageError(Self.tunDenied) }
        }
    }

    /// False when TUN was asked for and the administrator prompt was declined; the route is then left as it was.
    private func applyRoute(_ mode: RouteMode, _ client: CoreClient) async throws -> Bool {
        if mode == .tun {
            guard let engine = await installTunEngine() else { return false }
            try await client.setMihomoPath(engine)
        } else if let bundled = AppPaths.bundledMihomo {
            try await client.setMihomoPath(bundled)
        }
        try await client.setRouteMode(mode)
        return true
    }

    /// A saved TUN choice can outlive the root copy (an app update changes the bundled binary), so connecting
    /// re-checks it and falls back to the system proxy when the user declines the prompt.
    private func prepareRoute(_ client: CoreClient) async throws {
        guard (try await client.status()).routeMode == .tun else { return }
        if let engine = await installTunEngine() {
            try await client.setMihomoPath(engine)
            return
        }
        if let bundled = AppPaths.bundledMihomo { try await client.setMihomoPath(bundled) }
        try await client.setRouteMode(.systemProxy)
        notice = Self.tunDenied
    }

    private func installTunEngine() async -> String? {
        guard let bundled = AppPaths.bundledMihomo else { return nil }
        return try? await background { TunEngine.ensureInstalled(from: bundled) }
    }

    private func adoptInstalledTunEngine() async {
        guard let client, status?.routeMode == .tun, let bundled = AppPaths.bundledMihomo else { return }
        let ready = (try? await background { TunEngine.isInstalled(matching: bundled) }) == true
        if ready { try? await client.setMihomoPath(TunEngine.installedPath) }
    }

    // MARK: Profiles

    /// A clash://install-config link that opens the app waits until the core is ready and the disclaimer is accepted.
    func openLinks(_ links: [URL]) {
        guard acceptsLinks else {
            pendingLinks += links
            return
        }
        for link in links {
            guard link.host == "install-config",
                  let address = URLComponents(url: link, resolvingAgainstBaseURL: false)?
                      .queryItems?.first(where: { $0.name == "url" })?.value
            else { continue }
            MainWindow.shared.show(page: "profiles")
            let alert = NSAlert()
            alert.messageText = String(localized: "Add Subscription")
            alert.informativeText = String(localized: "Add the subscription at \(address)?")
            alert.addButton(withTitle: String(localized: "Add"))
            alert.addButton(withTitle: String(localized: "Cancel"))
            activateApp()
            guard alert.runModal() == .alertFirstButtonReturn else { continue }
            attempt { _ = try await $0.addSubscription(address) }
        }
    }

    // MARK: Proxies

    func selectNode(group: String, node: String) {
        attempt { client in
            try await client.selectNode(group: group, node: node)
        }
    }

    func testDelay(_ group: String) {
        guard client != nil, !testingGroups.contains(group) else { return }
        guard let target = groups.first(where: { $0.name == group }), !target.nodes.isEmpty else { return }
        testingGroups.insert(group)
        delayQueue.append(group)
        startNextDelayBatch()
    }

    func testNodeDelay(_ node: String) async throws -> UInt32 {
        let client = try await coreClient()
        let before = try await client.status()
        let epoch = routeEpoch
        let delay = try await client.testNodeDelay(node)
        let after = try await client.status()
        guard before.sessionGeneration == after.sessionGeneration,
              before.configGeneration == after.configGeneration,
              epoch == routeEpoch
        else { throw MessageError("the active configuration changed during the delay test") }
        return delay
    }

    func pageStartDelayTest(nodes: [String]) async throws -> DelayTestBatch {
        let client = try await coreClient()
        invalidateDelayTests()
        let ownership = delayOwnership
        let batch = try await client.startDelayTest(nodes: nodes)
        guard ownership == delayOwnership else {
            try? await client.cancelDelayTest(id: batch.id)
            return batch
        }
        delayPageBatchID = batch.id
        return batch
    }

    func pageCancelDelayTest(id: UInt32) async throws {
        let client = try await coreClient()
        try await client.cancelDelayTest(id: id)
        if delayPageBatchID == id { delayPageBatchID = nil }
        if delayBatch?.id == id { scheduleDelayPoll() }
    }

    func pageDelayTestStatus(id: UInt32, cursor: UInt32) async throws -> DelayTestSnapshot {
        let client = try await coreClient()
        let snapshot = try await client.delayTestStatus(id: id, cursor: cursor)
        if snapshot.state != .running, delayBatch?.id == id, let token = delayToken {
            finishDelayBatch(token: token)
        }
        return snapshot
    }

    func cancelDelayTest(_ group: String) {
        if let index = delayQueue.firstIndex(of: group) {
            delayQueue.remove(at: index)
            if testingGroups.contains(group) { testingGroups.remove(group) }
            return
        }
        guard delayActiveGroup == group else { return }
        guard let batch = delayBatch else {
            delayToken = nil
            delayActiveGroup = nil
            delayCursor = 0
            delayPollPending = false
            delayPollToken = nil
            delayPollTask?.cancel()
            delayPollTask = nil
            if testingGroups.contains(group) { testingGroups.remove(group) }
            flushDelayUpdates()
            startNextDelayBatch()
            return
        }
        let token = delayToken
        Task {
            try? await client?.cancelDelayTest(id: batch.id)
            if delayToken == token, delayBatch?.id == batch.id { scheduleDelayPoll() }
        }
    }

    private func startNextDelayBatch() {
        guard delayActiveGroup == nil, delayStartTask == nil, !delayQueue.isEmpty else { return }
        let group = delayQueue.removeFirst()
        guard let client, let target = groups.first(where: { $0.name == group }), !target.nodes.isEmpty else {
            if testingGroups.contains(group) { testingGroups.remove(group) }
            startNextDelayBatch()
            return
        }
        delayPageBatchID = nil
        delayOwnership &+= 1
        let nodes = target.nodes.map(\.name)
        let profile = status?.profileId
        let token = UUID()
        delayActiveGroup = group
        delayToken = token
        delayBatch = nil
        delayCursor = 0
        delayStartTask = Task {
            do {
                let batch = try await client.startDelayTest(nodes: nodes)
                delayStartTask = nil
                guard delayToken == token, profile == status?.profileId else {
                    try? await client.cancelDelayTest(id: batch.id)
                    if delayToken == token {
                        finishDelayBatch(token: token)
                    } else {
                        startNextDelayBatch()
                    }
                    return
                }
                delayBatch = batch
                scheduleDelayPoll()
            } catch {
                delayStartTask = nil
                guard delayToken == token else {
                    startNextDelayBatch()
                    return
                }
                notice = describe(error)
                finishDelayBatch(token: token)
            }
        }
    }

    private func scheduleDelayPoll() {
        guard delayActiveGroup != nil, delayBatch != nil else { return }
        guard let token = delayToken else { return }
        if let task = delayPollTask {
            if delayPollToken == token {
                delayPollPending = true
                return
            }
            task.cancel()
            delayPollTask = nil
            delayPollToken = nil
            delayPollPending = false
        }
        delayPollToken = token
        delayPollTask = Task {
            defer {
                if delayPollToken == token {
                    delayPollTask = nil
                    delayPollToken = nil
                }
            }
            await pollDelayBatch(token: token)
        }
    }

    private func pollDelayBatch(token: UUID) async {
        while true {
            guard delayToken == token, let batch = delayBatch, let client else { return }
            guard let snapshot = try? await client.delayTestStatus(id: batch.id, cursor: delayCursor) else {
                finishDelayBatch(token: token)
                return
            }
            guard delayToken == token else { return }
            delayCursor = snapshot.nextCursor
            if snapshot.state != .superseded {
                for result in snapshot.results { recordDelay(name: result.name, delay: result.delay) }
                flushDelayUpdates()
            }
            if snapshot.state != .running {
                finishDelayBatch(token: token)
                return
            }
            if !delayPollPending { return }
            delayPollPending = false
        }
    }

    private func finishDelayBatch(token: UUID) {
        guard delayToken == token else { return }
        let group = delayActiveGroup
        delayToken = nil
        delayActiveGroup = nil
        delayBatch = nil
        delayCursor = 0
        delayPollPending = false
        if let group, testingGroups.contains(group) { testingGroups.remove(group) }
        flushDelayUpdates()
        startNextDelayBatch()
    }

    private func recordDelay(name: String, delay: UInt32) {
        measuredDelays[name] = delay
        pendingDelayNodes.insert(name)
    }

    private func flushDelayUpdates() {
        guard !pendingDelayNodes.isEmpty else { return }
        let names = pendingDelayNodes
        pendingDelayNodes.removeAll()
        if !delayIndexValid {
            var index: [String: [(Int, Int)]] = [:]
            for (groupIndex, group) in groups.enumerated() {
                for (nodeIndex, node) in group.nodes.enumerated() {
                    index[node.name, default: []].append((groupIndex, nodeIndex))
                }
            }
            delayIndex = index
            delayIndexValid = true
        }
        var next = groups
        var changed = false
        for name in names {
            guard let delay = measuredDelays[name], let spots = delayIndex[name] else { continue }
            for (groupIndex, nodeIndex) in spots where next[groupIndex].nodes[nodeIndex].delay != delay {
                next[groupIndex].nodes[nodeIndex].delay = delay
                changed = true
            }
        }
        if changed {
            groups = next
            MainWindow.shared.emit("core-change", "groups")
        }
    }

    private func invalidateDelayTests() {
        delayToken = nil
        delayActiveGroup = nil
        delayBatch = nil
        delayPageBatchID = nil
        delayOwnership &+= 1
        delayCursor = 0
        delayPollPending = false
        delayPollToken = nil
        delayPollTask?.cancel()
        delayPollTask = nil
        delayQueue.removeAll()
        pendingDelayNodes.removeAll()
        if !testingGroups.isEmpty { testingGroups.removeAll() }
    }

    private func confirmDisclaimer() -> Bool {
        let alert = NSAlert()
        alert.messageText = String(localized: "Disclaimer")
        alert.informativeText = String(
            localized: "This software is intended only for non-commercial uses such as learning and research. Using it for any commercial purpose is strictly prohibited; any commercial activity is unrelated to this software."
        )
        alert.addButton(withTitle: String(localized: "Agree"))
        alert.addButton(withTitle: String(localized: "Quit"))
        activateApp()
        let agreed = alert.runModal() == .alertFirstButtonReturn
        if agreed { updateAppSettings { $0.disclaimerAccepted = true } }
        return agreed
    }

    // MARK: Settings

    /// The menu bar speed switch lived in this app's own defaults before the core kept app settings.
    private func adoptLegacySettings() {
        let defaults = UserDefaults.standard
        guard let traySpeed = defaults.object(forKey: "showsMenuBarSpeed") as? Bool else { return }
        defaults.removeObject(forKey: "showsMenuBarSpeed")
        if !traySpeed { updateAppSettings { $0.traySpeed = false } }
    }

    func updateAppSettings(_ change: (inout AppSettings) -> Void) {
        guard client != nil, var next = appSettings else { return }
        change(&next)
        guard next != appSettings else { return }
        appSettings = next
        settingsRevision += 1
        pendingSettings = next
        guard settingsSaveTask == nil else { return }
        settingsSaveTask = Task { await saveAppSettings() }
    }

    private func saveAppSettings() async {
        defer { settingsSaveTask = nil }
        guard let client else { return }
        await SettingsSaveDrainer.drain(
            takePending: { () -> AppSettings? in
                guard let next = pendingSettings else { return nil }
                pendingSettings = nil
                return next
            },
            save: { (next: AppSettings) async in
                let revision = settingsRevision
                do {
                    try await client.setAppSettings(next)
                } catch {
                    notice = describe(error)
                }
                if pendingSettings == nil, let actual = try? await client.appSettings(), revision == settingsRevision {
                    if appSettings != actual { appSettings = actual }
                }
            },
            afterDrain: {
                updatePrimarySystemDNS()
                _ = try? await background { AppPaths.tightenPrivatePermissions() }
            },
            hasPending: { pendingSettings != nil }
        )
    }

    /// macOS reads an app's language at launch, so one saved by the page reaches the menu on the next start.
    func storeAppSettings(_ settings: AppSettings) async throws {
        let client = try await coreClient()
        await settingsSaveTask?.value
        try await client.setAppSettings(settings)
        settingsRevision += 1
        if settings.language != appSettings?.language { AppLanguage.store(settings.language) }
        let next = (try? await client.appSettings()) ?? settings
        if appSettings != next { appSettings = next }
        updatePrimarySystemDNS()
        _ = try? await background { AppPaths.tightenPrivatePermissions() }
    }

    private func refreshAppSettings() async {
        guard settingsSaveTask == nil else { return }
        let revision = settingsRevision
        guard let client, let next = try? await client.appSettings() else { return }
        let port = try? await client.mixedProxyPort()
        guard revision == settingsRevision else { return }
        if appSettings != next { appSettings = next }
        if let port, proxyPort != port { proxyPort = port }
    }

    // MARK: Whitelist

    func setWhitelistEnabled(_ enabled: Bool) {
        attempt { try await $0.setWhitelistEnabled(enabled) }
    }

    // MARK: Visibility

    func setMenuVisible(_ visible: Bool) {
        guard menuVisible != visible else { return }
        menuVisible = visible
        updateTrafficActiveState()
        if visible {
            logger.notice("menu panel shown")
            groupsDirty = true
            if exitIpDirty {
                exitIpDirty = false
                refreshExitIp()
            } else if exitIpFetchedAt.map({ Date().timeIntervalSince($0) > 60 }) ?? true {
                refreshExitIp(force: true)
            }
            scheduleRefresh()
        }
        updateTrafficTimer()
    }

    func setWindowVisible(_ visible: Bool) {
        guard windowVisible != visible else { return }
        windowVisible = visible
        updateMonitorActiveState()
        guard visible else { return }
        exitIpDirty = false
        scheduleRefresh()
    }

    private func handleNetworkChange(_ client: CoreClient) {
        if let service = NetworkServiceProbe.primary() {
            logger.notice("network change on \(service.interfaceName, privacy: .public)")
        }
        updatePrimarySystemDNS()
        invalidateExitIp()
        if menuVisible {
            refreshExitIp()
        } else if !windowVisible {
            exitIpDirty = true
        }
        Task { try? await client.networkChanged() }
    }

    private func updatePrimarySystemDNS() {
        guard let client else {
            systemDNSAutoSwitch.deactivate()
            return
        }
        let running = isRunning
        let usesTun = status?.routeMode == .tun
        systemDNSAutoSwitch.refresh(running: running, usesTun: usesTun) {
            let options = try await client.engineOptions()
            return options.autoSetSystemDns
        }
    }

    func engineOptionsDidChange() {
        statusEpoch &+= 1
        statusDirty = true
        scheduleRefresh()
        updatePrimarySystemDNS()
    }

    private func observeWorkspace() {
        guard workspaceObservers.isEmpty else { return }
        let center = NSWorkspace.shared.notificationCenter
        workspaceObservers.append(center.addObserver(forName: NSWorkspace.willSleepNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.network.suspend() }
        })
        workspaceObservers.append(center.addObserver(forName: NSWorkspace.didWakeNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in
                self?.network.resume()
            }
        })
    }

    private func updateMonitorActiveState() {
        guard let client else { return }
        let active = windowVisible
        guard monitorActiveState != active else { return }
        monitorActiveState = active
        let previous = monitorActiveTask
        monitorActiveTask = Task { [weak self] in
            await previous?.value
            guard let self, self.monitorActiveState == active else { return }
            try? await client.setMonitorActive(active)
        }
    }

    private func updateTrafficActiveState() {
        guard let client else { return }
        let active = isRunning && (showsMenuBarSpeed || menuVisible)
        guard trafficActiveState != active else { return }
        trafficActiveState = active
        let previous = trafficActiveTask
        trafficActiveTask = Task { [weak self] in
            await previous?.value
            guard let self, self.trafficActiveState == active else { return }
            try? await client.setTrafficActive(active)
        }
    }

    // MARK: Refresh

    private enum RefreshKind {
        case status, groups, profiles, whitelist
    }

    private var hasUIConsumer: Bool { windowVisible || menuVisible }

    private func handle(_ change: Change) {
        MainWindow.shared.emit("core-change", String(describing: change))
        switch change {
        case .status:
            statusEpoch &+= 1
            statusDirty = true
        case .profiles:
            profilesEpoch &+= 1
            profilesDirty = true
            groupsEpoch &+= 1
            groupsDirty = true
            statusEpoch &+= 1
            statusDirty = true
        case .providers:
            statusEpoch &+= 1
            statusDirty = true
            groupsEpoch &+= 1
            groupsDirty = true
        case .groups:
            groupsEpoch &+= 1
            groupsDirty = true
        case .whitelist:
            whitelistEpoch &+= 1
            whitelistDirty = true
        case .delayTest:
            scheduleDelayPoll()
            return
        }
        scheduleRefresh()
    }

    func refreshAll() async {
        await refreshAppSettings()
        _ = try? await background { AppPaths.tightenPrivatePermissions() }
        guard client != nil else { return }
        forceFullRefresh = true
        statusEpoch &+= 1
        groupsEpoch &+= 1
        profilesEpoch &+= 1
        whitelistEpoch &+= 1
        statusDirty = true
        groupsDirty = true
        profilesDirty = true
        whitelistDirty = true
        scheduleRefresh()
        await refreshTask?.value
    }

    private func refreshStatusNow() async {
        if !statusDirty {
            statusEpoch &+= 1
            statusDirty = true
        }
        scheduleRefresh()
        await refreshTask?.value
    }

    private func scheduleRefresh() {
        guard refreshTask == nil else { return }
        refreshTask = Task {
            await Task.yield()
            while true {
                let kinds = takeDirty()
                if kinds.isEmpty { break }
                await performRefresh(kinds)
            }
            refreshTask = nil
        }
    }

    private func takeDirty() -> [RefreshKind] {
        var kinds: [RefreshKind] = []
        if statusDirty {
            statusDirty = false
            kinds.append(.status)
        }
        if hasUIConsumer || forceFullRefresh {
            if groupsDirty { groupsDirty = false; kinds.append(.groups) }
            if profilesDirty { profilesDirty = false; kinds.append(.profiles) }
            if whitelistDirty { whitelistDirty = false; kinds.append(.whitelist) }
            forceFullRefresh = false
        }
        return kinds
    }

    private func performRefresh(_ kinds: [RefreshKind]) async {
        for kind in kinds {
            switch kind {
            case .status: await fetchStatus()
            case .groups: await fetchGroups()
            case .profiles: await fetchProfiles()
            case .whitelist: await fetchWhitelist()
            }
        }
    }

    private func fetchStatus() async {
        guard let client else { return }
        let epoch = statusEpoch
        guard let next = try? await client.status() else { return }
        guard epoch == statusEpoch else {
            statusDirty = true
            return
        }
        statusFetchedEpoch = epoch
        statusDirty = false
        let profileChanged = status?.profileId != next.profileId
        let engineChanged = status.map { Self.engineKey($0.engine) != Self.engineKey(next.engine) } ?? true
        let sessionChanged = status.map { $0.sessionGeneration != next.sessionGeneration } ?? true
        let configChanged = status.map { $0.configGeneration != next.configGeneration } ?? true
        let changed = status.map { old in
            Self.engineKey(old.engine) != Self.engineKey(next.engine) || old.mode != next.mode
                || old.currentNode != next.currentNode || old.profileId != next.profileId
                || old.routeMode != next.routeMode
                || old.sessionGeneration != next.sessionGeneration
                || old.configGeneration != next.configGeneration
                || old.networkGeneration != next.networkGeneration
        } ?? true
        if profileChanged {
            groupsEpoch &+= 1
            groupsDirty = true
        }
        if profileChanged || engineChanged || sessionChanged || configChanged {
            measuredDelays.removeAll()
            invalidateDelayTests()
        }
        if status != next { status = next }
        updateTrafficActiveState()
        updateTrafficTimer()
        updatePrimarySystemDNS()
        if changed || proxyPort == nil || lastPortRevision != settingsRevision || lastPortGroupsEpoch != groupsEpoch {
            let revision = settingsRevision
            let groupsAtStart = groupsEpoch
            if let port = try? await client.mixedProxyPort(), epoch == statusEpoch {
                lastPortRevision = revision
                lastPortGroupsEpoch = groupsAtStart
                if proxyPort != port { proxyPort = port }
            }
        }
        if changed {
            invalidateExitIp()
            if hasUIConsumer {
                if !windowVisible { refreshExitIp() }
                if groupsDirty || groupsFetchedEpoch != groupsEpoch {
                    groupsDirty = true
                    scheduleRefresh()
                }
            } else {
                exitIpDirty = true
                groupsDirty = true
            }
        }
    }

    private func withMeasuredDelays(_ source: ProxyGroup) -> ProxyGroup {
        var group = source
        group.nodes = group.nodes.map { source in
            var node = source
            node.delay = measuredDelays[node.name] ?? node.delay
            return node
        }
        return group
    }

    private func fetchWhitelist() async {
        guard let client else { return }
        let epoch = whitelistEpoch
        guard let next = try? await client.whitelist() else { return }
        guard epoch == whitelistEpoch else {
            whitelistDirty = true
            return
        }
        whitelistFetchedEpoch = epoch
        whitelistDirty = false
        if whitelist != next { whitelist = next }
    }

    private func fetchProfiles() async {
        guard let client else { return }
        let epoch = profilesEpoch
        guard let next = try? await client.profiles() else { return }
        guard epoch == profilesEpoch else {
            profilesDirty = true
            return
        }
        profilesFetchedEpoch = epoch
        profilesDirty = false
        if profiles != next { profiles = next }
    }

    private func fetchGroups() async {
        guard let client else { return }
        let epoch = groupsEpoch
        guard let fetched = try? await client.groups() else {
            if epoch == groupsEpoch {
                groupsDirty = false
                if !groups.isEmpty {
                    delayIndexValid = false
                    groups = []
                }
            } else {
                groupsDirty = true
            }
            return
        }
        guard epoch == groupsEpoch else {
            groupsDirty = true
            return
        }
        groupsFetchedEpoch = epoch
        groupsDirty = false
        delayIndexValid = false
        let next = fetched.map(withMeasuredDelays)
        if groups != next { groups = next }
    }

    private func refreshExitIp(force: Bool = false) {
        guard let client else { return }
        let epoch = routeEpoch
        if exitIpTask != nil, exitIpEpoch == epoch { return }
        if !force, exitIpFetchedEpoch == epoch, exitIpFetchedAt != nil, exitIp != nil { return }
        _ = startExitIpFetch(client: client, epoch: epoch)
    }

    private func invalidateExitIp() {
        routeEpoch &+= 1
        exitIpTask?.cancel()
        exitIpTask = nil
        exitIpFetchedAt = nil
        if exitIp != nil { exitIp = nil }
    }

    private func startExitIpFetch(client: CoreClient, epoch: UInt64) -> Task<Result<ExitIp, Error>, Never> {
        if let exitIpTask, exitIpEpoch == epoch { return exitIpTask }
        exitIpTask?.cancel()
        if exitIp != nil { exitIp = nil }
        let task: Task<Result<ExitIp, Error>, Never> = Task {
            do {
                let ip = try await client.exitIp()
                guard !Task.isCancelled, epoch == routeEpoch else {
                    if exitIpEpoch == epoch { exitIpTask = nil }
                    return .failure(CancellationError())
                }
                exitIp = ip
                exitIpFetchedAt = Date()
                exitIpFetchedEpoch = epoch
                if exitIpEpoch == epoch { exitIpTask = nil }
                return .success(ip)
            } catch {
                if exitIpEpoch == epoch { exitIpTask = nil }
                return .failure(error)
            }
        }
        exitIpTask = task
        exitIpEpoch = epoch
        return task
    }

    func pageStatus() async throws -> Status {
        let client = try await coreClient()
        if !statusDirty, let status, statusFetchedEpoch == statusEpoch { return status }
        statusDirty = true
        scheduleRefresh()
        await refreshTask?.value
        if !statusDirty, let status, statusFetchedEpoch == statusEpoch { return status }
        return try await client.status()
    }

    func pageGroups() async throws -> [ProxyGroup] {
        let client = try await coreClient()
        if !groupsDirty, groupsFetchedEpoch == groupsEpoch { return groups }
        groupsDirty = true
        scheduleRefresh()
        await refreshTask?.value
        if !groupsDirty, groupsFetchedEpoch == groupsEpoch { return groups }
        return try await client.groups().map(withMeasuredDelays)
    }

    func pageProfiles() async throws -> [Profile] {
        let client = try await coreClient()
        if !profilesDirty, profilesFetchedEpoch == profilesEpoch { return profiles }
        profilesDirty = true
        scheduleRefresh()
        await refreshTask?.value
        if !profilesDirty, profilesFetchedEpoch == profilesEpoch { return profiles }
        return try await client.profiles()
    }

    func pageWhitelist() async throws -> WhitelistState {
        let client = try await coreClient()
        if !whitelistDirty, whitelistFetchedEpoch == whitelistEpoch, let whitelist { return whitelist }
        whitelistDirty = true
        scheduleRefresh()
        await refreshTask?.value
        if !whitelistDirty, whitelistFetchedEpoch == whitelistEpoch, let whitelist { return whitelist }
        return try await client.whitelist()
    }

    func pageExitIp() async throws -> ExitIp {
        let client = try await coreClient()
        var lastError: Error?
        for _ in 0..<2 {
            let epoch = routeEpoch
            let task = startExitIpFetch(client: client, epoch: epoch)
            let result = await task.value
            switch result {
            case .success(let ip):
                if epoch == routeEpoch { return ip }
                lastError = CancellationError()
            case .failure(let error):
                if epoch == routeEpoch { throw error }
                lastError = error
            }
        }
        if let lastError { throw lastError }
        throw CancellationError()
    }

    private func updateTrafficTimer() {
        let wanted = isRunning && (showsMenuBarSpeed || menuVisible)
        publishTraffic()
        if wanted == (trafficTimer != nil) { return }
        trafficGeneration += 1
        trafficTimer?.invalidate()
        trafficTimer = nil
        guard wanted else {
            traffic = nil
            return
        }
        trafficTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: true) { _ in
            Task { @MainActor in await AppModel.shared.pollTraffic() }
        }
    }

    private func pollTraffic() async {
        guard let client, trafficTimer != nil, !trafficPollInFlight else { return }
        let generation = trafficGeneration
        trafficPollInFlight = true
        defer { trafficPollInFlight = false }
        let next = try? await client.traffic()
        guard trafficTimer != nil, generation == trafficGeneration else { return }
        traffic = next
        publishTraffic()
    }

    private func publishTraffic() {
        let speed = isRunning && menuVisible ? traffic : nil
        if menuTraffic.speed != speed { menuTraffic.speed = speed }
        let icon = MenuBarIcon.image(speed: isRunning && showsMenuBarSpeed ? traffic : nil)
        if menuTraffic.icon !== icon { menuTraffic.icon = icon }
    }

    private static func engineKey(_ state: EngineState) -> Int {
        switch state {
        case .stopped: return 0
        case .starting: return 1
        case .running: return 2
        case .failed: return 3
        }
    }

    /// The core wipes its data at the next start, so the app restarts straight away.
    func clearData() async throws {
        let client = try await coreClient()
        try await client.clearData()
        try? LaunchAtLogin.set(false)
        if let domain = Bundle.main.bundleIdentifier { UserDefaults.standard.removePersistentDomain(forName: domain) }
        AppLanguage.relaunch()
    }

    // MARK: Helpers

    /// Engine and route changes: the connect controls stay disabled until the status has been re-read.
    @discardableResult
    private func command(_ body: @escaping @MainActor (CoreClient) async throws -> Void) -> Task<Void, Never>? {
        guard let client else { return nil }
        busyCount += 1
        if !busy { busy = true }
        return Task {
            do { try await body(client) } catch { notice = describe(error) }
            await refreshStatusNow()
            busyCount -= 1
            let next = busyCount > 0
            if busy != next { busy = next }
        }
    }

    /// `command` for the page: the menu's controls are held the same way, and the error is thrown instead of shown.
    func engineCommand(_ body: @MainActor (CoreClient) async throws -> Void) async throws {
        let client = try await coreClient()
        busyCount += 1
        if !busy { busy = true }
        var failure: Error?
        do { try await body(client) } catch { failure = error }
        await refreshStatusNow()
        busyCount -= 1
        let next = busyCount > 0
        if busy != next { busy = next }
        if let failure { throw failure }
    }

    private func attempt(_ body: @escaping @MainActor (CoreClient) async throws -> Void) {
        guard let client else { return }
        Task {
            do { try await body(client) } catch { notice = describe(error) }
        }
    }
}

struct MessageError: Error {
    let message: String
    init(_ message: String) { self.message = message }
}

/// Core errors are enums whose single payload is the user-facing message, whatever the case is called.
func describe(_ error: Error) -> String {
    if let message = Mirror(reflecting: error).children.first?.value as? String { return message }
    return error.localizedDescription
}

func activateApp() {
    if #available(macOS 14, *) {
        NSApp.activate()
    } else {
        NSApp.activate(ignoringOtherApps: true)
    }
}
