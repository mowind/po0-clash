package io.github.yuuukicreation.po0clash.vpn

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.IpPrefix
import android.net.ProxyInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.system.Os
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import io.github.yuuukicreation.po0clash.AccessMode
import io.github.yuuukicreation.po0clash.Engine
import io.github.yuuukicreation.po0clash.accessMode
import io.github.yuuukicreation.po0clash.MainActivity
import io.github.yuuukicreation.po0clash.R
import io.github.yuuukicreation.po0clash.core.EngineState
import io.github.yuuukicreation.po0clash.core.Status
import io.github.yuuukicreation.po0clash.engine
import io.github.yuuukicreation.po0clash.selected
import io.github.yuuukicreation.po0clash.userMessage
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.launch
import java.net.InetAddress

class Po0VpnService : VpnService() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    @Volatile
    private var token = 0L

    @Volatile
    private var foreground = false

    @Volatile
    private var shownNotificationKey: String? = null

    private lateinit var notifications: NotificationManager

    override fun onCreate() {
        super.onCreate()
        token = ownership.claim()
        notifications = getSystemService(NotificationManager::class.java)
        notifications.createNotificationChannels(
            listOf(
                NotificationChannel(CHANNEL_ID, getString(R.string.notification_channel), NotificationManager.IMPORTANCE_LOW),
                NotificationChannel(
                    ALERT_CHANNEL_ID,
                    getString(R.string.notification_channel_alerts),
                    NotificationManager.IMPORTANCE_DEFAULT,
                ),
            ),
        )
        val engine = engine ?: return
        scope.launch {
            combine(
                engine.status,
                engine.appSettings.map { it.notificationStopButton }.distinctUntilChanged(),
                engine.vpnActive,
            ) { status, _, _ -> status }.collectLatest { status ->
                if (foreground) notifyIfChanged(status)
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val token = token
        if (!ownership.isOwner(token)) return START_NOT_STICKY
        val reconcile = intent?.action == ACTION_RECONCILE
        val generation = ownership.recordStart(token, startId, reconcile) ?: return START_NOT_STICKY
        val engine = engine
        val restart = intent == null
        if (engine == null) {
            processScope.launch(processWorker) {
                if (ownership.isOwner(token) && ownership.generation(token) == generation) {
                    stopSelf(startId)
                }
            }
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_STOP || (restart && !engine.core.wasConnected())) {
            Log.i(TAG, "stop requested ($startId)")
            processScope.launch(processWorker) {
                stopConnection(engine, token, generation, startId, restart)
            }
            return START_NOT_STICKY
        }
        val fromApp = intent?.getBooleanExtra(EXTRA_FROM_APP, false) == true
        Log.i(TAG, "connect requested ($startId, action=${intent?.action}, fromApp=$fromApp)")
        val ownsStart = ownership.withOwner(token) {
            if (!reconcile) engine.vpnActive.value = true
            engine.vpnError.value = null
        }
        if (!ownsStart) return START_NOT_STICKY
        try {
            val content = notificationContent(engine.status.value)
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                notification(content),
                if (Build.VERSION.SDK_INT >= 34) ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE else 0,
            )
            shownNotificationKey = notificationKey(content)
            foreground = true
        } catch (e: Exception) {
            val message = e.userMessage()
            processScope.launch(processWorker) { fail(engine, token, generation, startId, message, fromApp) }
            return START_NOT_STICKY
        }
        if (reconcile) {
            var active = true
            if (!ownership.withOwner(token) { active = engine.vpnActive.value }) return START_NOT_STICKY
            if (!active) {
                processScope.launch(processWorker) {
                    var stopForReconcile = false
                    ownership.withOwner(token) {
                        if (ownership.generation(token) == generation) stopForReconcile = !engine.vpnActive.value
                    }
                    if (stopForReconcile && ownership.isOwner(token) && ownership.generation(token) == generation) {
                        stopSelf(startId)
                    }
                }
                return START_NOT_STICKY
            }
        }
        processScope.launch(processWorker) {
            var currentStart = false
            ownership.withOwner(token) {
                if (ownership.generation(token) == generation) {
                    if (!reconcile) {
                        engine.vpnActive.value = true
                        engine.vpnError.value = null
                    }
                    currentStart = true
                }
            }
            if (!currentStart) return@launch
            if (reconcile) {
                var stopForReconcile = false
                ownership.withOwner(token) {
                    if (ownership.generation(token) == generation) stopForReconcile = !engine.vpnActive.value
                }
                if (stopForReconcile) {
                    if (ownership.isOwner(token) && ownership.generation(token) == generation) stopSelf(startId)
                    return@launch
                }
                if (ownership.generation(token) != generation) return@launch
            }
            try {
                if (!reconcile && !restart) {
                    if (ownership.generation(token) != generation) return@launch
                    engine.core.requestConnection()
                    if (ownership.generation(token) != generation) return@launch
                }
                if (ownership.generation(token) != generation) return@launch
                if (!engine.core.wasConnected()) return@launch
                if (ownership.generation(token) != generation) return@launch
                RestoreReceiver.arm(applicationContext)
                if (ownership.generation(token) != generation) return@launch
                connect(engine, token, generation, startId, fromApp)
            } catch (e: Exception) {
                fail(engine, token, generation, startId, e.userMessage(), fromApp)
            }
        }
        return START_STICKY
    }

    private fun connect(engine: Engine, token: Long, generation: Int, requestStartId: Int, fromApp: Boolean) {
        if (ownership.generation(token) != generation) return
        val stale = ownership.hasStaleResources(token)
        if (!ownership.claimResources(token)) return
        if (stale) {
            pause(engine, token)
            if (ownership.generation(token) != generation) return
            runCatching { RestoreReceiver.disarm(applicationContext) }
            if (ownership.generation(token) != generation) return
        }
        synchronized(engine.vpnOptionsLock) { connectLocked(engine, token, generation, requestStartId, fromApp) }
    }

    private fun connectLocked(engine: Engine, token: Long, generation: Int, requestStartId: Int, fromApp: Boolean) {
        if (ownership.generation(token) != generation) return
        when (vpnAction(engine.vpnActive.value, engine.onExcludedWifi, ownership.hasTun(token))) {
            VpnAction.NONE -> return
            VpnAction.PAUSE -> {
                pause(engine, token)
                if (ownership.isOwner(token)) notifyIfChanged(engine.status.value)
                return
            }
            VpnAction.START -> Unit
        }
        pause(engine, token)
        if (ownership.generation(token) != generation) return
        val pfd = try {
            builder().establish()
        } catch (e: Exception) {
            if (ownership.isOwner(token)) {
                runCatching { releaseTun(token) }
                if (ownership.generation(token) == generation) runCatching { disconnect(engine, token) }
                ownership.clearResources(token)
            }
            return fail(engine, token, generation, requestStartId, e.userMessage(), fromApp)
        } ?: run {
            if (ownership.isOwner(token)) {
                runCatching { releaseTun(token) }
                if (ownership.generation(token) == generation) runCatching { disconnect(engine, token) }
                ownership.clearResources(token)
            }
            return fail(engine, token, generation, requestStartId, getString(R.string.error_vpn_permission), fromApp)
        }
        if (ownership.generation(token) != generation) {
            pfd.close()
            return
        }
        val fd = pfd.detachFd()
        if (ownership.generation(token) != generation) {
            ParcelFileDescriptor.adoptFd(fd).close()
            return
        }
        if (!ownership.setTunFd(token, fd)) {
            ParcelFileDescriptor.adoptFd(fd).close()
            return
        }
        try {
            if (!ownership.isOwner(token)) return
            engine.core.start(fd)
            if (ownership.generation(token) != generation) {
                if (ownership.isOwner(token)) {
                    runCatching { pause(engine, token) }
                    ownership.clearResources(token)
                }
                return
            }
            if (!ownership.isOwner(token) || ownership.generation(token) != generation) return
            Log.i(TAG, "connected ($generation, fd $fd)")
            notificationManager().cancel(FAILURE_ID)
            if (ownership.isOwner(token) && ownership.generation(token) == generation) {
                RestoreReceiver.arm(applicationContext)
            }
        } catch (e: Exception) {
            if (ownership.isOwner(token)) {
                runCatching { releaseTun(token) }
                if (ownership.generation(token) == generation) runCatching { disconnect(engine, token) }
                ownership.clearResources(token)
            }
            fail(engine, token, generation, requestStartId, e.userMessage(), fromApp)
        }
    }

    private fun disconnect(engine: Engine, token: Long) {
        if (!ownership.isOwner(token)) return
        try {
            engine.core.stop()
        } finally {
            if (ownership.isOwner(token)) {
                runCatching { releaseTun(token) }
                runCatching { engine.updateTile() }
            }
        }
    }

    private fun pause(engine: Engine, token: Long) {
        if (!ownership.isOwner(token)) return
        try {
            engine.core.pause()
        } finally {
            if (ownership.isOwner(token)) {
                runCatching { releaseTun(token) }
                runCatching { engine.updateTile() }
            }
        }
    }

    private fun releaseTun(token: Long) {
        val fd = ownership.releaseTun(token)
        if (fd >= 0) closeTun(fd)
    }

    // Starts without the app on screen (always-on VPN, the tile, a restart) report their failure as a notification.
    private fun fail(engine: Engine, token: Long, startId: Int, requestStartId: Int, message: String, fromApp: Boolean) {
        failVpnStart(
            state = ownership,
            token = token,
            startId = startId,
            apply = {
                Log.w(TAG, "connect failed ($startId): $message")
                engine.vpnError.value = message
                engine.vpnActive.value = false
                engine.updateTile()
            },
            disarm = { RestoreReceiver.disarm(applicationContext) },
            stopSelf = {
                if (ownership.isOwner(token) && ownership.generation(token) == startId) {
                    foreground = false
                    shownNotificationKey = null
                    runCatching { ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE) }
                    if (!fromApp) runCatching { notificationManager().notify(FAILURE_ID, failureNotification(message)) }
                    stopSelf(requestStartId)
                }
            },
        )
    }

    private fun stopConnection(engine: Engine, token: Long, generation: Int, requestStartId: Int, restart: Boolean) {
        if (ownership.generation(token) != generation) return
        var started = false
        ownership.withOwner(token) {
            if (ownership.generation(token) != generation) return@withOwner
            if (!ownership.claimResources(token)) return@withOwner
            started = true
            engine.vpnActive.value = false
        }
        if (!started) return
        try {
            if (!restart && ownership.isOwner(token) && ownership.generation(token) == generation) {
                runCatching { RestoreReceiver.disarm(applicationContext) }
            }
            if (ownership.generation(token) != generation) {
                if (ownership.isOwner(token)) {
                    runCatching { pause(engine, token) }
                    ownership.clearResources(token)
                }
                return
            }
            disconnect(engine, token)
        } catch (e: Exception) {
            Log.w(TAG, "stop cleanup failed", e)
        } finally {
            if (ownership.isOwner(token) && ownership.generation(token) == generation) {
                runCatching { releaseTun(token) }
                ownership.clearResources(token)
                stopSelf(requestStartId)
            }
        }
    }

    private fun cleanupDestroyed(engine: Engine?, token: Long) {
        cleanupVpnResources(
            state = ownership,
            token = token,
            pause = {
                if (engine != null) pause(engine, token)
            },
            releaseTun = { releaseTun(token) },
            disarm = { RestoreReceiver.disarm(applicationContext) },
        )
    }

    // mihomo owns the descriptor once it starts and closes it on stop; this closes it only if nobody did.
    private fun closeTun(fd: Int) {
        val target = runCatching { Os.readlink("/proc/self/fd/$fd") }.getOrNull()
        if (target == "/dev/tun") {
            Log.i(TAG, "closing TUN fd $fd left open by the engine")
            runCatching { ParcelFileDescriptor.adoptFd(fd).close() }
        }
    }

    private fun builder(): Builder = Builder().apply {
        setSession(getString(R.string.app_name))
        setMtu(VpnRoutes.MTU)
        addAddress(VpnRoutes.ADDRESS4, VpnRoutes.PREFIX4)
        val settings = checkNotNull(engine).appSettings.value.androidVpn
        if (settings.ipv6) addAddress(VpnRoutes.ADDRESS6, VpnRoutes.PREFIX6)
        addDnsServer(VpnRoutes.DNS)
        if (Build.VERSION.SDK_INT >= 33) {
            addRoute("0.0.0.0", 0)
            VpnRoutes.PO0_APIS.forEach { excludeRoute(IpPrefix(InetAddress.getByName(it), 32)) }
        } else {
            VpnRoutes.ipv4Excluding(VpnRoutes.PO0_APIS).forEach { addRoute(it.address, it.prefix) }
        }
        if (settings.ipv6) addRoute("::", 0)
        val access = engine?.appSettings?.value?.accessControl
        val mode = access?.accessMode ?: AccessMode.OFF
        val others = access?.selected.orEmpty() - packageName
        if (mode == AccessMode.ALLOW) {
            val added = addAvailableApplications(others) { name ->
                try {
                    addAllowedApplication(name)
                    true
                } catch (_: PackageManager.NameNotFoundException) {
                    false
                }
            }
            check(added) { getString(R.string.error_no_allowed_apps) }
        } else {
            addDisallowedApplication(packageName)
            if (mode == AccessMode.DENY) others.forEach { runCatching { addDisallowedApplication(it) } }
        }
        if (settings.allowBypass) allowBypass()
        if (settings.systemProxy && Build.VERSION.SDK_INT >= 29) {
            engine?.let { setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", it.core.mixedProxyPort().toInt())) }
        }
        if (Build.VERSION.SDK_INT >= 29) setMetered(false)
        setConfigureIntent(openAppIntent())
    }

    override fun onRevoke() {
        Log.i(TAG, "revoked")
        val token = token
        val revoke = ownership.beginRevoke(token) ?: return
        engine?.vpnActive?.value = false
        processScope.launch(processWorker) {
            if (!ownership.isOwner(token)) return@launch
            try {
                revokeVpn(
                    state = ownership,
                    token = token,
                    revoke = revoke,
                    disconnect = {
                        val engine = engine
                        if (engine != null) {
                            disconnect(engine, token)
                        } else {
                            releaseTun(token)
                        }
                    },
                    disarm = { RestoreReceiver.disarm(applicationContext) },
                    stopSelf = { stopSelf(revoke.startId) },
                )
            } catch (e: Exception) {
                Log.w(TAG, "revoke cleanup failed", e)
            }
        }
    }

    override fun onDestroy() {
        val token = token
        val engine = engine
        var wasOwner = false
        ownership.withOwner(token) {
            if (ownership.stop(token) != null) {
                if (engine != null) engine.vpnActive.value = false
                wasOwner = true
            }
        }
        foreground = false
        shownNotificationKey = null
        scope.cancel()
        if (wasOwner) {
            runCatching { notificationManager().cancel(NOTIFICATION_ID) }
            processScope.launch(processWorker) { cleanupDestroyed(engine, token) }
        }
        super.onDestroy()
    }

    private fun notificationManager(): NotificationManager = notifications

    private data class NotificationContent(val text: String, val stopButton: Boolean)

    private fun notificationContent(status: Status): NotificationContent {
        val text = if (engine?.onExcludedWifi == true && engine?.vpnActive?.value == true) {
            getString(R.string.vpn_paused_wifi)
        } else when (val state = status.engine) {
            EngineState.Running -> status.currentNode?.let { getString(R.string.notification_running, it) } ?: getString(R.string.state_running)
            EngineState.Starting, EngineState.Stopped -> getString(R.string.state_starting)
            is EngineState.Failed -> state.message
        }
        return NotificationContent(text, engine?.appSettings?.value?.notificationStopButton != false)
    }

    private fun notification(content: NotificationContent): Notification {
        val stop = PendingIntent.getService(
            this, 1, Intent(this, Po0VpnService::class.java).setAction(ACTION_STOP), PendingIntent.FLAG_IMMUTABLE,
        )
        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_po0)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(content.text)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setContentIntent(openAppIntent())
            .apply { if (content.stopButton) addAction(0, getString(R.string.disconnect), stop) }
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun notifyIfChanged(status: Status) {
        val content = notificationContent(status)
        val key = notificationKey(content)
        if (key == shownNotificationKey) return
        shownNotificationKey = key
        notificationManager().notify(NOTIFICATION_ID, notification(content))
    }

    private fun notificationKey(content: NotificationContent): String = "${content.text}|${content.stopButton}"

    private fun failureNotification(message: String): Notification = NotificationCompat.Builder(this, ALERT_CHANNEL_ID)
        .setSmallIcon(R.drawable.ic_stat_po0)
        .setContentTitle(getString(R.string.notification_failed))
        .setContentText(message)
        .setStyle(NotificationCompat.BigTextStyle().bigText(message))
        .setContentIntent(openAppIntent())
        .setAutoCancel(true)
        .build()

    private fun openAppIntent(): PendingIntent = PendingIntent.getActivity(
        this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        private const val TAG = "po0-vpn"
        private const val ACTION_STOP = "io.github.yuuukicreation.po0clash.STOP"
        private const val ACTION_RECONCILE = "io.github.yuuukicreation.po0clash.RECONCILE"
        private const val CHANNEL_ID = "vpn"
        private const val ALERT_CHANNEL_ID = "alerts"
        private const val NOTIFICATION_ID = 1
        private const val FAILURE_ID = 2
        private const val EXTRA_FROM_APP = "from_app"

        private val ownership = VpnLifecycleState()
        private val processScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
        private val processWorker = Dispatchers.IO.limitedParallelism(1)

        fun start(context: Context, fromApp: Boolean = false) {
            val intent = Intent(context, Po0VpnService::class.java).putExtra(EXTRA_FROM_APP, fromApp)
            ContextCompat.startForegroundService(context, intent)
        }

        fun stop(context: Context) {
            runCatching {
                context.startService(Intent(context, Po0VpnService::class.java).setAction(ACTION_STOP))
            }
        }

        fun reconcile(context: Context) {
            runCatching {
                ContextCompat.startForegroundService(context, Intent(context, Po0VpnService::class.java).setAction(ACTION_RECONCILE))
            }
        }
    }
}
