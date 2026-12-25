package io.github.yuuukicreation.po0clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NetworkSwitchTest {
    private val wifiLink = LinkFingerprint("wlan0", setOf("192.168.1.20"))
    private val cellLink = LinkFingerprint("rmnet0", setOf("10.0.0.8"))

    private fun wifi(validated: Boolean = true, link: LinkFingerprint? = wifiLink) =
        NetworkCandidate("wifi", validated, NetworkTransport.WIFI, link)

    private fun cell(validated: Boolean = true, link: LinkFingerprint? = cellLink) =
        NetworkCandidate("cell", validated, NetworkTransport.CELLULAR, link)

    private fun effective(vararg candidates: NetworkCandidate): EffectiveNetwork =
        effectiveNetwork(candidates.toList(), null)

    @Test
    fun validatedWifiIsChosenOverCellular() {
        assertEquals("wifi", effectiveNetwork(listOf(cell(), wifi()), null).key)
    }

    @Test
    fun backupNetworkValidationChangeKeepsEffectiveNetwork() {
        val withoutCell = effectiveNetwork(listOf(wifi()), null)
        val withValidatedCell = effectiveNetwork(listOf(wifi(), cell()), null)
        val withUnvalidatedCell = effectiveNetwork(listOf(wifi(), cell(validated = false)), null)
        assertEquals(withoutCell, withValidatedCell)
        assertEquals(withoutCell, withUnvalidatedCell)
    }

    @Test
    fun losingWifiFallsBackToValidatedCellular() {
        val before = effectiveNetwork(listOf(wifi(), cell()), null)
        val after = effectiveNetwork(listOf(wifi(validated = false), cell()), null)
        assertNotEquals(before, after)
        assertEquals("cell", after.key)
    }

    @Test
    fun linkFingerprintChangeIsANewEffectiveNetwork() {
        val before = effectiveNetwork(listOf(wifi()), null)
        val after = effectiveNetwork(listOf(wifi(link = LinkFingerprint("wlan0", setOf("192.168.1.21")))), null)
        assertNotEquals(before, after)
    }

    @Test
    fun validDefaultNetworkWinsAmongSameTransport() {
        val other = wifi().copy(key = "wifi-2", link = LinkFingerprint("wlan0", setOf("192.168.1.21")))
        assertEquals("wifi-2", effectiveNetwork(listOf(wifi(), other), "wifi-2").key)
        assertEquals("wifi", effectiveNetwork(listOf(wifi(), other), "wifi").key)
    }

    @Test
    fun unvalidatedDefaultNetworkDoesNotWin() {
        val chosen = effectiveNetwork(listOf(wifi(validated = false), cell()), "wifi")
        assertEquals("cell", chosen.key)
    }

    @Test
    fun noValidatedCandidateHasNoEffectiveNetwork() {
        assertEquals(EffectiveNetwork(), effectiveNetwork(listOf(wifi(validated = false)), null))
    }

    @Test
    fun transportPriorityIsStable() {
        assertEquals(NetworkTransport.ETHERNET, networkTransportOf(true, true, true))
        assertEquals(NetworkTransport.WIFI, networkTransportOf(false, true, true))
        assertEquals(NetworkTransport.CELLULAR, networkTransportOf(false, false, true))
        assertEquals(NetworkTransport.OTHER, networkTransportOf(false, false, false))
        assertEquals("ethernet", effectiveNetwork(listOf(wifi(), cell(), NetworkCandidate("ethernet", true, NetworkTransport.ETHERNET, null)), null).key)
    }

    @Test
    fun outOfOrderDebounceIsStale() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))!!
        assertEquals(NetworkChangeDecision.FIRST, gate.settle(first, suspended = false))
        val superseded = gate.offer(effective(cell()))!!
        val newest = gate.offer(
            effective(wifi().copy(link = LinkFingerprint("wlan0", setOf("192.168.1.21")))),
        )!!

        assertEquals(NetworkChangeDecision.STALE, gate.settle(superseded, suspended = false))
        assertEquals(NetworkChangeDecision.CHANGED, gate.settle(newest, suspended = false))
    }

    @Test
    fun repeatedCandidateDoesNotRearmDebounce() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))!!
        assertEquals(NetworkChangeDecision.FIRST, gate.settle(first, suspended = false))

        assertNull(gate.offer(effective(wifi())))
    }

    @Test
    fun ordinaryScreenOffStillReportsNetworkChange() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))!!
        gate.settle(first, suspended = false)
        val next = gate.offer(effective(cell()))!!

        assertEquals(NetworkChangeDecision.CHANGED, gate.settle(next, suspended = false))
    }

    @Test
    fun deviceIdleDefersChangeUntilWake() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))!!
        gate.settle(first, suspended = false)
        val next = gate.offer(effective(cell()))!!

        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(next, suspended = true))
        assertNull(gate.offer(effective(cell())))
        assertFalse(gate.takePending(suspended = true))
        assertTrue(gate.takePending(suspended = false))
        assertFalse(gate.takePending(suspended = false))
    }

    @Test
    fun deviceIdleKeepsDeferredPathWhenTransientCandidateNeverSettles() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))
        assertEquals(NetworkChangeDecision.FIRST, gate.settle(first!!, suspended = false))
        val deferred = gate.offer(effective(cell()))
        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(deferred!!, suspended = true))

        val transient = gate.offer(effective(wifi().copy(link = LinkFingerprint("wlan0", setOf("192.168.1.21")))))
        val backToDeferred = gate.offer(effective(cell()))
        assertEquals(NetworkChangeDecision.STALE, gate.settle(transient!!, suspended = true))
        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(backToDeferred!!, suspended = true))
        assertFalse(gate.takePending(suspended = true))
        assertTrue(gate.takePending(suspended = false))
        assertFalse(gate.takePending(suspended = false))

        val reportedWifi = gate.offer(effective(wifi()))
        assertEquals(NetworkChangeDecision.CHANGED, gate.settle(reportedWifi!!, suspended = false))
    }

    @Test
    fun returningToReportedPathWhileSuspendedClearsPending() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))
        gate.settle(first!!, suspended = false)
        val deferred = gate.offer(effective(cell()))
        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(deferred!!, suspended = true))
        val back = gate.offer(effective(wifi()))

        assertEquals(NetworkChangeDecision.UNCHANGED, gate.settle(back!!, suspended = true))
        assertFalse(gate.takePending(suspended = false))
    }

    @Test
    fun wakeBeforeReturnToReportedPathSettlesSkipsDeferredChange() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))
        assertEquals(NetworkChangeDecision.FIRST, gate.settle(first!!, suspended = false))
        val deferred = gate.offer(effective(cell()))
        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(deferred!!, suspended = true))
        val back = gate.offer(effective(wifi()))

        assertFalse(gate.takePending(suspended = false))
        assertEquals(NetworkChangeDecision.UNCHANGED, gate.settle(back!!, suspended = false))
        assertFalse(gate.takePending(suspended = false))
    }

    @Test
    fun wakeDuringNewDebounceHoldsDeferredPathForNewestCandidate() {
        val gate = NetworkChangeGate()
        val first = gate.offer(effective(wifi()))
        gate.settle(first!!, suspended = false)
        val deferred = gate.offer(effective(cell()))
        assertEquals(NetworkChangeDecision.DEFERRED, gate.settle(deferred!!, suspended = true))
        val transient = gate.offer(
            effective(wifi().copy(link = LinkFingerprint("wlan0", setOf("192.168.1.21")))),
        )

        assertFalse(gate.takePending(suspended = false))
        assertEquals(NetworkChangeDecision.CHANGED, gate.settle(transient!!, suspended = false))
        assertFalse(gate.takePending(suspended = false))
    }

    @Test
    fun wakeWithoutPendingChangeIsNoop() {
        val gate = NetworkChangeGate()
        assertFalse(gate.takePending(suspended = false))
    }
}
