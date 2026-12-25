package io.github.yuuukicreation.po0clash

import android.app.Activity
import android.app.ActivityManager
import android.app.ApplicationExitInfo
import android.app.Application
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.net.wifi.WifiInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import android.service.quicksettings.TileService
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat
import io.github.yuuukicreation.po0clash.core.AppSettings
import io.github.yuuukicreation.po0clash.core.Change
import io.github.yuuukicreation.po0clash.core.CoreListener
import io.github.yuuukicreation.po0clash.core.CoreOptions
import io.github.yuuukicreation.po0clash.core.EngineState
import io.github.yuuukicreation.po0clash.core.ExitIp
import io.github.yuuukicreation.po0clash.core.ExitKind
import io.github.yuuukicreation.po0clash.core.LastExit
import io.github.yuuukicreation.po0clash.core.LaunchRecovery
import io.github.yuuukicreation.po0clash.core.Platform
import io.github.yuuukicreation.po0clash.core.Po0Core
import io.github.yuuukicreation.po0clash.core.ProxyGroup
import io.github.yuuukicreation.po0clash.vpn.Po0VpnService
import io.github.yuuukicreation.po0clash.vpn.VpnTileService
import io.github.yuuukicreation.po0clash.vpn.shouldPauseForWifi
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.flow
import kotlinx.coroutines.flow.flowOn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

class Engine(private val app: Application) {
    val core = Po0Core(
        CoreOptions(
            dataDir = File(app.filesDir, "core").path,
            platform = Platform.ANDROID,
            mihomoPath = null,
            legacyPrefs = File(app.dataDir, "shared_prefs/FlutterSharedPreferences.xml").takeIf(File::isFile)?.path,
            legacyDatabase = File(app.filesDir, "database.sqlite").takeIf(File::isFile)?.path,
            appVersion = BuildConfig.VERSION_NAME,
        ),
    )

    /** FlClash's launch guard, taken before anything connects; not NORMAL means this run does not connect on its own. */
    val launchCheck = core.launchStarted(lastExit(app))
    private val _launchNotice = MutableStateFlow(launchCheck.takeIf { it.recovery != LaunchRecovery.NORMAL })
    val launchNotice = _launchNotice.asStateFlow()

    @Volatile
    var autoConnectBlocked = launchCheck.recovery != LaunchRecovery.NORMAL
        private set
    private val launchDone = AtomicBoolean(false)
    private val _screenOn = MutableStateFlow(true)
    val screenOn = _screenOn.asStateFlow()
    private val _inForeground = MutableStateFlow(false)
    val inForeground = _inForeground.asStateFlow()
    private val _suspended = MutableStateFlow(false)
    val suspended = _suspended.asStateFlow()
    private val powerLock = Any()
    private var lastMonitorActive: Boolean? = null
    private var lastCoreActive: Boolean? = null
    private var lastCoreSuspended: Boolean? = null
    @Volatile
    private var exitIpStale = false
    private var wifiCallback: WifiCallback? = null

    @Volatile
    private var restoring = false

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val serial = Dispatchers.IO.limitedParallelism(1)
    private val refreshPending = AtomicInteger(0)
    private val refreshSignal = Channel<Unit>(Channel.CONFLATED)
    private val delayLock = Any()
    private val exitLock = Any()
    private var exitJob: Job? = null
    private var networkJob: Job? = null
    private val networkLock = Any()
    private val physical = mutableSetOf<Network>()
    private val physicalValidated = mutableMapOf<Network, Boolean>()
    private val physicalLinks = mutableMapOf<Network, LinkFingerprint>()
    private val physicalTransports = mutableMapOf<Network, NetworkTransport>()
    private var defaultNetwork: Network? = null
    private var defaultValidated = false
    private val networkGate = NetworkChangeGate()

    private val _status = MutableStateFlow(core.status())
    val status = _status.asStateFlow()
    private val _profiles = MutableStateFlow(core.profiles())
    val profiles = _profiles.asStateFlow()
    private val _profileRevision = MutableStateFlow(0)
    val profileRevision = _profileRevision.asStateFlow()
    private val _groups = MutableStateFlow(runCatching { core.groups() }.getOrDefault(emptyList()))
    val groups = _groups.asStateFlow()
    private val _delayGeneration = MutableStateFlow(0L)
    val delayGeneration = _delayGeneration.asStateFlow()
    private val _delayTestRevision = MutableStateFlow(0L)
    val delayTestRevision = _delayTestRevision.asStateFlow()
    private val _whitelist = MutableStateFlow(core.whitelist())
    val whitelist = _whitelist.asStateFlow()
    private val _exitIp = MutableStateFlow<ExitIp?>(null)
    val exitIp = _exitIp.asStateFlow()
    private val _networkRevision = MutableStateFlow(0)
    val networkRevision = _networkRevision.asStateFlow()
    private val _connectedAt = MutableStateFlow<Long?>(null)

