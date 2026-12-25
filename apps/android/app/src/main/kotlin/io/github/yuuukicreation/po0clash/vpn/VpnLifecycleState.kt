package io.github.yuuukicreation.po0clash.vpn

internal data class VpnRevoke(
    val startId: Int,
    val epoch: Long,
    val resourceEpoch: Long,
)

internal class VpnLifecycleState {
    private val lock = Any()
    private var nextOwner = 0L
    private var owner = 0L
    private var resourceOwner = 0L
    private var resourceGeneration = 0L
    private var resourcesInvalid = false
    private var revocations = 0L
    private var latestStart = 0
    private var lastStartId = 0
    private var tunFd = -1

    fun claim(): Long = synchronized(lock) {
        owner = ++nextOwner
        latestStart = 0
        lastStartId = 0
        owner
    }

    fun isOwner(token: Long): Boolean = synchronized(lock) { owner == token }

    fun recordStart(token: Long, startId: Int, reconcile: Boolean): Int? = synchronized(lock) {
        if (owner != token) return null
        lastStartId = startId
        if (!reconcile) latestStart = startId
        latestStart
    }

    fun stop(token: Long): Int? = synchronized(lock) {
        if (owner != token) return null
        latestStart = -1
        revocations++
        if (resourceOwner == token) resourcesInvalid = true
        lastStartId
    }

    fun beginRevoke(token: Long): VpnRevoke? = synchronized(lock) {
        if (owner != token) return null
        latestStart = -1
        revocations++
        if (resourceOwner == token) resourcesInvalid = true
        VpnRevoke(lastStartId, revocations, resourceGeneration)
    }

    fun isRevocationCurrent(token: Long, revoke: VpnRevoke): Boolean = synchronized(lock) {
        owner == token && revocations == revoke.epoch
    }

    fun generation(token: Long): Int? = synchronized(lock) { if (owner == token) latestStart else null }

    fun isStopped(token: Long): Boolean = synchronized(lock) { owner == token && latestStart == -1 }

    fun withOwner(token: Long, block: () -> Unit): Boolean = synchronized(lock) {
        if (owner != token) return false
        block()
        true
    }

    fun claimResources(token: Long): Boolean = synchronized(lock) {
        if (owner != token) return false
        val takeover = resourceOwner != token
        resourcesInvalid = if (takeover) tunFd >= 0 else resourcesInvalid
        resourceOwner = token
        resourceGeneration++
        true
    }

    fun hasStaleResources(token: Long): Boolean = synchronized(lock) {
        resourceOwner != 0L && (resourceOwner != token || resourcesInvalid)
    }

    fun hasTun(token: Long): Boolean = synchronized(lock) {
        resourceOwner == token && !resourcesInvalid && tunFd >= 0
    }

    fun setTunFd(token: Long, fd: Int): Boolean = synchronized(lock) {
        if (owner != token || resourceOwner != token || resourcesInvalid) return false
        tunFd = fd
        true
    }

    fun releaseTun(token: Long): Int = synchronized(lock) {
        if (owner != token || resourceOwner != token) return -1
        val fd = tunFd
        tunFd = -1
        resourcesInvalid = false
        fd
    }

    fun clearResources(token: Long, expectedResourceEpoch: Long? = null) {
        synchronized(lock) {
            if (owner != token || resourceOwner != token) return
            if (expectedResourceEpoch != null && resourceGeneration != expectedResourceEpoch) return
            resourceOwner = 0L
            resourcesInvalid = false
        }
    }

    fun claimRevokedResources(token: Long, revoke: VpnRevoke): Boolean = synchronized(lock) {
        if (owner != token || revocations != revoke.epoch) return false
        if (resourceGeneration != revoke.resourceEpoch) return false
        if (resourceOwner != 0L && resourceOwner != token) return false
        resourceOwner = token
        true
    }
}

internal fun cleanupVpnResources(
    state: VpnLifecycleState,
    token: Long,
    pause: () -> Unit,
    releaseTun: () -> Unit,
    disarm: () -> Unit,
) {
    if (!state.isOwner(token)) return
    if (!state.claimResources(token)) return
    try {
        if (!state.isOwner(token)) return
        runCatching { pause() }
        if (!state.isOwner(token)) return
        runCatching { releaseTun() }
        if (!state.isOwner(token)) return
        runCatching { disarm() }
    } finally {
        state.clearResources(token)
    }
}

internal fun revokeVpn(
    state: VpnLifecycleState,
    token: Long,
    revoke: VpnRevoke,
    disconnect: () -> Unit,
    disarm: () -> Unit,
    stopSelf: () -> Unit,
) {
    if (!state.isOwner(token) || !state.isRevocationCurrent(token, revoke)) return
    if (!state.claimRevokedResources(token, revoke)) return
    try {
        if (!state.isOwner(token) || !state.isRevocationCurrent(token, revoke)) return
        runCatching { disarm() }
        if (!state.isOwner(token) || !state.isRevocationCurrent(token, revoke)) return
        if (!state.claimRevokedResources(token, revoke)) return
        try {
            disconnect()
        } finally {
            state.clearResources(token, revoke.resourceEpoch)
        }
    } finally {
        if (state.isOwner(token) && state.isStopped(token)) {
            stopSelf()
        }
    }
}

internal fun failVpnStart(
    state: VpnLifecycleState,
    token: Long,
    startId: Int,
    apply: () -> Unit,
    disarm: () -> Unit,
    stopSelf: () -> Unit,
): Boolean {
    if (!state.isOwner(token) || state.generation(token) != startId) return false
    try {
        runCatching { apply() }
    } finally {
        if (state.isOwner(token) && state.generation(token) == startId) {
            runCatching { disarm() }
            if (state.isOwner(token) && state.generation(token) == startId) {
                runCatching { stopSelf() }
            }
        }
    }
    return true
}
