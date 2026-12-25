import Foundation

public enum NetworkPathStatus: Equatable, Sendable {
    case satisfied
    case unsatisfied
    case requiresConnection
}

public struct NetworkPathInterface: Equatable, Hashable, Sendable {
    public enum Kind: String, Hashable, Sendable {
        case wifi
        case wiredEthernet
        case cellular
    }

    public let name: String
    public let kind: Kind

    public init(name: String, kind: Kind) {
        self.name = name
        self.kind = kind
    }

    public var token: String { "\(name):\(kind.rawValue)" }
}

public struct NetworkPathSnapshot: Equatable, Sendable {
    public let status: NetworkPathStatus
    public let interfaces: [NetworkPathInterface]
    public let gateways: [String]
    public let isExpensive: Bool
    public let isConstrained: Bool
    public let supportsIPv4: Bool
    public let supportsIPv6: Bool

    public init(
        status: NetworkPathStatus,
        interfaces: [NetworkPathInterface],
        gateways: [String] = [],
        isExpensive: Bool = false,
        isConstrained: Bool = false,
        supportsIPv4: Bool = true,
        supportsIPv6: Bool = true
    ) {
        self.status = status
        self.interfaces = interfaces.sorted { $0.token < $1.token }
        self.gateways = gateways.sorted()
        self.isExpensive = isExpensive
        self.isConstrained = isConstrained
        self.supportsIPv4 = supportsIPv4
        self.supportsIPv6 = supportsIPv6
    }
}

/// The first path sample is a baseline, not a change. A candidate arms the debounce; only fire() confirms it.
public struct NetworkPathChangeState: Sendable {
    private(set) var baseline: NetworkPathSnapshot?
    private(set) var candidate: NetworkPathSnapshot?
    private var wakePending = false

    public init() {}

    public mutating func observe(_ snapshot: NetworkPathSnapshot) -> Bool {
        guard let baseline else {
            self.baseline = snapshot
            return false
        }
        if snapshot == baseline {
            if wakePending {
                guard candidate != snapshot else { return false }
                candidate = snapshot
                return true
            }
            candidate = nil
            return false
        }
        candidate = snapshot
        return true
    }

    public mutating func suspend() {
        candidate = nil
        wakePending = false
    }

    /// A wake arms the same debounce as a path transition, so the wake sample and a later satisfied path event coalesce.
    @discardableResult
    public mutating func resume(_ snapshot: NetworkPathSnapshot) -> Bool {
        candidate = snapshot
        wakePending = true
        return true
    }

    public mutating func fire() -> NetworkPathSnapshot? {
        guard let candidate else {
            wakePending = false
            return nil
        }
        baseline = candidate
        self.candidate = nil
        wakePending = false
        return candidate.status == .satisfied ? candidate : nil
    }

    public mutating func reset() {
        baseline = nil
        candidate = nil
        wakePending = false
    }

    public mutating func synchronize(to snapshot: NetworkPathSnapshot) {
        baseline = snapshot
        candidate = nil
        wakePending = false
    }
}

public struct NetworkServiceRecord: Equatable, Sendable {
    public let id: String
    public let interfaceName: String
    public let router: String?
    public let userDefinedName: String?

    public init(id: String, interfaceName: String, router: String? = nil, userDefinedName: String? = nil) {
        self.id = id
        self.interfaceName = interfaceName
        self.router = router
        self.userDefinedName = userDefinedName
    }

    public init?(id: String, ipv4State: [String: Any], setup: [String: Any]? = nil) {
        guard let interfaceName = ipv4State["InterfaceName"] as? String, !interfaceName.isEmpty else { return nil }
        let rawName = setup.flatMap { $0["UserDefinedName"] as? String }
        let name = rawName?.trimmingCharacters(in: .whitespacesAndNewlines)
        self.init(
            id: id,
            interfaceName: interfaceName,
            router: ipv4State["Router"] as? String,
            userDefinedName: name.flatMap { $0.isEmpty ? nil : $0 }
        )
    }
}

public enum PhysicalNetworkService {
    private static let virtualPrefixes = ["utun", "lo", "gif", "stf", "awdl", "llw", "anpi", "ipsec", "ppp", "bridge"]

    public static func isVirtualInterface(_ name: String) -> Bool {
        let lower = name.lowercased()
        return virtualPrefixes.contains { lower.hasPrefix($0) }
    }

    public static func preferred(
        inOrder order: [String],
        records: [String: NetworkServiceRecord],
        defaultInterfaces: [String] = []
    ) -> NetworkServiceRecord? {
        let ordered = order.compactMap { records[$0] }.filter { !isVirtualInterface($0.interfaceName) }
        let orderedIDs = Set(ordered.map(\.id))
        let remaining = records.values
            .filter { !orderedIDs.contains($0.id) && !isVirtualInterface($0.interfaceName) }
            .sorted { $0.id < $1.id }
        let candidates = ordered + remaining
        for interface in defaultInterfaces where !isVirtualInterface(interface) {
            if let match = candidates.first(where: { $0.interfaceName == interface }) { return match }
        }
        if let routed = candidates.first(where: { record in
            guard let router = record.router?.trimmingCharacters(in: .whitespacesAndNewlines) else { return false }
            return !router.isEmpty
        }) {
            return routed
        }
        return candidates.first
    }
}

public enum DefaultRouteTable {
    public static func defaultInterfaces(fromNetstat output: String) -> [String] {
        var seen = Set<String>()
        var interfaces: [String] = []
        for line in output.split(whereSeparator: \.isNewline) {
            let fields = line.split(whereSeparator: { $0 == " " || $0 == "\t" }).map(String.init)
            guard fields.count >= 4, fields[0] == "default" else { continue }
            let flags = fields[2]
            let interface = fields[3]
            guard flags.contains("U"), flags.contains("G"), !interface.isEmpty else { continue }
            if seen.insert(interface).inserted { interfaces.append(interface) }
        }
        return interfaces
    }
}
