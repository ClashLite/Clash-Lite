package app.clashlite.pages

/** Filled only on the protected settings sheet. The saved password is never read back. */
internal data class CloudForm(
    val endpoint: String = "",
    val username: String = "",
    val remote: String = "clash-lite",
    val keep: String = "10",
) {
    fun sameAccount(other: CloudForm): Boolean =
        endpoint.trim().trimEnd('/') == other.endpoint.trim().trimEnd('/') && username.trim() == other.username.trim()

    fun valid(hasPassword: Boolean): Boolean = endpoint.isNotBlank() && hasPassword &&
        keep.toIntOrNull()?.let { it in 1..50 } == true

    override fun toString() = "WebDAV settings"
}
