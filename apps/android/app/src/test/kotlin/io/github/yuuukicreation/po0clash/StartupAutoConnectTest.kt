package io.github.yuuukicreation.po0clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class StartupAutoConnectTest {
    private class Host(var state: AutoStartState) {
        var starts = 0
        var settles = 0
        var restoring = false
        val autoStart = AutoStart(
            state = { state },
            restore = {
                starts++
                restoring = true
            },
            idle = { !restoring && !state.vpnActive },
            settle = { settles++ },
        )
    }

    private fun state(
        autoConnect: Boolean = true,
        lastIntent: Boolean = true,
        launchBlocked: Boolean = false,
        vpnActive: Boolean = false,
        hasSelectedProfile: Boolean = true,
        consentRequired: Boolean = false,
    ) = AutoStartState(
        autoConnect = autoConnect,
        lastIntent = lastIntent,
        launchBlocked = launchBlocked,
        vpnActive = vpnActive,
        hasSelectedProfile = hasSelectedProfile,
        consentRequired = consentRequired,
    )

    @Test
    fun autoConnectOffColdStartDoesNotConnectAndSettlesLaunch() {
        val host = Host(state(autoConnect = false, lastIntent = true))

        assertFalse(host.autoStart.foreground())

        assertEquals(0, host.starts)
        assertEquals(1, host.settles)
        assertTrue(host.state.lastIntent)
    }

    @Test
    fun autoConnectOffBootDoesNotConnectAndSettlesLaunch() {
        val host = Host(state(autoConnect = false, lastIntent = true))

        host.autoStart.background(StartupTrigger.BOOT_COMPLETED)

        assertEquals(0, host.starts)
        assertEquals(1, host.settles)
        assertTrue(host.state.lastIntent)
    }

    @Test
    fun autoConnectOffScheduledRestoreDoesNotConnectAndKeepsLastIntent() {
        val host = Host(state(autoConnect = false, lastIntent = true))

        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)

        assertEquals(0, host.starts)
        assertEquals(1, host.settles)
        assertTrue(host.state.lastIntent)
    }

    @Test
    fun backgroundRestoreRequiresLastIntent() {
        for (trigger in listOf(StartupTrigger.BOOT_COMPLETED, StartupTrigger.SCHEDULED_RESTORE)) {
            val host = Host(state(autoConnect = true, lastIntent = false))
            host.autoStart.background(trigger)
            assertEquals(0, host.starts)
            assertEquals(1, host.settles)
        }
    }

    @Test
    fun backgroundRestoreWithoutVpnConsentDoesNotConnect() {
        val host = Host(state(autoConnect = true, lastIntent = true, consentRequired = true))

        host.autoStart.background(StartupTrigger.BOOT_COMPLETED)

        assertEquals(0, host.starts)
        assertEquals(1, host.settles)
    }

    @Test
    fun bootRestoreStartsWhenAutoConnectLastIntentAndConsentAllowIt() {
        val host = Host(state(autoConnect = true, lastIntent = true))

        host.autoStart.background(StartupTrigger.BOOT_COMPLETED)

        assertEquals(1, host.starts)
        assertEquals(0, host.settles)
        assertTrue(host.restoring)
    }

    @Test
    fun scheduledRestoreStartsWhenAutoConnectLastIntentAndConsentAllowIt() {
        val host = Host(state(autoConnect = true, lastIntent = true))

        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)

        assertEquals(1, host.starts)
        assertEquals(0, host.settles)
        assertTrue(host.restoring)
    }

    @Test
    fun foregroundAutoConnectNeedsSelectedProfileAndLeavesStartToCaller() {
        val host = Host(state(autoConnect = true, lastIntent = false, hasSelectedProfile = false))

        assertFalse(host.autoStart.foreground())
        assertEquals(0, host.starts)
        assertEquals(1, host.settles)

        host.state = state(autoConnect = true, lastIntent = false, hasSelectedProfile = true)

        assertTrue(host.autoStart.foreground())
        assertEquals(0, host.starts)
        assertEquals(1, host.settles)
    }

    @Test
    fun foregroundAutoConnectIgnoresLastIntentAndConsent() {
        val host = Host(state(autoConnect = true, lastIntent = false, consentRequired = true))

        assertTrue(host.autoStart.foreground())
        assertEquals(0, host.settles)
    }

    @Test
    fun launchGuardBlocksEverySource() {
        val host = Host(state(launchBlocked = true))

        assertFalse(host.autoStart.foreground())
        host.autoStart.background(StartupTrigger.BOOT_COMPLETED)
        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)

        assertEquals(0, host.starts)
        assertEquals(3, host.settles)
    }

    @Test
    fun activeVpnSkipsWithoutSettling() {
        val host = Host(state(vpnActive = true))

        assertFalse(host.autoStart.foreground())
        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)

        assertEquals(0, host.starts)
        assertEquals(0, host.settles)
    }

    @Test
    fun restoringLaunchSuppressesSettling() {
        val host = Host(state(autoConnect = false))
        host.restoring = true

        assertFalse(host.autoStart.foreground())
        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)

        assertEquals(0, host.starts)
        assertEquals(0, host.settles)
    }

    @Test
    fun coldStartThenAlarmAndBootSequenceWithAutoConnectOffNeverStarts() {
        val host = Host(state(autoConnect = false, lastIntent = true))

        assertFalse(host.autoStart.foreground())
        host.autoStart.background(StartupTrigger.SCHEDULED_RESTORE)
        host.autoStart.background(StartupTrigger.BOOT_COMPLETED)

        assertEquals(0, host.starts)
        assertEquals(3, host.settles)
        assertTrue(host.state.lastIntent)
    }
}
