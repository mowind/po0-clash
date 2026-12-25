import Darwin
import Foundation

public struct SystemDNSPatch: Codable, Equatable, Sendable {
    public let serviceID: String?
    public let service: String
    public let servers: [String]
    public let applied: [String]
    public let restorePending: Bool

    public init(
        serviceID: String? = nil,
        service: String,
        servers: [String],
        applied: [String],
        restorePending: Bool = false
    ) {
        self.serviceID = serviceID
        self.service = service
        self.servers = servers
        self.applied = applied
        self.restorePending = restorePending
    }

    public static func identityKey(serviceID: String?, service: String) -> String {
        if let serviceID, !serviceID.isEmpty { return "id:\(serviceID)" }
        return "name:\(service)"
    }

    public var identityKey: String {
        Self.identityKey(serviceID: serviceID, service: service)
    }

    private enum CodingKeys: String, CodingKey {
        case serviceID
        case service
        case servers
        case applied
        case restorePending
    }

    public init(from decoder: Decoder) throws {
        let container = try decoder.container(keyedBy: CodingKeys.self)
        serviceID = try container.decodeIfPresent(String.self, forKey: .serviceID)
        service = try container.decode(String.self, forKey: .service)
        servers = try container.decode([String].self, forKey: .servers)
        applied = try container.decode([String].self, forKey: .applied)
        restorePending = try container.decodeIfPresent(Bool.self, forKey: .restorePending) ?? false
    }

    public func encode(to encoder: Encoder) throws {
        var container = encoder.container(keyedBy: CodingKeys.self)
        try container.encodeIfPresent(serviceID, forKey: .serviceID)
        try container.encode(service, forKey: .service)
        try container.encode(servers, forKey: .servers)
        try container.encode(applied, forKey: .applied)
        try container.encode(restorePending, forKey: .restorePending)
    }
}

public enum SystemDNSPlanner {
    public static let fallback = "223.5.5.5"

    public static func parseServers(_ output: String) -> [String] {
        output.split(whereSeparator: \.isNewline)
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter(isAddress)
    }

    public static func makePatch(
        serviceID: String? = nil,
        service: String,
        current: [String]
    ) -> SystemDNSPatch? {
        guard !current.contains(fallback) else { return nil }
        return SystemDNSPatch(
            serviceID: serviceID,
            service: service,
            servers: current,
            applied: current + [fallback]
        )
    }

    public static func isActive(autoSetSystemDns: Bool, running: Bool, usesTun: Bool) -> Bool {
        autoSetSystemDns && running && usesTun
    }

    public static func shouldRestore(current: [String], patch: SystemDNSPatch) -> Bool {
        current == patch.applied
    }

    public static func serviceName(for record: NetworkServiceRecord) -> String? {
        guard let raw = record.userDefinedName else { return nil }
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    private static func isAddress(_ text: String) -> Bool {
        text.withCString { pointer in
            var v4 = in_addr()
            if inet_pton(AF_INET, pointer, &v4) == 1 { return true }
            var v6 = in6_addr()
            return inet_pton(AF_INET6, pointer, &v6) == 1
        }
    }
}