    /** [SystemClock.elapsedRealtime] when the engine last reached Running, or null while it is not running. */
    val connectedAt = _connectedAt.asStateFlow()

    val vpnActive = MutableStateFlow(false)
    val vpnError = MutableStateFlow<String?>(null)
    val vpnOptionsLock = Any()
    private val _appSettings = MutableStateFlow(run {
        migrateAndroidSettings(app, core)
        core.appSettings()
    })
    val appSettings = _appSettings.asStateFlow()
    private val appWriter = Dispatchers.IO.limitedParallelism(1)
    private val appSettingsWriteId = AtomicLong()
    private val appSettingsWriteLock = Any()
    private val _ssid = MutableStateFlow<String?>(null)
    private val _wifiPresent = MutableStateFlow(false)

    /** The Wi-Fi the device is on, when location permission lets us read its name. */
    val ssid = _ssid.asStateFlow()
    private var wifi: Network? = null
    val onExcludedWifi: Boolean
        get() = shouldPauseForWifi(_wifiPresent.value, _ssid.value, appSettings.value.excludedSsids)
    private val autoStart = AutoStart(
        state = {
            AutoStartState(
                autoConnect = appSettings.value.autoConnect,
                lastIntent = core.wasConnected(),
                launchBlocked = autoConnectBlocked,
                vpnActive = vpnActive.value,
                hasSelectedProfile = profiles.value.any { it.selected },
                consentRequired = VpnService.prepare(app) != null,
            )
        },
        restore = { restoring = runCatching { Po0VpnService.start(app) }.isSuccess },
        idle = { !restoring && !vpnActive.value },
        settle = { finishLaunch() },
    )

    /** Reads [read] once a second while collected; the engine's monitor refreshes at that pace while the screen is on. */
    fun <T> poll(read: Po0Core.() -> T): Flow<T> = flow {
        while (true) {
            emit(core.read())
            delay(1000)
        }
    }.flowOn(Dispatchers.IO)

    init {
        scope.launch(serial) {
            while (true) {
                refreshSignal.receive()
                drainRefresh()
            }
        }
        core.setListener(object : CoreListener {
            override fun onChange(change: Change) = refresh(change)
        })
        watchForeground()
        watchNetwork()
        watchWifi()
        watchScreen()
        watchLaunch()
        scheduleExitIp(0)
    }

    internal fun restoreConnection(trigger: StartupTrigger) = autoStart.background(trigger)

    /** The launch has finished once the engine comes up or gives up, or once the app decides not to connect. */
    private fun watchLaunch() {
        scope.launch {
            combine(_status, vpnError) { status, error -> status.engine to error }.first { (state, error) ->
                state == EngineState.Running || state is EngineState.Failed || error != null
            }
            autoConnectBlocked = false
            finishLaunch()
        }
    }

    fun finishLaunch() {
        if (launchDone.compareAndSet(false, true)) core.launchFinished()
    }

    /** Whether the app opening may connect by itself; false also settles the launch when nothing else is starting. */
    fun mayAutoConnect(): Boolean = autoStart.foreground()

    fun dismissLaunchNotice() {
        _launchNotice.value = null
    }

    fun refresh(change: Change) {
        val bit = when (change) {
            Change.STATUS -> REFRESH_STATUS
            Change.PROFILES -> REFRESH_PROFILES
            Change.GROUPS -> REFRESH_GROUPS
            Change.WHITELIST -> REFRESH_WHITELIST
            Change.PROVIDERS -> REFRESH_PROVIDERS or REFRESH_GROUPS or REFRESH_STATUS
            Change.DELAY_TEST -> {
                _delayTestRevision.update { it + 1 }
                return
            }
        }
        if (refreshPending.getAndUpdate { it or bit } == 0) refreshSignal.trySend(Unit)
    }

    private fun drainRefresh() {
        while (true) {
            val bits = refreshPending.getAndSet(0)
            if (bits == 0) return
            applyRefresh(bits)
        }
    }

