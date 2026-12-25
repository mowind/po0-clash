package io.github.yuuukicreation.po0clash.vpn

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class VpnLifecycleStateTest {
    @Test
    fun staleOwnerCannotCleanOrMutateResourcesAfterTakeover() {
        val state = VpnLifecycleState()
        val old = state.claim()
        assertTrue(state.claimResources(old))
        assertTrue(state.setTunFd(old, 42))

        val new = state.claim()
        assertFalse(state.isOwner(old))
        assertEquals(-1, state.releaseTun(old))
        assertFalse(state.setTunFd(old, 43))
        state.clearResources(old)
        var pause = 0
        var release = 0
        var disarm = 0
        cleanupVpnResources(
            state = state,
            token = old,
            pause = { pause++ },
            releaseTun = { release++ },
            disarm = { disarm++ },
        )
        assertEquals(0, pause)
        assertEquals(0, release)
        assertEquals(0, disarm)
        assertTrue(state.hasStaleResources(new))
        assertTrue(state.claimResources(new))
        assertEquals(42, state.releaseTun(new))
    }

    @Test
    fun staleRevokeDoesNotStopNewInstance() {
        val state = VpnLifecycleState()
        val old = state.claim()
        state.recordStart(old, 1, false)
        val revoke = state.beginRevoke(old)!!
        val new = state.claim()
        assertEquals(7, state.recordStart(new, 7, false))
        var disconnect = 0
        var disarm = 0
        var stopSelf = 0

        assertNull(state.beginRevoke(old))
        revokeVpn(
            state = state,
            token = old,
            revoke = revoke,
            disconnect = { disconnect++ },
            disarm = { disarm++ },
            stopSelf = { stopSelf++ },
        )

        assertEquals(0, disconnect)
        assertEquals(0, disarm)
        assertEquals(0, stopSelf)
        assertTrue(state.isOwner(new))
        assertEquals(7, state.generation(new))
    }

    @Test
    fun cleanupReleasesResourcesBeforeNewOwnerClaims() {
        val state = VpnLifecycleState()
        val old = state.claim()
        assertTrue(state.claimResources(old))
        assertTrue(state.setTunFd(old, 9))
        val order = mutableListOf<String>()

        cleanupVpnResources(
            state = state,
            token = old,
            pause = { order += "pause" },
            releaseTun = {
                order += "release"
                assertEquals(9, state.releaseTun(old))
            },
            disarm = { order += "disarm" },
        )
        val new = state.claim()

        assertEquals(listOf("pause", "release", "disarm"), order)
        assertFalse(state.hasStaleResources(new))
        assertTrue(state.claimResources(new))
        assertFalse(state.hasTun(new))
    }

    @Test
    fun takeoverDuringCleanupDoesNotBlockClaimAndStopsStaleCleanup() {
        val state = VpnLifecycleState()
        val old = state.claim()
        assertTrue(state.claimResources(old))
        assertTrue(state.setTunFd(old, 33))
        val pauseEntered = CountDownLatch(1)
        val releasePause = CountDownLatch(1)
        val cleanupDone = CountDownLatch(1)
        val order = mutableListOf<String>()
        val cleanupThread = Thread {
            cleanupVpnResources(
                state = state,
                token = old,
                pause = {
                    order += "pause"
                    pauseEntered.countDown()
                    releasePause.await(5, TimeUnit.SECONDS)
                },
                releaseTun = { order += "release" },
                disarm = { order += "disarm" },
            )
            cleanupDone.countDown()
        }.also { it.isDaemon = true }
        cleanupThread.start()
        assertTrue(pauseEntered.await(5, TimeUnit.SECONDS))

        val recorded = AtomicLong(-1)
        val recordThread = Thread {
            recorded.set((state.recordStart(old, 4, false) ?: -1).toLong())
        }.also { it.isDaemon = true }
        recordThread.start()
        recordThread.join(1000)
        assertFalse(recordThread.isAlive)
        assertEquals(4L, recorded.get())

        val claimedToken = AtomicLong()
        val claimed = CountDownLatch(1)
        val claimThread = Thread {
            claimedToken.set(state.claim())
            claimed.countDown()
        }.also { it.isDaemon = true }
        claimThread.start()
        assertTrue(claimed.await(1000, TimeUnit.MILLISECONDS))
        claimThread.join(5000)
        val new = claimedToken.get()
        assertTrue(state.isOwner(new))

        releasePause.countDown()
        assertTrue(cleanupDone.await(5, TimeUnit.SECONDS))
        cleanupThread.join(5000)

        assertEquals(listOf("pause"), order)
        assertTrue(state.hasStaleResources(new))
        assertTrue(state.claimResources(new))
        assertEquals(33, state.releaseTun(new))
        assertFalse(state.hasTun(new))
    }

    @Test
    fun cleanupStillReleasesAndDisarmsAfterPauseThrows() {
        val state = VpnLifecycleState()
        val token = state.claim()
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 11))
        var released = false
        var disarmed = false

        cleanupVpnResources(
            state = state,
            token = token,
            pause = { error("pause failed") },
            releaseTun = {
                assertEquals(11, state.releaseTun(token))
                released = true
            },
            disarm = { disarmed = true },
        )

        assertTrue(released)
        assertTrue(disarmed)
        assertFalse(state.hasTun(token))
        assertFalse(state.hasStaleResources(state.claim()))
    }

    @Test
    fun revokeDisarmsBeforeDisconnectAndStopsSelfAfterFailure() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 5, false)
        val revoke = state.beginRevoke(token)!!
        val order = mutableListOf<String>()

        try {
            revokeVpn(
                state = state,
                token = token,
                revoke = revoke,
                disconnect = {
                    order += "disconnect"
                    error("stop failed")
                },
                disarm = { order += "disarm" },
                stopSelf = { order += "stopSelf" },
            )
            fail("expected disconnect failure")
        } catch (e: IllegalStateException) {
            assertEquals("stop failed", e.message)
        }

        assertEquals(5, revoke.startId)
        assertEquals(listOf("disarm", "disconnect", "stopSelf"), order)
        assertFalse(state.hasStaleResources(state.claim()))
    }

    @Test
    fun staleStartFailureDoesNotRunCallbacks() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 10, false)
        val order = mutableListOf<String>()
        assertFalse(
            failVpnStart(
                state = state,
                token = token,
                startId = 11,
                apply = { order += "apply" },
                disarm = { order += "disarm" },
                stopSelf = { order += "stopSelf" },
            ),
        )
        assertTrue(order.isEmpty())

        val new = state.claim()
        assertFalse(
            failVpnStart(
                state = state,
                token = token,
                startId = 10,
                apply = { order += "apply" },
                disarm = { order += "disarm" },
                stopSelf = { order += "stopSelf" },
            ),
        )
        assertTrue(order.isEmpty())
        assertTrue(state.isOwner(new))
    }

    @Test
    fun currentStartFailureStillDisarmsAndStopsAfterApplyThrows() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 12, false)
        val order = mutableListOf<String>()

        val accepted = failVpnStart(
            state = state,
            token = token,
            startId = 12,
            apply = {
                order += "apply"
                error("apply failed")
            },
            disarm = { order += "disarm" },
            stopSelf = { order += "stopSelf" },
        )

        assertTrue(accepted)
        assertEquals(listOf("apply", "disarm", "stopSelf"), order)
    }

    @Test
    fun newStartDuringRevokeDisarmStillCleansRevokedTun() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 5, false)
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 42))
        val revoke = state.beginRevoke(token)!!
        var disconnect = 0
        var stopSelf = 0
        var recorded: Int? = null
        var released = -1

        revokeVpn(
            state = state,
            token = token,
            revoke = revoke,
            disconnect = {
                disconnect++
                released = state.releaseTun(token)
            },
            disarm = { recorded = state.recordStart(token, 6, false) },
            stopSelf = { stopSelf++ },
        )

        assertEquals(6, recorded)
        assertEquals(6, state.generation(token))
        assertEquals(1, disconnect)
        assertEquals(42, released)
        assertEquals(0, stopSelf)
        assertFalse(state.isStopped(token))
        assertFalse(state.hasStaleResources(token))
        assertTrue(state.claimResources(token))
        assertFalse(state.hasTun(token))
        assertTrue(state.setTunFd(token, 77))
        assertEquals(77, state.releaseTun(token))
    }

    @Test
    fun revokeThenFastReconnectRebuildsInterface() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 5, false)
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 42))
        val revoke = state.beginRevoke(token)!!
        var stopSelf = 0

        revokeVpn(
            state = state,
            token = token,
            revoke = revoke,
            disconnect = { assertEquals(42, state.releaseTun(token)) },
            disarm = {},
            stopSelf = { stopSelf++ },
        )

        assertEquals(1, stopSelf)
        assertTrue(state.isStopped(token))
        assertEquals(6, state.recordStart(token, 6, false))
        assertFalse(state.hasStaleResources(token))
        assertTrue(state.claimResources(token))
        assertFalse(state.hasTun(token))
        assertTrue(state.setTunFd(token, 77))
        assertEquals(77, state.releaseTun(token))
    }

    @Test
    fun newConnectionBeforeRevokeCleanupKeepsNewTun() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 5, false)
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 42))
        val revoke = state.beginRevoke(token)!!

        assertEquals(6, state.recordStart(token, 6, false))
        assertTrue(state.hasStaleResources(token))
        assertTrue(state.claimResources(token))
        assertEquals(42, state.releaseTun(token))
        assertTrue(state.setTunFd(token, 77))
        var disconnect = 0
        var disarm = 0
        var stopSelf = 0

        revokeVpn(
            state = state,
            token = token,
            revoke = revoke,
            disconnect = { disconnect++ },
            disarm = { disarm++ },
            stopSelf = { stopSelf++ },
        )

        assertEquals(0, disarm)
        assertEquals(0, disconnect)
        assertEquals(0, stopSelf)
        assertTrue(state.hasTun(token))
        assertEquals(77, state.releaseTun(token))
    }

    @Test
    fun newConnectionClaimingDuringRevokeDisarmKeepsNewTun() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 5, false)
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 42))
        val revoke = state.beginRevoke(token)!!
        var disconnect = 0
        var stopSelf = 0

        revokeVpn(
            state = state,
            token = token,
            revoke = revoke,
            disconnect = { disconnect++ },
            disarm = {
                assertEquals(6, state.recordStart(token, 6, false))
                assertTrue(state.claimResources(token))
                assertEquals(42, state.releaseTun(token))
                assertTrue(state.setTunFd(token, 77))
            },
            stopSelf = { stopSelf++ },
        )

        assertEquals(0, disconnect)
        assertEquals(0, stopSelf)
        assertFalse(state.hasStaleResources(token))
        assertTrue(state.hasTun(token))
        assertEquals(77, state.releaseTun(token))
    }

    @Test
    fun newStartDuringFailureApplySkipsDisarmAndStopSelf() {
        val state = VpnLifecycleState()
        val token = state.claim()
        state.recordStart(token, 12, false)
        val order = mutableListOf<String>()

        val accepted = failVpnStart(
            state = state,
            token = token,
            startId = 12,
            apply = {
                order += "apply"
                state.recordStart(token, 13, false)
            },
            disarm = { order += "disarm" },
            stopSelf = { order += "stopSelf" },
        )

        assertTrue(accepted)
        assertEquals(listOf("apply"), order)
        assertEquals(13, state.generation(token))
    }

    @Test
    fun healthyConnectionReconcilesWithoutInvalidatingTun() {
        val state = VpnLifecycleState()
        val token = state.claim()
        assertEquals(5, state.recordStart(token, 5, reconcile = false))
        assertTrue(state.claimResources(token))
        assertTrue(state.setTunFd(token, 42))

        assertEquals(5, state.recordStart(token, 6, reconcile = true))
        assertFalse(state.hasStaleResources(token))
        assertTrue(state.claimResources(token))
        assertTrue(state.hasTun(token))
        assertEquals(VpnAction.NONE, vpnAction(wanted = true, excluded = false, running = state.hasTun(token)))
        assertEquals(VpnAction.PAUSE, vpnAction(wanted = true, excluded = true, running = state.hasTun(token)))
        assertEquals(42, state.releaseTun(token))
    }
}
