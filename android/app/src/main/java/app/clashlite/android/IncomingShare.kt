package app.clashlite.android

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import app.clashlite.R

internal class Pick(val uri: Uri, val image: Boolean)

internal enum class ShareKind { Text, Document, Image, Invalid, Multiple }

// Never reinterpret a failed image share as a separate link from its caption.
// ClipDescription may carry a more specific MIME than the sending Intent.
internal fun shareKind(
    count: Int, hasUri: Boolean, content: Boolean, image: Boolean, pasted: Boolean,
    conflicting: Boolean = false
): ShareKind = when {
    count > 1 -> ShareKind.Multiple
    conflicting || hasUri && !content -> ShareKind.Invalid
    hasUri && image -> ShareKind.Image
    image -> ShareKind.Invalid
    hasUri && pasted -> ShareKind.Invalid
    hasUri -> ShareKind.Document
    else -> ShareKind.Text
}

private fun Uri?.isDocument() = this?.scheme == "content" && !authority.isNullOrBlank()

/** A share is an in-memory request only. Never parcel drafts into saved UI state. */
internal sealed interface IncomingShare {
    class Text(val value: String) : IncomingShare
    class Document(val pick: Pick) : IncomingShare
    class Error(val message: Int) : IncomingShare

    companion object {
        @Suppress("DEPRECATION")
        fun read(intent: Intent): IncomingShare = runCatching {
            val clip = intent.clipData
            val type = intent.type?.substringBefore(';')?.lowercase()
            val item = clip?.takeIf { it.itemCount == 1 }?.getItemAt(0)
            val stream = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM)
            val uri = stream ?: item?.uri
            val image = type?.startsWith("image/") == true || clip?.description?.hasMimeType("image/*") == true
            val conflict = stream != null && item?.uri != null && stream != item.uri
            val kind = shareKind(clip?.itemCount ?: 0, uri != null, uri.isDocument(), image, false, conflict)
            classify(kind, uri) { intent.getCharSequenceExtra(Intent.EXTRA_TEXT) ?: item?.text }
        }.getOrElse { Error(R.string.mobile_bad_document) }

        /** Called exclusively by the paste button, while the import dialog is open. */
        fun paste(context: Context): IncomingShare = runCatching {
            val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip
                ?: return Error(R.string.mobile_empty_clip)
            val item = clip.takeIf { it.itemCount == 1 }?.getItemAt(0)
            val uri = item?.uri
            val kind = shareKind(clip.itemCount, uri != null, uri.isDocument(),
                clip.description.hasMimeType("image/*"), true)
            classify(kind, uri) { item?.text }
        }.getOrElse { Error(R.string.mobile_empty_clip) }

        private inline fun classify(kind: ShareKind, uri: Uri?, content: () -> CharSequence?): IncomingShare =
            when (kind) {
                ShareKind.Multiple -> Error(R.string.mobile_one_file)
                ShareKind.Invalid -> Error(R.string.mobile_bad_document)
                ShareKind.Text -> text(content())
                ShareKind.Image, ShareKind.Document -> Document(Pick(requireNotNull(uri), kind == ShareKind.Image))
            }

        fun text(raw: CharSequence?): IncomingShare {
            if (raw == null || raw.isBlank()) return Error(R.string.mobile_empty_clip)
            // Leave space for the escaped request and operation inside a 64 KiB IPC message.
            if (raw.length > 49152) return Error(R.string.mobile_share_large)
            val text = raw.toString().trim()
            if (text.toByteArray().size > 49152) return Error(R.string.mobile_share_large)
            return Text(text)
        }
    }
}
