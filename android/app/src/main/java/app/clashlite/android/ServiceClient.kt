package app.clashlite.android

import android.content.*
import android.os.IBinder
import androidx.compose.runtime.*
import androidx.core.content.edit
import app.clashlite.R
import kotlinx.coroutines.*
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import org.json.JSONArray
import org.json.JSONObject

internal fun JSONObject.text(name: String) = if (isNull(name)) "" else getString(name)
internal fun JSONArray.objects() = List(length()) { getJSONObject(it) }
internal fun JSONArray.strings() = List(length()) { getString(it) }
internal fun JSONObject.array(name: String) = optJSONArray(name) ?: JSONArray()

internal data class Overview(
    val phase: String = "connecting",
    val connected: Boolean = false, val authorizing: Boolean = false, val busy: Boolean = false,
    val id: String = "", val profile: String = "", val count: Int = 0,
    val mode: String = "rule", val group: String = "", val node: String = "",
    val testing: Boolean = false, val port: Int = 0, val error: String = "",
    val revision: Long = 0, val results: Long = 0, val version: String = "",
    val ipv6: Boolean = false, val customDns: Boolean = false, val testingNode: String = "",
    val rulesRevision: Long = 0, val probe: String = "", val timeout: Int = 0, val geoDays: Int = 0,
    val savedPort: Int = 0, val portLocked: Boolean = true, val vault: Boolean = false,
    val canStartCore: Boolean = false, val canStopCore: Boolean = false, val saveFailed: Boolean = false,
    val providersRevision: Long = 0, val region: String = "", val started: Long = 0,
    val nodeKind: String = "", val nodeDelay: Int = -1, val nodeUdp: Boolean = false,
    val favoriteCount: Int = 0, val lastOk: Boolean = false, val bandwidth: Boolean = false,
    val geo: GeoStatus = GeoStatus(),
    val sniffer: Boolean = false, val portFallback: Boolean = true, val networkEditable: Boolean = false,
    val secureDns: Boolean = false, val autoRestart: Boolean = false,
    val canRepair: Boolean = false, val canReset: Boolean = false,
    val legacyRetry: Long = 0L, val legacyHistoryFailed: Boolean = false,
    val removalTicket: Long = 0L,
    val editFloor: Long = results, val coreGeneration: Long = 0L, val groupsReady: Boolean = false,
    val listeners: String = "", val automatic: Boolean = false
) {
    // Only the core can prove that the intervening results belong to other
    // profiles' timers. Missing boundary data keeps the strict revision check.
    fun acceptsRouteDraft(version: Long): Boolean =
        id.isNotEmpty() && editFloor >= 0 && version in editFloor..results

    // Connecting is the initial Rust session, before the first library snapshot.
    val available get() = phase == "idle" || phase == "starting" || phase == "running"
    val migrating get() = phase == "legacy"
    val needsLegacyRetry get() = migrating && legacyRetry > 0L
    val maySkipHistory get() = needsLegacyRetry && legacyHistoryFailed
    val startupPending get() = !available && !migrating
    val sampleInterval get() = when {
        needsLegacyRetry -> 1000L
        migrating -> 400L
        !available -> 200L
        authorizing || busy || geo.busy || testing || bandwidth || phase == "starting" -> 300L
        else -> 1000L
    }

    // Binder 确认命令入队时，Rust 可能还没发布新快照。只等同一订阅的一次状态变化。
    fun waitingForNodeResult(op: String, previous: Overview): Boolean {
        if (id.isBlank() || id != previous.id || phase != previous.phase || results != previous.results ||
            coreGeneration != previous.coreGeneration) return false
        return when (op) {
            "delay", "delay_node" -> !testing && revision == previous.revision
            "cancel_delay" -> testing
            "select", "unpin" -> !saveFailed && revision == previous.revision
            else -> false
        }
    }

    fun sameGroupSource(previous: Overview) =
        phase == "running" && id.isNotEmpty() && id == previous.id && coreGeneration > 0L &&
            coreGeneration == previous.coreGeneration && results == previous.results

    val canRequestVpn get() = available && phase != "starting" && !authorizing &&
        (!busy || (automatic && id.isNotBlank()))

    fun canResumeGrant(requested: String) =
        canRequestVpn && requested.isNotEmpty() && id == requested && !connected
}

