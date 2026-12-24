package io.github.yuuukicreation.po0clash.ui

import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class DelayBatchStateTest {
    private val busy = MutableStateFlow(emptySet<String>())
    private val state = DelayBatchState(busy)

    @Test
    fun replacingBatchClearsOldMarkersAndKeepsSharedNodesBusy() {
        val first = Job()
        val second = Job()
        state.begin(first, setOf("node-delay:a", "node-delay:shared", "delay:first"))
        val previous = state.begin(second, setOf("node-delay:shared", "node-delay:b", "delay:second"))
        assertSame(first, previous)
        previous?.cancel()
        assertTrue(first.isCancelled)
        assertEquals(setOf("node-delay:shared", "node-delay:b", "delay:second"), busy.value)
    }

    @Test
    fun replacedBatchCannotApplyResultsOrClearNewMarkers() {
        val first = Job()
        val second = Job()
        state.begin(first, setOf("node-delay:shared", "delay:first"))
        state.begin(second, setOf("node-delay:shared", "node-delay:b", "delay:second"))
        var applied = false
        val stale = state.apply(first, setOf("node-delay:shared")) {
            applied = true
            true
        }
        assertFalse(stale)
        assertFalse(applied)
        state.finish(first)
        assertEquals(setOf("node-delay:shared", "node-delay:b", "delay:second"), busy.value)
    }

    @Test
    fun activeBatchClearsFinishedNodesAndThenAllMarkers() {
        val owner = Job()
        val keys = setOf("node-delay:a", "node-delay:b", "delay:group")
        state.begin(owner, keys)
        assertTrue(state.apply(owner, setOf("node-delay:a")) { true })
        assertEquals(setOf("node-delay:b", "delay:group"), busy.value)
        state.finish(owner)
        assertEquals(emptySet<String>(), busy.value)
    }

    @Test
    fun cancelledBeforeStartBatchLeavesNoMarkersBehind() {
        val first = Job()
        val second = Job()
        state.begin(first, setOf("node-delay:a", "delay:first"))
        val previous = state.begin(second, setOf("node-delay:b", "delay:second"))
        previous?.cancel()
        assertTrue(first.isCancelled)
        state.finish(second)
        assertEquals(emptySet<String>(), busy.value)
    }

    @Test
    fun finishedNodeOfReplacedBatchStaysBusyForNewBatchSharingIt() {
        val first = Job()
        val second = Job()
        val firstKeys = setOf("node-delay:shared", "node-delay:a", "delay:first")
        state.begin(first, firstKeys)
        state.begin(second, setOf("node-delay:shared", "node-delay:b", "delay:second"))
        state.finish(first)
        assertEquals(setOf("node-delay:shared", "node-delay:b", "delay:second"), busy.value)
    }

    @Test
    fun finishedNodeCanBeTakenByAnotherTestWithoutOldFinishClearingIt() {
        val first = Job()
        val firstKeys = setOf("node-delay:shared", "node-delay:a", "delay:first")
        state.begin(first, firstKeys)
        assertTrue(state.apply(first, setOf("node-delay:shared")) { true })
        assertEquals(setOf("node-delay:a", "delay:first"), busy.value)
        assertFalse(state.isBlocked(setOf("node-delay:shared")))

        busy.value = busy.value + "node-delay:shared"
        assertTrue(state.isBlocked(setOf("node-delay:shared", "node-delay:b")))

        state.finish(first)
        assertEquals(setOf("node-delay:shared"), busy.value)
    }

    @Test
    fun singleNodeBusyBlocksBatchUntilItsMarkerClears() {
        busy.value = setOf("node-delay:single")
        assertTrue(state.isBlocked(setOf("node-delay:single", "node-delay:b")))
        assertFalse(state.isBlocked(setOf("node-delay:b")))
        busy.value = emptySet()
        assertFalse(state.isBlocked(setOf("node-delay:single")))
    }
}
