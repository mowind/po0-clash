package io.github.yuuukicreation.po0clash

internal enum class StartupTrigger { FOREGROUND, BOOT_COMPLETED, SCHEDULED_RESTORE }

internal data class AutoStartState(
    val autoConnect: Boolean,
    val lastIntent: Boolean,
    val launchBlocked: Boolean,
    val vpnActive: Boolean,
    val hasSelectedProfile: Boolean,
    val consentRequired: Boolean,
)

internal fun shouldAutoConnect(source: StartupTrigger, state: AutoStartState): Boolean {
    if (!state.autoConnect || state.launchBlocked || state.vpnActive) return false
    return when (source) {
        StartupTrigger.FOREGROUND -> state.hasSelectedProfile
        StartupTrigger.BOOT_COMPLETED, StartupTrigger.SCHEDULED_RESTORE ->
            state.lastIntent && !state.consentRequired
    }
}

internal class AutoStart(
    private val state: () -> AutoStartState,
    private val restore: () -> Unit,
    private val idle: () -> Boolean,
    private val settle: () -> Unit,
) {
    fun foreground(): Boolean {
        if (shouldAutoConnect(StartupTrigger.FOREGROUND, state())) return true
        settleIfIdle()
        return false
    }

    fun background(trigger: StartupTrigger) {
        if (shouldAutoConnect(trigger, state())) restore() else settleIfIdle()
    }

    private fun settleIfIdle() {
        if (idle()) settle()
    }
}
