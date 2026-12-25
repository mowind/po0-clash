package io.github.yuuukicreation.po0clash.vpn

import io.github.yuuukicreation.po0clash.StartupTrigger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class RestoreReceiverTest {
    @Test
    fun bootBroadcastIsBootTrigger() {
        assertEquals(StartupTrigger.BOOT_COMPLETED, restoreTriggerOf("android.intent.action.BOOT_COMPLETED"))
    }

    @Test
    fun alarmWithoutActionIsScheduledRestore() {
        assertEquals(StartupTrigger.SCHEDULED_RESTORE, restoreTriggerOf(null))
    }

    @Test
    fun unknownActionIsIgnored() {
        assertNull(restoreTriggerOf("io.github.yuuukicreation.po0clash.UNKNOWN"))
    }
}
