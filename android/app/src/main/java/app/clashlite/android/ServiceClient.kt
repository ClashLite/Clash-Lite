package app.clashlite.android

import android.content.*
import android.os.IBinder
import androidx.compose.runtime.*
import app.clashlite.R
import kotlinx.coroutines.*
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
    val providersRevision: Long = 0, val region: String = "", val started: Long = 0
) {
    // Connecting is the initial Rust session, before the first library snapshot.
    val available get() = phase == "idle" || phase == "starting" || phase == "running"
    val sampleInterval get() = when {
        !available -> 200L
        authorizing || busy || testing || phase == "starting" -> 300L
        else -> 1000L
    }

    fun canResumeGrant(requested: String) =
        available && requested.isNotEmpty() && id == requested && !connected && !busy && !authorizing
}

internal data class Flow(val up: Long, val down: Long, val second: Long)
internal data class Speed(val down: Long, val up: Long, val today: Long, val month: Long,
    val days: List<Long> = List(30) { 0L })

/** Only a live foreground Activity holds this client. The VPN keeps running after unbind. */
@Stable
internal class ServiceClient(private val context: Context, private val scope: CoroutineScope) : ServiceConnection {
    var state by mutableStateOf(Overview())
        private set
    var speed by mutableStateOf(Speed(0, 0, 0, 0))
        private set
    val flows = mutableStateListOf<Flow>()
    var failure by mutableStateOf(false)
        private set
    var ready by mutableStateOf(false)
        private set
    var generation by mutableLongStateOf(0)
        private set
    val notices = mutableStateOf<Notice?>(null)

    private var registered = false
    private var port: RuntimePort? = null
    private var sampling: Job? = null
    private val serial = Mutex()

    fun say(message: String, kind: NoticeKind = NoticeKind.Normal) {
        if (message.isNotBlank()) notices.value = Notice(message, kind)
    }

    fun success(message: String) = say(message, NoticeKind.Success)
    fun problem(message: String) = say(message, NoticeKind.Failure)

    fun bind() {
        if (registered) return
        failure = false
        registered = try {
            context.bindService(Intent(context, CoreService::class.java), this, Context.BIND_AUTO_CREATE)
        } catch (_: SecurityException) { false }
        failure = !registered
    }

    fun close() {
        if (registered) context.unbindService(this)
        registered = false
        detached()
    }

    fun retry() {
        close()
        bind()
    }

    private fun detached() {
        sampling?.cancel()
        port = null
        ready = false
        generation++
    }

    override fun onServiceConnected(name: ComponentName, service: IBinder) {
        if (!registered) return
        detached()
        port = RuntimePort.Stub.asInterface(service)
        failure = false
        sampling = scope.launch {
            val deadline = android.os.SystemClock.elapsedRealtime() + 30_000
            while (isActive) {
                if (!sample() || (!ready && android.os.SystemClock.elapsedRealtime() > deadline)) {
                    failure = true
                    break
                }
                delay(state.sampleInterval)
            }
        }
    }

    override fun onServiceDisconnected(name: ComponentName) {
        detached()
        failure = true
    }

    override fun onBindingDied(name: ComponentName) = retry()
    override fun onNullBinding(name: ComponentName) {
        close()
        failure = true
    }

    /** No disk, JSON decoding or synchronous Binder call on the main thread. */
    suspend fun request(op: String, vararg fields: Pair<String, Any?>): JSONObject? {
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
            "busy" -> R.string.mobile_busy
            "offline" -> R.string.mobile_offline
            "too_large" -> R.string.mobile_large
            "storage" -> R.string.mobile_storage
            "qr" -> R.string.mobile_qr_invalid
            "empty_allowlist" -> R.string.mobile_empty_allowlist
            "invalid_domain" -> R.string.mobile_invalid_domain
            "missing_app" -> R.string.mobile_missing_app
            "shared_uid" -> R.string.mobile_owner_required
            "no_target" -> R.string.mobile_no_rule_target
            else -> R.string.invalid
        }))
        return null
    }

    private suspend fun sample(): Boolean {
        val obj = request("status") ?: return false
        val rate = obj.optJSONObject("rate")
        fun total(key: String) = obj.array(key).run { optLong(0) + optLong(1) }
        val days = obj.array("days")
        speed = Speed(rate?.optLong("down") ?: 0, rate?.optLong("up") ?: 0, total("today"), total("month"),
            List(30) { days.optLong(it) })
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
            providersRevision = obj.optLong("providers_rev"), region = obj.text("region"), started = obj.optLong("started"))
        statusNotice(previous, state, obj.text("notice"), obj.optInt("notice_level"), context::getString)
            ?.let { notices.value = it }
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
            if (request(op, *fields) != null) {
                onAccepted()
                sample()
            }
        }
    }
}
