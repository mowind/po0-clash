package io.github.yuuukicreation.po0clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EngineConnectedAtTest {
    @Test
    fun notRunningClearsConnectedAt() {
        assertNull(connectedAtAfter(123L, running = false, sessionChanged = false, now = 500L))
    }

    @Test
    fun firstRunningStatusStartsConnectedAt() {
        assertEquals(500L, connectedAtAfter(null, running = true, sessionChanged = false, now = 500L))
    }

    @Test
    fun runningWithoutSessionChangeKeepsConnectedAt() {
        assertEquals(123L, connectedAtAfter(123L, running = true, sessionChanged = false, now = 500L))
    }

    @Test
    fun newSessionWhileRunningRestartsConnectedAt() {
        assertEquals(500L, connectedAtAfter(123L, running = true, sessionChanged = true, now = 500L))
    }

    @Test
    fun newSessionWhileNotRunningStillClearsConnectedAt() {
        assertNull(connectedAtAfter(123L, running = false, sessionChanged = true, now = 500L))
    }
}

