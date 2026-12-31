package app.clashlite.pages

import app.clashlite.android.*

// 每次只复制页索引，不重新展开已经显示的节点。Binder 还会按字节截页，不能按固定 48 条寻址。
private class MemberRows private constructor(private val pages: List<Chunk>) : AbstractList<Server>() {
    private class Chunk(val first: Int, val rows: List<Server>)

    override val size = pages.last().run { first + rows.size }

    override fun get(index: Int): Server {
        if (index !in indices) throw IndexOutOfBoundsException("index=$index size=$size")
        val at = pages.binarySearch { it.first.compareTo(index) }
        val page = pages[if (at >= 0) at else -at - 2]
        return page.rows[index - page.first]
    }

    companion object {
        fun append(previous: List<Server>, next: List<Server>): List<Server> {
            val pages = (previous as? MemberRows)?.pages ?: listOf(Chunk(0, previous))
            return MemberRows(pages + Chunk(previous.size, next))
        }
    }
}

/**
 * One reader per search/filter and service generation. Keep only the immutable
 * rows already shown in this composition. A Binder failure cannot truncate them.
 */
internal class MemberPager {
    private var cached: Members? = null
    private var loaded = 0

    suspend fun read(pages: Int, fetch: suspend (Int) -> Members?): Members? {
        if (pages < 1) return null
        var result = cached.takeIf { loaded <= pages }
        var count = if (result == null) 0 else loaded
        var retried = false
        while (count < pages) {
            val previous = result
            val start = previous?.rows?.size ?: 0
            if (previous != null && start >= previous.count) break
            val page = fetch(start) ?: return null
            if (previous != null && !previous.sameListing(page)) {
                // A delay sort, selection or reload can land between Binder
                // calls. Restart once, never append another snapshot's rows.
                if (retried) return null
                result = null
                count = 0
                retried = true
                continue
            }
            if (page.rows.isEmpty() && start < page.count) return null
            if (start + page.rows.size > page.count) return null
            result = if (previous == null) page else previous.copy(rows = MemberRows.append(previous.rows, page.rows))
            count++
        }
        cached = result
        loaded = count
        return result
    }
}

internal fun Members.sameListing(other: Members): Boolean =
    group == other.group && revision == other.revision && current == other.current && fixedTarget == other.fixedTarget && count == other.count

internal suspend fun completeLabels(
    first: List<Group>, total: Int, revision: Long,
    fetch: suspend (Int) -> Pair<Long, List<Group>>?
): List<Group>? {
    if (first.size == total) return first
    val result = first.toMutableList()
    while (result.size < total) {
        val (rev, next) = fetch(result.size) ?: return null
        if (rev != revision || next.isEmpty()) return null
        result += next
    }
    return result.takeIf { it.size == total }
}

internal suspend fun readMembers(
    client: ServiceClient, group: String, text: String, pages: Int,
    sorted: Boolean = false, hidden: Boolean = false, pinned: Boolean = false, offset: Int = 0,
    favoritesOnly: Boolean = false, country: String? = null, pager: MemberPager = MemberPager()
): Members? {
    suspend fun fetch(at: Int): Members? {
        val page = client.request("nodes", "group" to group, "search" to text,
            "offset" to at, "sort" to sorted, "hide" to hidden, "pinned" to pinned,
            "favorites_only" to favoritesOnly, "country" to country) ?: return null
        if (page.optBoolean("pending")) return null
        val revision = page.optLong("revision")
        val groups = if (at != 0) emptyList() else {
            val first = page.array("groups").objects().map { Group(it.text("name"), it.text("kind")) }
            completeLabels(first, page.optInt("group_count", first.size), revision) { start ->
                val response = client.request("node_groups", "offset" to start) ?: return@completeLabels null
                response.optLong("revision") to response.array("rows").objects().map {
                    Group(it.text("name"), it.text("kind"))
                }
            } ?: return null
        }
        val rows = page.array("rows").objects().map { row ->
            Server(row.text("name"), row.text("kind"), row.optInt("delay", -1), row.optBoolean("selected"),
                row.text("region"), row.optBoolean("udp"), row.optBoolean("favorite"), row.optBoolean("endpoint"))
        }
        val countries = page.array("countries").strings()
        val counts = page.optJSONObject("country_counts")
        return Members(groups, page.text("group"), page.text("current"), page.text("exit"),
            page.optBoolean("selectable"), rows, page.optInt("count"), page.optBoolean("empty"),
            page.optBoolean("fixed"), countries, page.optBoolean("editable"), revision, page.text("fixed_target"),
            countries.associateWith { counts?.optInt(it) ?: 0 }, page.optBoolean("endpoints"))
    }
    // The network probe picker sometimes looks up a single result at a known offset.
    return if (offset == 0) pager.read(pages, ::fetch) else fetch(offset)
}