    private fun applyRefresh(bits: Int) {
        var wantGroups = bits and REFRESH_GROUPS != 0
        var resetDelays = bits and REFRESH_PROVIDERS != 0
        if (resetDelays) invalidateDelays()
        if (bits and REFRESH_PROFILES != 0) {
            val next = core.profiles()
            if (next == _profiles.value) {
                _profileRevision.update { it + 1 }
            } else {
                _profiles.value = next
            }
        }
        if (bits and REFRESH_STATUS != 0) {
            val old = _status.value
            val new = core.status()
            _status.value = new
            val sessionChanged = new.sessionGeneration != old.sessionGeneration
            _connectedAt.value = connectedAtAfter(_connectedAt.value, new.engine == EngineState.Running, sessionChanged, SystemClock.elapsedRealtime())
            val configChanged = new.configGeneration != old.configGeneration
            val networkGenerationChanged = new.networkGeneration != old.networkGeneration
            if (configChanged || sessionChanged) {
                if (!resetDelays) {
                    invalidateDelays()
                    resetDelays = true
                }
                wantGroups = true
            }
            if (old.engine != new.engine || old.profileId != new.profileId) wantGroups = true
            if (old.engine != new.engine || old.currentNode != new.currentNode || old.mode != new.mode || old.profileId != new.profileId || old.routeMode != new.routeMode || configChanged || sessionChanged || networkGenerationChanged) {
                scheduleExitIp()
                updateTile()
            }
        }
        if (wantGroups) {
            val previous = _groups.value
            val next = runCatching { core.groups() }.getOrDefault(emptyList())
            if (topologyChanged(previous, next)) {
                if (!resetDelays) {
                    invalidateDelays()
                    resetDelays = true
                }
            }
            _groups.value = if (resetDelays) next.map { group -> group.copy(nodes = group.nodes.map { node -> node.copy(delay = null) }) } else next
        }
        if (bits and REFRESH_WHITELIST != 0) _whitelist.value = core.whitelist()
    }

    fun replaceGroup(group: ProxyGroup) {
        _groups.update { groups -> groups.map { if (it.name == group.name) group else it } }
    }

    fun updateTile() {
        runCatching { TileService.requestListeningState(app, ComponentName(app, VpnTileService::class.java)) }
    }

    fun refreshExitIp() = scheduleExitIp(0)

    /** Shows at once; the core gets only the latest settings when several changes queue up. */
    fun setAppSettings(change: (AppSettings) -> AppSettings, onError: (Exception) -> Unit) {
        val (write, next) = synchronized(appSettingsWriteLock) {
            val next = _appSettings.updateAndGet(change)
            Pair(appSettingsWriteId.incrementAndGet(), next)
        }
        scope.launch(appWriter) {
            if (write != appSettingsWriteId.get()) return@launch
            try {
                core.setAppSettings(next)
            } catch (e: Exception) {
                synchronized(appSettingsWriteLock) {
                    if (write == appSettingsWriteId.get()) _appSettings.value = core.appSettings()
                }
                onError(e)
            }
        }
    }

    fun reloadAppSettings() {
        _appSettings.value = core.appSettings()
    }

    fun setNodeDelay(node: String, delay: UInt) = setNodeDelays(mapOf(node to delay))

    fun setNodeDelays(delays: Map<String, UInt>) {
        if (delays.isEmpty()) return
        _groups.update { groups ->
            if (groups.none { group -> group.nodes.any { it.name in delays } }) return@update groups
            groups.map { group ->
                if (group.nodes.none { it.name in delays }) group
                else group.copy(nodes = group.nodes.map { node -> delays[node.name]?.let { node.copy(delay = it) } ?: node })
            }
        }
    }

    /** Applies a batch's results unless the effective config, session, provider or groups changed since [token] was read. */
    fun applyDelayResults(token: Long, delays: Map<String, UInt>): Boolean {
        if (delays.isEmpty()) return true
        synchronized(delayLock) {
            if (_delayGeneration.value != token) return false
            setNodeDelays(delays)
        }
        return true
    }

    fun invalidateDelays() {
        synchronized(delayLock) {
            _delayGeneration.update { it + 1 }
            _groups.update { groups ->
                if (groups.none { group -> group.nodes.any { it.delay != null } }) return@update groups
                groups.map { group ->
                    if (group.nodes.none { it.delay != null }) group
                    else group.copy(nodes = group.nodes.map { node -> if (node.delay == null) node else node.copy(delay = null) })
                }
            }
        }
    }

