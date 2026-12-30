package app.clashlite.android

import android.app.Activity
import android.app.Instrumentation
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.content.pm.ApplicationInfo
import android.os.Bundle
import android.os.IBinder
import android.os.SystemClock
import org.json.JSONObject
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.TimeUnit

/** Explicit, device-only Binder regression. Never run against an arbitrary Dev profile. */
class EditorCheck : Instrumentation() {
    private var stage = "fixture"
    private lateinit var port: RuntimePort

    override fun onCreate(arguments: Bundle?) {
        super.onCreate(arguments)
        if (arguments?.getString("fixture") == "QA-Edited") start()
        else finish(Activity.RESULT_CANCELED, Bundle().apply { putString("skip", "QA fixture required") })
    }

    override fun onStart() {
        val result = Bundle()
        val passed = runCatching {
            val target = targetContext
            check(target.packageName == "app.clashlite.android")
            check(target.applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0)
            stage = "bind"
            val connected = ArrayBlockingQueue<RuntimePort>(1)
            val binding = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName, binder: IBinder) {
                    connected.offer(RuntimePort.Stub.asInterface(binder))
                }
                override fun onServiceDisconnected(name: ComponentName) = Unit
            }
            check(target.bindService(Intent(target, CoreService::class.java), binding, Context.BIND_AUTO_CREATE))
            try {
                port = connected.poll(8, TimeUnit.SECONDS) ?: error("service")
                stalePreview()
            } finally {
                target.unbindService(binding)
            }
        }.isSuccess
        result.putString("editor", if (passed) "PASS" else "FAIL at $stage")
        finish(if (passed) Activity.RESULT_OK else Activity.RESULT_CANCELED, result)
    }

    private fun exchange(body: JSONObject): JSONObject = JSONObject(port.exchange(body.toString(), true))

    private fun openPage(page: String) {
        check(!exchange(JSONObject().put("op", "open").put("page", page)).has("failure"))
    }

    private inner class Editor {
        private var lease: Long? = null
        private var info: JSONObject? = null

        init {
            lease = request("open").getLong("editor")
            info = panel("profiles")
        }

        val revision get() = checkNotNull(info).getLong("revision")
        val name get() = checkNotNull(info).getString("name")

        fun request(action: String, vararg args: Pair<String, Any>): JSONObject {
            val cmd = JSONObject().put("action", action)
            args.forEach { (key, value) -> cmd.put(key, value) }
            val body = JSONObject().put("op", "node_editor").put("command", cmd)
                .put("editor", lease).put("profile", info?.optString("profile"))
                .put("revision", info?.optLong("revision"))
            repeat(20) {
                val reply = exchange(body)
                if (!reply.optBoolean("retry")) return reply
                check(action == "panel")
                SystemClock.sleep(100)
            }
            error("panel retry limit")
        }

        fun panel(view: String) = request("panel", "view" to view)
        fun confirm(ticket: Long) = request("confirm", "ticket" to ticket, "confirmed" to true)
        fun preview(): Long {
            val list = panel("nodes").getJSONArray("rows")
            check(list.length() == 2)
            val first = list.getJSONObject(0)
            check(first.getString("name") == "AppExit" && list.getJSONObject(1).getString("name") == "WebExit")
            val change = JSONObject().put("kind", "duplicate").put("id", first.getString("id"))
            val job = request("preview", "change" to change).getLong("ticket")
            repeat(100) {
                val reply = request("poll", "ticket" to job)
                if (!reply.optBoolean("busy")) return reply.getLong("preview")
                SystemClock.sleep(50)
            }
            error("preview timeout")
        }
    }

    private fun stalePreview() {
        stage = "open"
        openPage("Proxy")
        val original = Editor()
        check(original.name == "QA-Edited")
        stage = "preview"
        val ticket = original.preview()
        stage = "away"
        openPage("Home")
        check(original.confirm(ticket).optString("failure") == "stale")
        stage = "reopen"
        openPage("Proxy")
        val current = Editor()
        try {
            check(original.confirm(ticket).optString("failure") == "stale")
            check(!original.request("close").has("failure"))
            stage = "stale ticket"
            check(current.confirm(ticket).optString("failure") == "stale")
            stage = "unchanged"
            check(current.revision == original.revision && current.name == original.name)
            check(current.panel("nodes").getJSONArray("rows").length() == 2)
        } finally {
            current.request("close")
        }
    }
}
