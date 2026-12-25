import Foundation

@MainActor
public enum SettingsSaveDrainer {
    public static func drain<Settings>(
        takePending: () -> Settings?,
        save: (Settings) async -> Void,
        afterDrain: () async -> Void,
        hasPending: () -> Bool
    ) async {
        while true {
            while let next = takePending() {
                await save(next)
            }
            await afterDrain()
            guard hasPending() else { return }
        }
    }
}
