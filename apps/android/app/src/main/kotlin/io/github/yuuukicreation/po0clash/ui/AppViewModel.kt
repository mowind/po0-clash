package io.github.yuuukicreation.po0clash.ui

import android.app.Application
import android.content.Intent
import android.net.Uri
import android.os.Process
import android.os.SystemClock
import android.provider.OpenableColumns
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import io.github.yuuukicreation.po0clash.R
import io.github.yuuukicreation.po0clash.core.AndroidVpnOptions
import io.github.yuuukicreation.po0clash.core.AppSettings
import io.github.yuuukicreation.po0clash.core.DelayTestState
import io.github.yuuukicreation.po0clash.core.EngineOptions
import io.github.yuuukicreation.po0clash.core.EngineState
import io.github.yuuukicreation.po0clash.core.Node
import io.github.yuuukicreation.po0clash.core.Mode
import io.github.yuuukicreation.po0clash.core.ProfileEdit
import io.github.yuuukicreation.po0clash.core.ProfileKind
import io.github.yuuukicreation.po0clash.core.ProfileOverride
import io.github.yuuukicreation.po0clash.core.ProviderKind
import io.github.yuuukicreation.po0clash.core.Release
import io.github.yuuukicreation.po0clash.core.RestoreScope
import io.github.yuuukicreation.po0clash.core.Script
import io.github.yuuukicreation.po0clash.core.ShareLinkReview
import io.github.yuuukicreation.po0clash.core.ShareNode
import io.github.yuuukicreation.po0clash.engine
import io.github.yuuukicreation.po0clash.userMessage
import io.github.yuuukicreation.po0clash.vpn.Po0VpnService
import java.io.File
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.mapLatest
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.flow.updateAndGet
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class AppViewModel(private val app: Application) : AndroidViewModel(app) {
    val engine = checkNotNull(app.engine)
    private val core = engine.core

    private val _messages = Channel<String>(Channel.BUFFERED)
    val messages = _messages.receiveAsFlow()
    private val _busy = MutableStateFlow(emptySet<String>())
    val busy = _busy.asStateFlow()
    private val _options = MutableStateFlow(core.engineOptions())
    val options = _options.asStateFlow()
    val appSettings = engine.appSettings
    @OptIn(ExperimentalCoroutinesApi::class)
    val profilePreview = combine(engine.profiles, engine.profileRevision) { profiles, _ -> profiles.firstOrNull { it.selected } }
        .mapLatest { profile ->
            profile?.let {
                withContext(Dispatchers.IO) {
                    runCatching {
                        val nodes = runCatching { core.shareNodes(it.id).map { node -> Node(node.name, node.kind, null) } }.getOrDefault(emptyList())
                        val text = if (nodes.isNotEmpty()) core.previewConfig(it.id) else core.profileContent(it.id)
                        parseProfilePreview(it.id, text, nodes)
                    }.getOrNull()
                }
            }
        }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5000), null)

    private val optionWriter = Dispatchers.IO.limitedParallelism(1)
    private val optionWriteId = AtomicLong()
    private val optionWriteLock = Any()
    private val overrideWriter = Dispatchers.IO.limitedParallelism(1)
    private val delayStartLock = Any()
    private val delayBatch = DelayBatchState(_busy)
    private val _scripts = MutableStateFlow(emptyList<Script>())
    val scripts = _scripts.asStateFlow()
    private val _shareNodes = MutableStateFlow(emptyList<ShareNode>())
    val shareNodes = _shareNodes.asStateFlow()
    private val _release = MutableStateFlow<Pair<Release, Boolean>?>(null)
    private val updateRequests = Channel<Unit>(Channel.CONFLATED)
    @Volatile private var updateSucceededAt: Long? = null
    private var announcedRelease: String? = null

    init {
        viewModelScope.launch {
            combine(
                engine.status.map { it.engine == EngineState.Running }.distinctUntilChanged(),
                appSettings.map { it.autoCheckUpdate }.distinctUntilChanged(),
                engine.networkRevision,
                engine.inForeground,
            ) { _, enabled, _, foreground -> enabled && foreground }.collect { shouldCheck ->
                if (shouldCheck) updateRequests.trySend(Unit)
            }
        }
        viewModelScope.launch {
            for (request in updateRequests) {
                delay(1200)
                while (BUSY_UPDATE in _busy.value) delay(200)
                val recent = updateSucceededAt?.let { SystemClock.elapsedRealtime() - it < 6 * 60 * 60 * 1000L } == true
                if (appSettings.value.autoCheckUpdate && engine.inForeground.value && !recent) checkUpdate(userInitiated = false)
            }
        }
    }

    /** A newer release to offer, and whether the automatic check found it. */
    val release = _release.asStateFlow()

    private fun launch(key: String, dispatcher: CoroutineDispatcher = Dispatchers.IO, block: suspend () -> String?) {
        if (key in _busy.value) return
        _busy.update { it + key }
        viewModelScope.launch(dispatcher) {
            try {
                block()?.let { _messages.send(it) }
            } catch (e: Exception) {
                _messages.send(e.userMessage())
            } finally {
                _busy.update { it - key }
            }
        }
    }

    fun disconnect() = Po0VpnService.stop(app)

    fun setMode(mode: Mode) = launch(BUSY_MODE) {
        core.setMode(mode)
        null
    }

    fun selectNode(group: String, node: String) = launch("node:$group") {
        core.selectNode(group, node)
        null
    }

    fun testDelay(group: String) {
        val key = busyDelay(group)
        if (key in _busy.value) return
        val nodes = engine.groups.value.firstOrNull { it.name == group }?.nodes.orEmpty().map { it.name }.distinct()
        if (nodes.isEmpty()) return
        val keys = nodes.map { busyNodeDelay(it) }.toSet() + key
        if (delayBatch.isBlocked(keys)) return
        val token = engine.advanceDelayGeneration()
        val sessionGeneration = engine.status.value.sessionGeneration
        val configGeneration = engine.status.value.configGeneration
        lateinit var job: Job
        job = viewModelScope.launch(Dispatchers.IO, CoroutineStart.LAZY) {
            var id: UInt? = null
            var terminal = false
            try {
                val batch = synchronized(delayStartLock) {
                    if (!job.isActive || engine.delayGeneration.value != token ||
                        engine.status.value.sessionGeneration != sessionGeneration ||
                        engine.status.value.configGeneration != configGeneration
                    ) return@launch
                    core.startDelayTest(nodes)
                }
                id = batch.id
                var cursor = 0u
                var seen = engine.delayTestRevision.value
                while (job.isActive) {
                    val snapshot = core.delayTestStatus(batch.id, cursor)
                    cursor = snapshot.nextCursor
                    if (snapshot.state == DelayTestState.SUPERSEDED) {
                        terminal = true
                        break
                    }
                    if (engine.delayGeneration.value != token ||
                        engine.status.value.sessionGeneration != sessionGeneration ||
                        engine.status.value.configGeneration != configGeneration
                    ) break
                    if (snapshot.results.isNotEmpty()) {
                        val delays = LinkedHashMap<String, UInt>()
                        for (result in snapshot.results) delays[result.name] = result.delay
                        val done = delays.keys.map { busyNodeDelay(it) }.filter { it in keys }.toSet()
                        if (!delayBatch.apply(job, done) { engine.applyDelayResults(token, delays) }) break
                    }
                    if (snapshot.state != DelayTestState.RUNNING) {
                        terminal = true
                        break
                    }
                    if (engine.delayTestRevision.value == seen && engine.delayGeneration.value == token) {
                        combine(engine.delayTestRevision, engine.delayGeneration) { revision, generation ->
                            revision != seen || generation != token
                        }.first { it }
                    }
                    seen = engine.delayTestRevision.value
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _messages.send(e.userMessage())
            } finally {
                if (!terminal) id?.let { runCatching { core.cancelDelayTest(it) } }
                delayBatch.finish(job)
            }
        }
        val previous = delayBatch.begin(job, keys)
        previous?.cancel()
        job.start()
    }

    fun testNodeDelay(node: String) {
        val token = engine.delayGeneration.value
        val sessionGeneration = engine.status.value.sessionGeneration
        val configGeneration = engine.status.value.configGeneration
        launch(busyNodeDelay(node)) {
            val delay = core.testNodeDelay(node)
            if (engine.status.value.sessionGeneration == sessionGeneration && engine.status.value.configGeneration == configGeneration) {
                engine.applyDelayResults(token, mapOf(node to delay))
            }
            null
        }
    }

    /** Applies at once on screen; the core gets only the latest options when several changes queue up. */
    fun setOptions(change: (EngineOptions) -> EngineOptions) {
        val (write, next, invalidateDelays) = synchronized(optionWriteLock) {
            val before = _options.value
            val next = _options.updateAndGet(change)
            Triple(optionWriteId.incrementAndGet(), next, before.testUrl != next.testUrl)
        }
        if (invalidateDelays) engine.invalidateDelays()
        viewModelScope.launch(optionWriter) {
            if (write != optionWriteId.get()) return@launch
            try {
                synchronized(engine.vpnOptionsLock) { core.setEngineOptions(next) }
            } catch (e: Exception) {
                synchronized(optionWriteLock) {
                    if (write == optionWriteId.get()) _options.value = core.engineOptions()
                }
                _messages.send(e.userMessage())
            }
        }
    }

    fun setAppSettings(change: (AppSettings) -> AppSettings) = engine.setAppSettings(change) { _messages.trySend(it.userMessage()) }

    fun updateAndroid(change: (AndroidVpnOptions) -> AndroidVpnOptions) = setAppSettings { it.copy(androidVpn = change(it.androidVpn)) }

    fun toast(message: String) {
        _messages.trySend(message)
    }

    fun exportText(uri: Uri, text: String) = launch("export-text") {
        checkNotNull(app.contentResolver.openOutputStream(uri)).use { it.write(text.encodeToByteArray()) }
        app.getString(R.string.export_done_short)
    }

    fun backupToFile(uri: Uri) = launch(BUSY_BACKUP) {
        val data = core.backup()
        checkNotNull(app.contentResolver.openOutputStream(uri)).use { it.write(data) }
        app.getString(R.string.backup_done)
    }

    fun restoreFromFile(uri: Uri, scope: RestoreScope) = launch(BUSY_BACKUP) {
        val data = checkNotNull(app.contentResolver.openInputStream(uri)).use { it.readBytes() }
        synchronized(engine.vpnOptionsLock) {
            core.restore(data, scope)
            afterRestore()
        }
    }

    fun checkWebdav() = launch(BUSY_WEBDAV) {
        core.checkWebdav(checkNotNull(engine.appSettings.value.webdav) { app.getString(R.string.webdav_missing) })
        app.getString(R.string.webdav_ok)
    }

    fun backupToWebdav() = launch(BUSY_BACKUP) {
        core.backupToWebdav()
        app.getString(R.string.backup_done)
    }

    fun restoreFromWebdav(scope: RestoreScope) = launch(BUSY_BACKUP) {
        synchronized(engine.vpnOptionsLock) {
            core.restoreFromWebdav(scope)
            afterRestore()
        }
    }

    private fun afterRestore(): String {
        engine.reloadAppSettings()
        _options.value = core.engineOptions()
        _scripts.value = core.scripts()
        return app.getString(R.string.restore_done)
    }

    fun updateGeo() = launch(BUSY_GEO) {
        core.updateGeo()
        app.getString(R.string.geo_updated)
    }

    fun updateProvider(kind: ProviderKind, name: String) = launch(busyProvider(name)) {
        core.updateProvider(kind, name)
        null
    }

    fun closeConnection(id: String) = launch("connection:$id") {
        core.closeConnection(id)
        null
    }

    fun closeAllConnections() = launch(BUSY_CONNECTIONS) {
        core.closeAllConnections()
        null
    }

    fun clearRequests() = launch("clear-requests") {
        core.clearRequests()
        null
    }

    fun clearLogs() = launch("clear-logs") {
        core.clearLogs()
        null
    }

    fun addSubscription(url: String, name: String) = launch(BUSY_PROFILES) {
        val profile = core.addSubscription(url.trim())
        if (name.isNotBlank()) core.editProfile(profile.id, ProfileEdit(name.trim(), profile.url, profile.autoUpdate, profile.updateHours))
        null
    }

    fun previewShareLinks(text: String): ShareLinkReview = core.previewShareLinks(text)

    fun importLinks(text: String) = launch(BUSY_PROFILES) {
        val result = core.importLinks(text)
        app.resources.getQuantityString(R.plurals.imported_links, result.added.toInt(), result.added.toInt())
    }

    fun importFile(uri: Uri) = launch(BUSY_PROFILES) {
        val resolver = app.contentResolver
        val name = resolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
            .orEmpty()
        val content = checkNotNull(resolver.openInputStream(uri)).use { it.readBytes().decodeToString() }
        val profile = core.importFile(name, content)
        app.getString(R.string.imported_file, profile.name)
    }

    fun editProfile(id: String, edit: ProfileEdit) = launch(busyProfile(id)) {
        core.editProfile(id, edit)
        null
    }

    fun exportProfile(id: String, uri: Uri) = launch(busyProfile(id)) {
        val content = core.profileContent(id)
        checkNotNull(app.contentResolver.openOutputStream(uri)).use { it.write(content.encodeToByteArray()) }
        app.getString(R.string.profile_exported)
    }

    fun moveProfile(id: String, by: Int) = launch(BUSY_PROFILES) {
        val ids = engine.profiles.value.map { it.id }.toMutableList()
        val from = ids.indexOf(id)
        val to = from + by
        if (from >= 0 && to in ids.indices) {
            ids.add(to, ids.removeAt(from))
            core.reorderProfiles(ids)
        }
        null
    }

    fun updateProfile(id: String) = launch(busyProfile(id)) {
        core.updateProfile(id)
        null
    }

    fun removeProfile(id: String) = launch(busyProfile(id)) {
        core.removeProfile(id)
        null
    }

    fun selectProfile(id: String) = launch(BUSY_PROFILES) {
        core.selectProfile(id)
        null
    }

    suspend fun profileOverride(id: String): ProfileOverride? = withContext(Dispatchers.IO) {
        runCatching { core.profileOverride(id) }.onFailure { _messages.send(it.userMessage()) }.getOrNull()
    }

    /**
     * Saves in order; the core keeps an override only if the profile still renders and mihomo accepts it, so a
     * rejected one hands [revert] the saved override back.
     */
    fun setProfileOverride(id: String, next: ProfileOverride, revert: (ProfileOverride) -> Unit) {
        val key = busyOverride(id)
        _busy.update { it + key }
        viewModelScope.launch(overrideWriter) {
            try {
                core.setProfileOverride(id, next)
            } catch (e: Exception) {
                _messages.send(e.userMessage())
                runCatching { core.profileOverride(id) }.getOrNull()?.let { withContext(Dispatchers.Main) { revert(it) } }
            } finally {
                _busy.update { it - key }
            }
        }
    }

    fun copyProfileParts(id: String, onParts: (groups: String, rules: List<String>) -> Unit) = launch(busyOverride(id)) {
        val parts = core.profileGroupsAndRules(id)
        viewModelScope.launch(Dispatchers.Main) { onParts(parts.groups, parts.rules) }
        null
    }

    fun loadScripts() = launch("scripts") {
        _scripts.value = core.scripts()
        null
    }

    fun saveScript(script: Script, onSaved: (Script) -> Unit = {}) = launch(BUSY_SCRIPT) {
        val saved = core.saveScript(script)
        _scripts.value = core.scripts()
        viewModelScope.launch(Dispatchers.Main) { onSaved(saved) }
        app.getString(R.string.script_saved)
    }

    fun removeScript(id: String) = launch(BUSY_SCRIPT) {
        core.removeScript(id)
        _scripts.value = core.scripts()
        null
    }

    fun loadShareNodes(id: String) = launch(busyProfile(id)) {
        _shareNodes.value = core.shareNodes(id)
        null
    }

    fun renameShareNode(id: String, name: String, newName: String) = launch(busyProfile(id)) {
        core.renameShareNode(id, name, newName)
        _shareNodes.value = core.shareNodes(id)
        null
    }

    fun removeShareNode(id: String, name: String) = launch(busyProfile(id)) {
        core.removeShareNode(id, name)
        _shareNodes.value = core.shareNodes(id)
        null
    }

    fun checkUpdate(userInitiated: Boolean) = launch(BUSY_UPDATE) {
        val release = try {
            core.checkUpdate()
        } catch (e: Exception) {
            if (userInitiated) throw e
            return@launch null
        }
        updateSucceededAt = SystemClock.elapsedRealtime()
        if (!userInitiated && !appSettings.value.autoCheckUpdate) return@launch null
        when {
            release != null -> {
                if (userInitiated || announcedRelease != release.version) {
                    announcedRelease = release.version
                    _release.value = release to !userInitiated
                }
                null
            }
            userInitiated -> app.getString(R.string.up_to_date)
            else -> null
        }
    }

    fun dismissRelease() {
        _release.value = null
    }

    fun addTestLogs() = launch("test-logs") {
        core.addTestLogs()
        null
    }

    fun pruneCache() = launch(BUSY_CACHE) {
        val removed = core.pruneCache().toInt()
        app.resources.getQuantityString(R.plurals.pruned_files, removed, removed)
    }

    /** The core clears its files on the next start, so the app restarts the way FlClash does. */
    fun clearData() = launch("clear-data") {
        Po0VpnService.stop(app)
        core.clearData()
        val restart = Intent.makeRestartActivityTask(checkNotNull(app.packageManager.getLaunchIntentForPackage(app.packageName)).component)
        app.startActivity(restart)
        Process.killProcess(Process.myPid())
        null
    }

    fun setWhitelistEnabled(enabled: Boolean) = launch(BUSY_WHITELIST) {
        core.setWhitelistEnabled(enabled)
        null
    }

    fun addWhitelist(text: String, name: String, slot: Int?, intervalSecs: Int) = launch(BUSY_WHITELIST) {
        core.addWhitelistEntries(text, name.trim(), slot?.toUByte(), intervalSecs.toUInt())
        null
    }

    fun updateWhitelist(id: String, name: String, text: String?, slot: Int?, intervalSecs: Int) = launch(BUSY_WHITELIST) {
        core.updateWhitelistEntry(id, name.trim(), text?.trim()?.ifEmpty { null }, slot?.toUByte(), intervalSecs.toUInt())
        null
    }

    fun removeWhitelist(id: String) = launch("whitelist:$id") {
        core.removeWhitelistEntry(id)
        null
    }

    fun whitelistNow() = launch(BUSY_WHITELIST_NOW) {
        core.whitelistNow()
        null
    }

    fun exportDiagnostics(uri: Uri) = launch(BUSY_DIAGNOSTICS) {
        val file = File(app.cacheDir, "diagnostics.txt")
        try {
            core.exportDiagnostics(file.path)
            checkNotNull(app.contentResolver.openOutputStream(uri)).use { out -> file.inputStream().use { it.copyTo(out) } }
        } finally {
            file.delete()
        }
        app.getString(R.string.export_done)
    }

    companion object {
        const val BUSY_MODE = "mode"
        const val BUSY_PROFILES = "profiles"
        const val BUSY_WHITELIST = "whitelist"
        const val BUSY_WHITELIST_NOW = "whitelist-now"
        const val BUSY_DIAGNOSTICS = "diagnostics"
        const val BUSY_CONNECTIONS = "connections"
        const val BUSY_GEO = "geo"
        const val BUSY_BACKUP = "backup"
        const val BUSY_WEBDAV = "webdav"
        const val BUSY_SCRIPT = "script"
        const val BUSY_UPDATE = "update"
        const val BUSY_CACHE = "cache"
        fun busyProvider(name: String) = "provider:$name"
        fun busyDelay(group: String) = "delay:$group"
        fun busyNodeDelay(node: String) = "node-delay:$node"
        fun busyProfile(id: String) = "profile:$id"
        fun busyOverride(id: String) = "override:$id"
    }
}
