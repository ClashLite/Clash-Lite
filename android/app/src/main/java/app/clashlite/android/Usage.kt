package app.clashlite.android

import org.json.JSONArray
import org.json.JSONObject

internal data class Usage(val down: Long, val up: Long) {
    init { require(down >= 0L && up >= 0L) }
    val total: Long get() = add(down, up)

    operator fun plus(next: Usage) = Usage(add(down, next.down), add(up, next.up))

    companion object {
        val Zero = Usage(0, 0)
        private fun add(a: Long, b: Long) = if (b > Long.MAX_VALUE - a) Long.MAX_VALUE else a + b
    }
}

internal data class UsageDay(val day: Long, val amount: Usage)

/** 日期和顺序取自共享账本。缺少快照表示数据尚未就绪，不能用全零替代。 */
internal data class UsageReport(
    val today: UsageDay, val month: Usage, val previous: List<UsageDay>
) {
    fun window(week: Boolean) = listOf(today) + if (week) previous.take(6) else previous

    companion object {
        fun merge(day: Long, today: Usage, month: Usage, previous: List<UsageDay>?, cached: UsageReport?): UsageReport? {
            val older = previous ?: cached?.takeIf { it.today.day == day }?.previous ?: return null
            if (older.size != 29 || day !in -365_000_000_000L..365_000_000_000L ||
                older.indices.any { older[it].day != day - it - 1 }) return null
            return UsageReport(UsageDay(day, today), month, older)
        }

        fun read(data: JSONObject?, cached: UsageReport?): UsageReport? {
            if (data == null) return null
            fun JSONArray.usage(index: Int = 0): Usage? {
                val down = optLong(index, -1)
                val up = optLong(index + 1, -1)
                return if (down >= 0 && up >= 0) Usage(down, up) else null
            }
            val previous = data.optJSONArray("previous")?.let { array ->
                if (array.length() != 29) return null
                List(array.length()) { index ->
                    val item = array.optJSONArray(index) ?: return null
                    if (item.length() != 3) return null
                    UsageDay(item.optLong(0, Long.MIN_VALUE), item.usage(1) ?: return null)
                }
            }
            val today = data.optJSONArray("today") ?: return null
            val month = data.optJSONArray("month") ?: return null
            if (today.length() != 2 || month.length() != 2) return null
            return merge(data.optLong("day", Long.MIN_VALUE), today.usage() ?: return null,
                month.usage() ?: return null, previous, cached)
        }
    }
}