    /** Invalidates results captured before a new batch takes ownership of the node busy keys. */
    fun advanceDelayGeneration(): Long = synchronized(delayLock) {
        _delayGeneration.update { it + 1 }
        _delayGeneration.value
    }

    private fun scheduleExitIp(delayMillis: Long = 1000) {
        synchronized(exitLock) {
            exitJob?.cancel()
            exitJob = null
            if (!_inForeground.value || !_screenOn.value || _suspended.value) {
                exitIpStale = true
                return
            }
            exitIpStale = false
            _exitIp.value = null
            exitJob = scope.launch {
                delay(delayMillis)
                repeat(3) { attempt ->
                    val ip = runCatching { core.exitIp() }.getOrNull()
                    ensureActive()
                    _exitIp.value = ip
                    if (ip != null || _status.value.engine != EngineState.Running) return@launch
                    if (attempt < 2) delay(2000)
                }
            }
        }
    }

    // The default-network callback follows our own VPN while it is up, so also
    // track physical networks and their validation to catch route changes
    // between two networks that stay connected.
    private fun watchNetwork() {
        val connectivity = app.getSystemService(ConnectivityManager::class.java)
        val physicalRequest = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()
        connectivity.registerNetworkCallback(
            physicalRequest,
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    val caps = connectivity.getNetworkCapabilities(network) ?: return
                    if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)) return
                    val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    val transport = networkTransportOf(
                        caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
                        caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI),
                        caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR),
                    )
                    val link = connectivity.getLinkProperties(network)?.let(::linkFingerprint)
                    networkStateChanged {
                        physical.add(network)
                        if (network !in physicalValidated) physicalValidated[network] = validated
                        if (network !in physicalTransports) physicalTransports[network] = transport
                        if (link != null && network !in physicalLinks) physicalLinks[network] = link
                    }
                }

                override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                    if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)) return
                    networkStateChanged {
                        physical.add(network)
                        physicalValidated[network] = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                        physicalTransports[network] = networkTransportOf(
                            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET),
                            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI),
                            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR),
                        )
                    }
                }

                override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                    val link = linkFingerprint(linkProperties)
                    networkStateChanged {
                        if (network in physical) physicalLinks[network] = link
                    }
                }

                override fun onLost(network: Network) = networkStateChanged {
                    physical.remove(network)
                    physicalValidated.remove(network)
                    physicalLinks.remove(network)
                    physicalTransports.remove(network)
                }
            },
        )
        connectivity.registerDefaultNetworkCallback(
            object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) {
                    val caps = connectivity.getNetworkCapabilities(network)
                    if (caps?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) != true) return
                    val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    networkStateChanged {
                        if (defaultNetwork != network) {
                            defaultNetwork = network
                            defaultValidated = validated
                        }
                    }
                }

                override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
                    if (!caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)) return
                    networkStateChanged {
                        defaultNetwork = network
                        defaultValidated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                    }
                }

                override fun onLost(network: Network) = networkStateChanged {
                    if (defaultNetwork == network) {
                        defaultNetwork = null
                        defaultValidated = false
                    }
                }
            },
        )
    }

    // Since API 31 a callback sees the SSID only when it asks for location info; before that WifiManager still has it.
    private inner class WifiCallback : ConnectivityManager.NetworkCallback {
        constructor() : super()

        @RequiresApi(31)
        constructor(flags: Int) : super(flags)

        override fun onAvailable(network: Network) {
            if (wifi != network) wifiChanged(null)
            wifi = network
            _wifiPresent.value = true
        }

        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
            wifi = network
            _wifiPresent.value = true
            val info = if (Build.VERSION.SDK_INT >= 31) caps.transportInfo as? WifiInfo else null
            wifiChanged(info?.ssid ?: legacySsid())
        }

        override fun onLost(network: Network) {
            if (wifi == network) {
                wifi = null
                wifiChanged(null)
                _wifiPresent.value = false
            }
        }
    }

    private fun watchWifi() {
        val connectivity = app.getSystemService(ConnectivityManager::class.java)
        scope.launch {
            appSettings.collect { settings ->
                val needed = settings.excludedSsids.isNotEmpty()
                if (needed && wifiCallback == null) {
                    @Suppress("DEPRECATION")
                    val current = connectivity.allNetworks.firstOrNull { network ->
                        connectivity.getNetworkCapabilities(network)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
                    }
                    wifi = current
                    _wifiPresent.value = current != null
                    val info = if (Build.VERSION.SDK_INT >= 31 && current != null) {
                        connectivity.getNetworkCapabilities(current)?.transportInfo as? WifiInfo
                    } else {
                        null
                    }
                    wifiChanged(info?.ssid ?: legacySsid())
                    val request = NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build()
                    val callback = if (Build.VERSION.SDK_INT >= 31) {
                        WifiCallback(ConnectivityManager.NetworkCallback.FLAG_INCLUDE_LOCATION_INFO)
                    } else {
                        WifiCallback()
                    }
                    wifiCallback = callback
                    runCatching { connectivity.registerNetworkCallback(request, callback) }
                } else if (!needed && wifiCallback != null) {
                    wifiCallback?.let { runCatching { connectivity.unregisterNetworkCallback(it) } }
                    wifiCallback = null
                    wifi = null
                    _wifiPresent.value = false
                    wifiChanged(null)
                }
            }
        }
        scope.launch {
            combine(_ssid, _wifiPresent, appSettings, vpnActive) { ssid, present, settings, active ->
                active to shouldPauseForWifi(present, ssid, settings.excludedSsids)
            }
                .distinctUntilChanged()
                .collect { (active, _) -> if (active) Po0VpnService.reconcile(app) }
        }
    }

    fun refreshSsid() {
        val connectivity = app.getSystemService(ConnectivityManager::class.java)
        @Suppress("DEPRECATION")
        val current = wifi ?: connectivity.allNetworks.firstOrNull { network ->
            connectivity.getNetworkCapabilities(network)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        }
        val info = if (Build.VERSION.SDK_INT >= 31 && current != null) {
            connectivity.getNetworkCapabilities(current)?.transportInfo as? WifiInfo
        } else {
            null
        }
        wifiChanged(info?.ssid ?: if (current != null) legacySsid() else null)
    }

    @Suppress("DEPRECATION")
    private fun legacySsid(): String? = app.getSystemService(WifiManager::class.java)?.connectionInfo?.ssid

    private fun wifiChanged(raw: String?) {
        _ssid.value = raw?.removeSurrounding("\"")?.takeUnless { it.isBlank() || it == WifiManager.UNKNOWN_SSID }
    }

    private fun networkStateChanged(edit: () -> Unit) {
        synchronized(networkLock) {
            edit()
            val candidates = physical.map { network ->
                NetworkCandidate(
                    key = network.toString(),
                    validated = physicalValidated[network] == true,
                    transport = physicalTransports[network] ?: NetworkTransport.OTHER,
                    link = physicalLinks[network],
                )
            }
            val current = effectiveNetwork(
                candidates,
                defaultNetwork?.toString()?.takeIf { defaultValidated },
            )
            val generation = networkGate.offer(current) ?: return
            networkJob?.cancel()
            networkJob = scope.launch(serial) {
                delay(1000)
                when (synchronized(networkLock) { networkGate.settle(generation, _suspended.value) }) {
                    NetworkChangeDecision.FIRST -> _networkRevision.update { it + 1 }
                    NetworkChangeDecision.CHANGED -> networkChanged()
                    NetworkChangeDecision.UNCHANGED,
                    NetworkChangeDecision.DEFERRED,
                    NetworkChangeDecision.STALE,
                    -> Unit
                }
            }
        }
    }

    private fun networkChanged() {
        _networkRevision.update { it + 1 }
        scope.launch { core.networkChanged() }
        scheduleExitIp()
    }

    private fun flushNetworkChange() {
        val pending = synchronized(networkLock) { networkGate.takePending(_suspended.value) }
        if (pending) networkChanged()
    }

    private fun watchForeground() {
        app.registerActivityLifecycleCallbacks(object : Application.ActivityLifecycleCallbacks {
            private var started = 0

            override fun onActivityStarted(activity: Activity) {
                started++
                if (!_inForeground.value) {
                    _inForeground.value = true
                    syncPowerState()
                    if (exitIpStale) scheduleExitIp(0)
                }
            }

            override fun onActivityStopped(activity: Activity) {
                started = (started - 1).coerceAtLeast(0)
                if (started == 0 && _inForeground.value) {
                    _inForeground.value = false
                    syncPowerState()
                }
            }

            override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
            override fun onActivityResumed(activity: Activity) {}
            override fun onActivityPaused(activity: Activity) {}
            override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
            override fun onActivityDestroyed(activity: Activity) {}
        })
    }

    private fun watchScreen() {
        val power = app.getSystemService(PowerManager::class.java)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                when (intent.action) {
                    Intent.ACTION_SCREEN_ON -> _screenOn.value = true
                    Intent.ACTION_SCREEN_OFF -> _screenOn.value = false
                    PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED -> _suspended.value = power.isDeviceIdleMode
                }
                syncPowerState()
                flushNetworkChange()
                if (_screenOn.value && _inForeground.value && !_suspended.value && exitIpStale) {
                    scheduleExitIp(0)
                }
            }
        }
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
        }
        ContextCompat.registerReceiver(app, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
        _screenOn.value = power.isInteractive
        _suspended.value = power.isDeviceIdleMode
        syncPowerState()
        flushNetworkChange()
    }

    private fun syncPowerState() {
        scope.launch(serial) {
            val screen = _screenOn.value
            val suspended = _suspended.value
            val monitor = _inForeground.value && screen && !suspended
            synchronized(powerLock) {
                if (lastCoreSuspended != suspended) {
                    lastCoreSuspended = suspended
                    core.setSuspended(suspended)
                }
                if (lastCoreActive != screen) {
                    lastCoreActive = screen
                    core.setWhitelistActive(screen)
                }
                if (lastMonitorActive != monitor) {
                    lastMonitorActive = monitor
                    core.setMonitorActive(monitor)
                }
            }
        }
    }

    private fun topologyChanged(old: List<ProxyGroup>, new: List<ProxyGroup>): Boolean {
        if (old.size != new.size) return true
        for (i in old.indices) {
            val a = old[i]
            val b = new[i]
            if (a.name != b.name || a.nodes.size != b.nodes.size) return true
            for (j in a.nodes.indices) if (a.nodes[j].name != b.nodes[j].name) return true
        }
        return false
    }
}