/** A late rules reply can only replay read-only operations. */
internal fun canRepeatRuleQuery(op: String, action: String? = null): Boolean = when (op) {
    "rule_for_connection", "rules", "profile_rules", "targets", "smart_target" -> true
    "overlay" -> action == "match"
    else -> false
}

internal data class Flow(val up: Long, val down: Long, val second: Long)
internal data class Speed(val down: Long, val up: Long)

/** Only a live foreground Activity holds this client. The VPN keeps running after unbind. */
@Stable
internal class ServiceClient(private val context: Context, private val scope: CoroutineScope) {
    private val appearance = context.getSharedPreferences("appearance", Context.MODE_PRIVATE)
    var autoIp by mutableStateOf(appearance.getBoolean("autoIp", true))
        private set

    fun changeAutoIp(enabled: Boolean) {
        autoIp = enabled
        appearance.edit { putBoolean("autoIp", enabled) }
        if (!enabled) send("clear_exit")
    }

    var state by mutableStateOf(Overview())
        private set
    var speed by mutableStateOf(Speed(0, 0))
        private set
    var legacyRetrying by mutableStateOf(false)
        private set
    var usage by mutableStateOf<UsageReport?>(null)
        private set
    var upgrade by mutableStateOf<ClientUpdate?>(null)
        private set
    val flows = mutableStateListOf<Flow>()
    var failure by mutableStateOf(false)
        private set
    var ready by mutableStateOf(false)
        private set
    var generation by mutableLongStateOf(0)
        private set
    val notices = mutableStateOf<Notice?>(null)
    // Byte changes only invalidate the top overlay, not the workspace.
    val progress = mutableStateOf<TaskProgress?>(null)

    private var binding: ServiceConnection? = null
    private var port: RuntimePort? = null
    private var sampling: Job? = null
    private var wantsUsage = false
    private val serial = Mutex()

    fun say(message: String, kind: NoticeKind = NoticeKind.Normal) {
        if (message.isNotBlank()) notices.value = Notice(message, kind)
    }

    fun success(message: String) = say(message, NoticeKind.Success)
    fun problem(message: String) = say(message, NoticeKind.Failure)

