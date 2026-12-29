package app.clashlite.android

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import app.clashlite.R

internal class Pick(val uri: Uri, val image: Boolean)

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
            if ((clip?.itemCount ?: 0) > 1) return Error(R.string.mobile_one_file)
            val item = clip?.takeIf { it.itemCount == 1 }?.getItemAt(0)
            val uri = intent.getParcelableExtra<Uri>(Intent.EXTRA_STREAM) ?: item?.uri
            val image = type?.startsWith("image/") == true
            if (uri != null) {
                if (uri.scheme != "content" || uri.authority.isNullOrBlank()) return Error(R.string.mobile_bad_document)
                return Document(Pick(uri, image))
            }
            if (image) return Error(R.string.mobile_bad_document)
            text(intent.getCharSequenceExtra(Intent.EXTRA_TEXT) ?: item?.text)
        }.getOrElse { Error(R.string.mobile_bad_document) }

        /** Called exclusively by the paste button, while the import dialog is open. */
        fun paste(context: Context): IncomingShare = runCatching {
            val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip
                ?: return Error(R.string.mobile_empty_clip)
            if (clip.itemCount != 1) return Error(R.string.mobile_one_file)
            val item = clip.getItemAt(0)
            val uri = item.uri
            if (uri != null && uri.scheme == "content" && clip.description.hasMimeType("image/*")) {
                Document(Pick(uri, true))
            } else text(item.text)
        }.getOrElse { Error(R.string.mobile_empty_clip) }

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