private const val REFRESH_STATUS = 1
private const val REFRESH_PROFILES = 2
private const val REFRESH_GROUPS = 4
private const val REFRESH_WHITELIST = 8
private const val REFRESH_PROVIDERS = 16

private fun linkFingerprint(props: LinkProperties): LinkFingerprint = LinkFingerprint(
    interfaceName = props.interfaceName,
    addresses = props.linkAddresses
        .map { it.address }
        .filter { !it.isLinkLocalAddress && !it.isLoopbackAddress }
        .mapNotNull { it.hostAddress }
        .toSet(),
)

fun Throwable.userMessage(): String = message?.takeIf(String::isNotBlank) ?: toString()

internal fun connectedAtAfter(previous: Long?, running: Boolean, sessionChanged: Boolean, now: Long): Long? = when {
    !running -> null
    previous == null || sessionChanged -> now
    else -> previous
}

/** How the previous run of the app ended, as the launch guard needs it; Android keeps this from API 30. */
private fun lastExit(context: Context): LastExit? {
    if (Build.VERSION.SDK_INT < 30) return null
    val exit = context.getSystemService(ActivityManager::class.java)
        .getHistoricalProcessExitReasons(context.packageName, 0, 1)
        .firstOrNull() ?: return null
    val kind = when (exit.reason) {
        ApplicationExitInfo.REASON_CRASH,
        ApplicationExitInfo.REASON_CRASH_NATIVE,
        ApplicationExitInfo.REASON_ANR,
        ApplicationExitInfo.REASON_INITIALIZATION_FAILURE,
        -> ExitKind.CRASHED
        ApplicationExitInfo.REASON_EXIT_SELF,
        ApplicationExitInfo.REASON_SIGNALED,
        ApplicationExitInfo.REASON_LOW_MEMORY,
        ApplicationExitInfo.REASON_PERMISSION_CHANGE,
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE,
        ApplicationExitInfo.REASON_USER_REQUESTED,
        ApplicationExitInfo.REASON_USER_STOPPED,
        ApplicationExitInfo.REASON_DEPENDENCY_DIED,
        ApplicationExitInfo.REASON_FREEZER,
        ApplicationExitInfo.REASON_PACKAGE_STATE_CHANGE,
        ApplicationExitInfo.REASON_PACKAGE_UPDATED,
        -> ExitKind.STOPPED
        else -> ExitKind.OTHER
    }
    return LastExit(kind, exit.timestamp)
}
