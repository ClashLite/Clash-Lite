package app.clashlite.pages

internal data class AndroidApp(val id: String, val label: String, val shared: Boolean = false, val missing: Boolean = false)
internal data class AppBatch(val rows: List<AndroidApp>, val count: Int, val revision: Long)
internal data class AppList(
    val rows: List<AndroidApp> = emptyList(), val more: Boolean = true,
    val revision: Long? = null, val cursor: Int = 0, val total: Int = 0
)

/**
 * Installed queries advance by returned rows. Restricted queries advance by
 * package names examined, including names that do not match the search.
 */
internal class AppPager(selected: Set<String>?) {
    private val keys = selected?.sorted()
    private var cached = AppList()
    private var loaded = 0

    suspend fun read(pages: Int, fetch: suspend (Int, List<String>?) -> AppBatch?): AppList? {
        if (pages < 1) return null
        var result = if (loaded <= pages) cached else AppList()
        var count = if (loaded <= pages) loaded else 0
        var restarted = false
        while (result.more && count < pages) {
            if (keys != null && result.cursor >= keys.size) {
                result = result.copy(more = false)
                break
            }
            val names = keys?.subList(result.cursor, minOf(result.cursor + 48, keys.size))
            val batch = fetch(if (names == null) result.cursor else 0, names) ?: return null
            if (result.revision != null && (result.revision != batch.revision ||
                    (keys == null && result.total != batch.count))) {
                if (restarted) return null
                restarted = true
                result = AppList()
                count = 0
                continue
            }
            val cursor = result.cursor + (names?.size ?: batch.rows.size)
            val total = keys?.size ?: batch.count
            if (names != null && (batch.count != batch.rows.size || batch.rows.any { it.id !in names })) return null
            if (cursor > total || (cursor == result.cursor && cursor < total)) return null
            val rows = result.rows + batch.rows
            if (rows.any { it.id.isBlank() } || rows.distinctBy { it.id }.size != rows.size) return null
            result = AppList(rows, cursor < total, batch.revision, cursor, total)
            if (keys == null || rows.size >= (count + 1) * 48) count++
        }
        loaded = count
        cached = result
        return result
    }
}
