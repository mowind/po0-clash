import Foundation

@MainActor
public final class SystemDNSAutoSwitch {
    public typealias AutoSetSystemDNSReader = () async throws -> Bool
    public typealias ServiceProvider = () -> NetworkServiceRecord?
    public typealias Reconcile = (Bool, NetworkServiceRecord?) -> Void

    private let serviceProvider: ServiceProvider
    private let reconcile: Reconcile
    private var generation: UInt64 = 0
    private var runningTasks = 0

    public init(
        serviceProvider: @escaping ServiceProvider,
        reconcile: @escaping Reconcile
    ) {
        self.serviceProvider = serviceProvider
        self.reconcile = reconcile
    }

    public func refresh(
        running: Bool,
        usesTun: Bool,
        readAutoSetSystemDns: @escaping AutoSetSystemDNSReader
    ) {
        generation &+= 1
        let generation = self.generation
        runningTasks += 1
        Task { [weak self] in
            guard let self else { return }
            defer { self.runningTasks -= 1 }
            guard let autoSet = try? await readAutoSetSystemDns() else { return }
            guard generation == self.generation else { return }
            let active = SystemDNSPlanner.isActive(
                autoSetSystemDns: autoSet,
                running: running,
                usesTun: usesTun
            )
            self.reconcile(active, active ? self.serviceProvider() : nil)
        }
    }

    public func deactivate() {
        generation &+= 1
        reconcile(false, nil)
    }

    public func waitForPendingWork() async {
        while runningTasks > 0 {
            await Task.yield()
        }
    }
}