    fun bind() {
        if (binding != null) return
        failure = false
        // A delayed callback for a dead Binder must not cancel or restart a
        // newer binding after ON_STOP. Each bind has its own connection object.
        val connection = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName, service: IBinder) {
                if (binding === this) attached(service)
            }
            override fun onServiceDisconnected(name: ComponentName) {
                if (binding !== this) return
                detached()
                failure = true
            }
            override fun onBindingDied(name: ComponentName) {
                if (binding === this) retry()
            }
            override fun onNullBinding(name: ComponentName) {
                if (binding !== this) return
                close()
                failure = true
            }
        }
        binding = connection
        val ok = try {
            context.bindService(Intent(context, CoreService::class.java), connection, Context.BIND_AUTO_CREATE)
        } catch (_: SecurityException) { false }
        if (!ok) {
            close()
            failure = true
        }
    }

    fun close() {
        val old = binding ?: return
        binding = null
        detached()
        try { context.unbindService(old) } catch (_: IllegalArgumentException) { }
    }

    fun retry() {
        close()
        bind()
    }

    fun retryLegacy(skipHistory: Boolean = false) {
        if (!state.needsLegacyRetry || legacyRetrying || (skipHistory && !state.maySkipHistory)) return
        val attempt = state.legacyRetry
        legacyRetrying = true
        scope.launch {
            if (request("retry_legacy", "attempt" to attempt, "skip_history" to skipHistory) == null) legacyRetrying = false
            else sample()
        }
    }

    private fun detached() {
        progress.value = null
        legacyRetrying = false
        sampling?.cancel()
        sampling = null
        port = null
        usage = null
        upgrade = null
        ready = false
        generation++
    }

    private fun attached(service: IBinder) {
        detached()
        port = RuntimePort.Stub.asInterface(service)
        failure = false
        sampling = scope.launch {
            val deadline = android.os.SystemClock.elapsedRealtime() + 30_000
            while (isActive) {
                if (!sample() || (state.startupPending && android.os.SystemClock.elapsedRealtime() > deadline)) {
                    progress.value = null
                    failure = true
                    break
                }
                delay(if (upgrade?.busy == true) minOf(400L, state.sampleInterval) else state.sampleInterval)
            }
        }
    }

    // 空串表示尚未识别，空值表示连接不可用。相机帧不写入文件、日志或状态快照。
    suspend fun scanQr(frame: QrFrame): String? {
        val active = port ?: return null
        val epoch = generation
        val result = try {
            withContext(Dispatchers.IO) { active.scanQr(frame.pixels, frame.side) }
        } catch (_: android.os.RemoteException) {
            null
        }
        return result.takeIf { epoch == generation }
    }

    // The runtime can report a saved edit before the controller has returned its
    // new members. Wait for the regular status sample before issuing a write once.
    suspend fun awaitGroups(profile: String): Boolean {
        val initial = state
        if (!ready || profile != initial.id) return false
        if (initial.phase != "running" || initial.groupsReady) return true
        val binding = generation
        fun current() = ready && !failure && generation == binding && state.sameGroupSource(initial)
        val changed = withTimeoutOrNull(5_000) {
            snapshotFlow { !current() || state.groupsReady }.first { it }
        }
        if (!ready || failure || generation != binding) return false
        if (current() && changed != null && state.groupsReady) return true
        problem(context.getString(if (changed == null) R.string.mobile_timeout else R.string.overlay_changed))
        return false
    }

    suspend fun request(op: String, vararg fields: Pair<String, Any?>): JSONObject? {
        val epoch = generation
        val profile = state.id
        val answer = exchange(op, fields) ?: return null
        if (!answer.optBoolean("rules_pending")) return answer
        val command = fields.firstOrNull { it.first == "command" }?.second as? JSONObject
        if (!canRepeatRuleQuery(op, command?.text("action"))) return null
        val revision = answer.optLong("revision")
        // Never wait while holding the Binder mutex. The normal status sampler
        // delivers the revision, even when the user opened Connections first.
        fun current() = ready && generation == epoch && state.id == profile && !failure
        val updated = withTimeoutOrNull(5_000) {
            snapshotFlow { !current() || state.rulesRevision > revision }.first { it }
        }
        if (!current()) return null
        if (updated == null) {
            problem(context.getString(R.string.mobile_timeout))
            return null
        }
        val next = exchange(op, fields) ?: return null
        if (!current()) return null
        if (next.optBoolean("rules_pending")) {
            problem(context.getString(R.string.check_stale))
            return null
        }
        return next
    }

    /** No disk, JSON decoding or synchronous Binder call on the main thread. */
    private suspend fun exchange(op: String, fields: Array<out Pair<String, Any?>>): JSONObject? {
        val active = port ?: return null
        val epoch = generation
        val answer = try {
            serial.withLock {
                if (epoch != generation) return null
                withContext(Dispatchers.IO) {
                    val request = JSONObject().put("op", op)
                    for ((key, value) in fields) request.put(key, value ?: JSONObject.NULL)
                    val chinese = context.resources.configuration.locales[0].language == "zh"
                    JSONObject(active.exchange(request.toString(), chinese))
                }
            }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            if (generation == epoch) failure = true
            return null
        }
        if (epoch != generation) return null
        val code = answer.text("failure")
        if (code.isEmpty()) return answer
        if (code == "runtime") failure = true
        else if (code != "empty") problem(context.getString(when (code) {
            "dns_invalid" -> R.string.dns_invalid
            "dns_respect" -> R.string.dns_respect_error
            "dns_bootstrap" -> R.string.dns_bootstrap_error
            "dns_range" -> R.string.dns_range_error
            "dns_filter" -> R.string.dns_filter_error
            "check_stale" -> R.string.check_stale
            "editor_invalid" -> R.string.editor_invalid
            "editor_rule" -> R.string.editor_rule
            "editor_group" -> R.string.editor_group
            "editor_reference" -> R.string.editor_reference
            "editor_empty" -> R.string.editor_empty
            "editor_name" -> R.string.editor_name
            "check_timeout" -> R.string.mobile_timeout
            "dns_stale" -> R.string.dns_stale
            "maintenance_stale" -> R.string.network_plan_stale
            "busy" -> R.string.mobile_busy
            "offline" -> R.string.mobile_offline
            "too_large" -> R.string.mobile_large
            "storage" -> R.string.mobile_storage
            "document_limit" -> R.string.document_limit
            "document_compare" -> R.string.document_invalid
            "document_invalid" -> R.string.document_preview_error
            "qr" -> R.string.mobile_qr_invalid
            "notification" -> R.string.mobile_boot_blocked
            "empty_allowlist" -> R.string.mobile_empty_allowlist
            "scope_invalid" -> R.string.mobile_scope_damaged
            "scope_changed" -> R.string.mobile_scope_changed
            "invalid_domain" -> R.string.mobile_invalid_domain
            "smart_target_missing" -> R.string.smart_target_missing
            "missing_app" -> R.string.mobile_missing_app
            "shared_uid" -> R.string.mobile_owner_required
            "no_target" -> R.string.mobile_no_rule_target
            "stale" -> if (op == "run_diagnosis" || op == "diagnosis") R.string.diagnosis_changed else R.string.overlay_changed
            "profile" -> R.string.overlay_changed
            "overlay_used" -> R.string.overlay_used
            "overlay_set" -> R.string.overlay_set_error
            "connection_stale" -> R.string.mobile_connection_stale
            "log_expired" -> R.string.log_stale
            "enhance_invalid" -> R.string.enhance_bad
            "enhance_worker" -> R.string.enhance_worker
            "enhance_trust" -> R.string.enhance_trust_needed
            "archive_expired" -> R.string.archive_expired
            "archive_running" -> R.string.archive_running
            "migration_duplicate" -> R.string.migration_duplicate
            "update_invalid" -> R.string.upgrade_invalid
            "geo_source" -> R.string.geo_source_error
            "profile_name" -> R.string.profile_bad_name
            "profile_link" -> R.string.profile_bad_link
            "profile_agent" -> R.string.profile_bad_agent
            "profile_timeout" -> R.string.profile_timeout_error
            "profile_transform" -> R.string.profile_bad_rename
            "share_list" -> R.string.mobile_invalid_share_list
            "profile_patch" -> R.string.profile_patch_invalid
            "profile_qr" -> R.string.profile_qr_error
            else -> R.string.invalid
        }))
        return null
    }

    // 复用前台状态采样。关闭详情即丢弃日期缓存，不创建第二个定时任务。
    fun showUsage(visible: Boolean) {
        if (wantsUsage == visible) return
        wantsUsage = visible
        if (!visible) usage = null
        else if (ready) scope.launch { sample() }
    }

    private suspend fun sample(): Boolean {
        val history = wantsUsage
        val obj = (if (history) request("status", "traffic" to true, "cached_day" to usage?.today?.day)
            else request("status")) ?: return false
        if (history && wantsUsage) usage = UsageReport.read(obj.optJSONObject("traffic"), usage)
        upgrade = obj.optJSONObject("upgrade")?.takeIf { officialBuild }?.let(ClientUpdate::read)
        val rate = obj.optJSONObject("rate")
        speed = Speed(rate?.optLong("down") ?: 0, rate?.optLong("up") ?: 0)
        if (!obj.optBoolean("connected")) {
            if (flows.isNotEmpty()) flows.clear()
        } else if (rate != null) {
            // 同一秒的快速轮询只画一个点，界面解绑期间保留时间缺口。
            val now = android.os.SystemClock.elapsedRealtime() / 1000
            if (flows.lastOrNull()?.second == now) flows.removeAt(flows.lastIndex)
            flows.add(Flow(speed.up, speed.down, now))
            while (flows.first().second < now - 300) flows.removeAt(0)
        }
        val previous = state
        state = Overview(obj.text("phase"), obj.optBoolean("connected"), obj.optBoolean("authorizing"),
            obj.optBoolean("busy"), obj.text("active"), obj.text("profile"), obj.optInt("count"),
            obj.text("mode"), obj.text("group"), obj.text("node"), obj.optBoolean("testing"),
            obj.optInt("port"), obj.text("error"), obj.optLong("rev"), obj.optLong("results"),
            obj.text("version"), obj.optBoolean("ipv6"), obj.optBoolean("custom_dns"), obj.text("testing_node"),
            obj.optLong("rules_rev"), obj.text("probe"), obj.optInt("timeout"), obj.optInt("geo_days"),
            savedPort = obj.optInt("saved_port"), portLocked = obj.optBoolean("port_locked", true),
            vault = obj.optBoolean("vault"), canStartCore = obj.optBoolean("can_start_core"),
            canStopCore = obj.optBoolean("can_stop_core"), saveFailed = obj.optBoolean("save_failed"),
            providersRevision = obj.optLong("providers_rev"), region = obj.text("region"), started = obj.optLong("started"),
            nodeKind = obj.text("node_kind"), nodeDelay = obj.optInt("node_delay", -1), nodeUdp = obj.optBoolean("node_udp"),
            favoriteCount = obj.optInt("favorite_count"), lastOk = obj.optBoolean("last_ok"),
            bandwidth = obj.optBoolean("bandwidth"), geo = GeoStatus.read(obj.optJSONObject("geo")),
            sniffer = obj.optBoolean("sniffer"), portFallback = obj.optBoolean("port_fallback", true),
            secureDns = obj.optBoolean("secure_dns"), autoRestart = obj.optBoolean("auto_restart"),
            canRepair = obj.optBoolean("can_repair"), canReset = obj.optBoolean("can_reset"),
            networkEditable = obj.optBoolean("network_editable"), legacyRetry = obj.optLong("legacy_retry"),
            legacyHistoryFailed = obj.optBoolean("legacy_history_failed"),
            removalTicket = obj.optLong("removal_ticket"),
            editFloor = obj.optLong("edit_floor", obj.optLong("results")),
            coreGeneration = obj.optLong("core_generation"), groupsReady = obj.optBoolean("groups_ready"),
            listeners = obj.text("listeners"), automatic = obj.optBoolean("automatic"))
        val transfer = obj.optJSONObject("transfer")
        if (!state.needsLegacyRetry || state.legacyRetry != previous.legacyRetry) legacyRetrying = false
        val removed = state.removalTicket > 0 && state.removalTicket != previous.removalTicket
        val notice = statusNotice(previous, state, obj.text("notice"), obj.optInt("notice_level"), context::getString)
            ?.takeUnless { removed && it.kind == NoticeKind.Success && obj.text("completed_task") == "catalog" }
        if (removed && notices.value?.kind != NoticeKind.Failure) notices.value = null
        val active = state.currentTask(transfer?.optString("kind").orEmpty(),
            transfer?.optLong("done") ?: 0L, transfer?.optLong("total") ?: 0L)
        val last = progress.value
        val finished = if (notice?.kind == NoticeKind.Success) last?.finish(obj.text("completed_task")) else null
        when {
            // Keep the download identity while the service validates the response.
            active != null && state.busy && last?.download == true &&
                last.title in listOf(R.string.task_subscription, R.string.task_smart) &&
                active.title in listOf(R.string.task_catalog, R.string.task_refresh) ->
                progress.value = last.copy(done = 0, total = 0)
            active != null -> progress.value = active
            finished != null -> {
                progress.value = finished
                scope.launch {
                    delay(1550L)
                    if (progress.value === finished) progress.value = null
                }
            }
            last?.completed != true || notice?.kind == NoticeKind.Failure -> progress.value = null
        }
        if (notice != null && finished == null) notices.value = notice
        ready = state.available
        failure = false
        return true
    }

    fun send(op: String, vararg fields: Pair<String, Any?>, onAccepted: () -> Unit = {}) {
        if (!ready) {
            say(context.getString(R.string.mobile_service_start))
            return
        }
        scope.launch {
            val before = state
            val bindingId = generation
            if (request(op, *fields) == null) return@launch
            onAccepted()
            if (!sample()) return@launch
            // 只补读一次，不重发命令，也不改变空闲时的一秒采样周期。
            if (state.waitingForNodeResult(op, before)) {
                delay(90)
                if (ready && generation == bindingId && state.waitingForNodeResult(op, before)) sample()
            }
        }
    }
}
