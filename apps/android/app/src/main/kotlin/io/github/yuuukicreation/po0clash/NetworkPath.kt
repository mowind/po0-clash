package io.github.yuuukicreation.po0clash

internal data class LinkFingerprint(
    val interfaceName: String?,
    val addresses: Set<String>,
)

internal enum class NetworkTransport(val priority: Int) {
    ETHERNET(4),
    WIFI(3),
    CELLULAR(2),
    OTHER(1),
}

internal data class NetworkCandidate(
    val key: String,
    val validated: Boolean,
    val transport: NetworkTransport,
    val link: LinkFingerprint?,
)

internal data class EffectiveNetwork(
    val key: String? = null,
    val transport: NetworkTransport? = null,
    val link: LinkFingerprint? = null,
)

internal fun networkTransportOf(ethernet: Boolean, wifi: Boolean, cellular: Boolean): NetworkTransport = when {
    ethernet -> NetworkTransport.ETHERNET
    wifi -> NetworkTransport.WIFI
    cellular -> NetworkTransport.CELLULAR
    else -> NetworkTransport.OTHER
}

/** The path that actually carries traffic; unused backup networks cannot change it. */
internal fun effectiveNetwork(candidates: Collection<NetworkCandidate>, defaultKey: String?): EffectiveNetwork {
    val usable = candidates.filter { it.validated }
    val chosen = usable.firstOrNull { it.key == defaultKey }
        ?: usable.maxWithOrNull(compareBy<NetworkCandidate> { it.transport.priority }.thenBy { it.key })
        ?: return EffectiveNetwork()
    return EffectiveNetwork(chosen.key, chosen.transport, chosen.link)
}

internal enum class NetworkChangeDecision { FIRST, CHANGED, UNCHANGED, DEFERRED, STALE }

/** Debounces candidate changes and remembers one change that arrived while the device was suspended. */
internal class NetworkChangeGate {
    private var latest: EffectiveNetwork? = null
    private var reported: EffectiveNetwork? = null
    private var pending: EffectiveNetwork? = null
    private var pendingGeneration = 0L
    private var generation = 0L

    fun offer(current: EffectiveNetwork): Long? {
        if (current == latest) return null
        latest = current
        return ++generation
    }

    fun settle(generation: Long, suspended: Boolean): NetworkChangeDecision {
        if (generation != this.generation) return NetworkChangeDecision.STALE
        val previous = reported
        if (previous == null) {
            reported = latest
            pending = null
            pendingGeneration = 0L
            return NetworkChangeDecision.FIRST
        }
        if (previous == latest) {
            pending = null
            pendingGeneration = 0L
            return NetworkChangeDecision.UNCHANGED
        }
        if (suspended) {
            pending = latest
            pendingGeneration = generation
            return NetworkChangeDecision.DEFERRED
        }
        reported = latest
        pending = null
        pendingGeneration = 0L
        return NetworkChangeDecision.CHANGED
    }

    fun takePending(suspended: Boolean): Boolean {
        if (suspended) return false
        val target = pending ?: return false
        if (pendingGeneration != generation) return false
        pending = null
        pendingGeneration = 0L
        if (target == reported) return false
        reported = target
        return true
    }
}
