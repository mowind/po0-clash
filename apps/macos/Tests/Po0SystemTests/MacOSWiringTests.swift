import Foundation
import XCTest

final class MacOSWiringTests: XCTestCase {
    private func source(_ path: String) throws -> String {
        var root = URL(fileURLWithPath: #filePath)
        for _ in 0..<5 { root = root.deletingLastPathComponent() }
        return try String(contentsOf: root.appendingPathComponent(path), encoding: .utf8)
    }

    private func body(_ text: String, after start: String, before end: String) throws -> String {
        let startRange = try XCTUnwrap(text.range(of: start))
        let tail = text[startRange.upperBound...]
        let endIndex = tail.range(of: end)?.lowerBound ?? tail.endIndex
        return String(tail[..<endIndex])
    }

    func testBridgeEngineOptionsSaveNotifiesModel() throws {
        let bridge = try source("apps/macos/Sources/Po0Clash/Bridge.swift")
        let setOptions = try body(bridge, after: "case \"set_engine_options\":", before: "case \"backup_to_file\":")
        let setRange = try XCTUnwrap(setOptions.range(of: "core.setEngineOptions("))
        let notifyRange = try XCTUnwrap(setOptions.range(of: "model.engineOptionsDidChange()"))
        XCTAssertLessThan(setRange.lowerBound, notifyRange.lowerBound)

        let setSettings = try body(bridge, after: "case \"set_app_settings\":", before: "case \"engine_options\":")
        XCTAssertTrue(setSettings.contains("model.storeAppSettings("))
    }

    func testDNSWiringResolvesRenamedServicesByStableID() throws {
        let model = try source("apps/macos/Sources/Po0Clash/AppModel.swift")
        let property = try body(model, after: "private let primarySystemDNS = PrimarySystemDNSController(", before: "private lazy var systemDNSAutoSwitch")
        XCTAssertTrue(property.contains("serviceNameResolver: { NetworkServiceProbe.serviceName(forID: $0) }"))

        let platform = try source("apps/macos/Sources/Po0Clash/Platform.swift")
        let resolver = try body(platform, after: "static func serviceName(forID id: String) -> String?", before: "private static func discoveredServiceIDs")
        XCTAssertTrue(resolver.contains("Setup:/Network/Service/"))
        XCTAssertTrue(resolver.contains("UserDefinedName"))
    }

    func testAppModelDNSRefreshUsesLatestEngineOptions() throws {
        let model = try source("apps/macos/Sources/Po0Clash/AppModel.swift")
        let refresh = try body(model, after: "private func updatePrimarySystemDNS()", before: "func engineOptionsDidChange()")
        XCTAssertTrue(refresh.contains("systemDNSAutoSwitch.refresh(running: running, usesTun: usesTun)"))
        XCTAssertTrue(refresh.contains("let options = try await client.engineOptions()"))
        XCTAssertTrue(refresh.contains("return options.autoSetSystemDns"))

        let engineChanged = try body(model, after: "func engineOptionsDidChange()", before: "private func observeWorkspace()")
        XCTAssertTrue(engineChanged.contains("updatePrimarySystemDNS()"))

        let stored = try body(model, after: "func storeAppSettings(", before: "private func refreshAppSettings()")
        XCTAssertTrue(stored.contains("updatePrimarySystemDNS()"))
        XCTAssertTrue(stored.contains("AppPaths.tightenPrivatePermissions()"))

        let save = try body(model, after: "private func saveAppSettings()", before: "/// macOS reads")
        XCTAssertTrue(save.contains("SettingsSaveDrainer.drain("))
        XCTAssertTrue(save.contains("updatePrimarySystemDNS()"))
        XCTAssertTrue(save.contains("AppPaths.tightenPrivatePermissions()"))
    }
}
