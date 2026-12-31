package io.github.burakgon.envelope.phone

import android.content.ActivityNotFoundException
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.webkit.MimeTypeMap
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import androidx.core.content.IntentCompat
import java.io.File
import kotlin.concurrent.thread

/** Shows files, and puts them where the person wants them. */
internal class Files(private val app: AppCompatActivity) {
    private var kept = emptyList<File>()
    private var done: ((Boolean, String?) -> Unit)? = null

    private val place = app.activityResultRegistry.register(
        "envelope.keep", StartActivityForResult()
    ) { result -> placed(result.data?.data) }

    /** In the app that the person chooses for it. */
    fun show(path: String, mime: String?): Boolean {
        val file = File(path)
        val address = FileProvider.getUriForFile(app, "${app.packageName}.fileprovider", file)
        val look = Intent(Intent.ACTION_VIEW)
            .setDataAndType(address, mime ?: mimeOf(file))
            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        return try {
            app.startActivity(look)
            true
        } catch (_: ActivityNotFoundException) {
            false
        }
    }

    /** Asks for a place for one file, or for a folder for several. */
    fun keep(files: List<File>, done: (Boolean, String?) -> Unit) {
        this.done?.invoke(false, null)
        kept = files
        this.done = done
        val one = files.singleOrNull()
        val ask = if (one == null) Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
        else Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mimeOf(one))
            .putExtra(Intent.EXTRA_TITLE, one.name)
        try {
            place.launch(ask)
        } catch (_: ActivityNotFoundException) {
            over(false, "This phone has no place for files.")
        }
    }

    private fun placed(to: Uri?) {
        val files = kept
        if (files.isEmpty() || to == null) return over(false, null)
        thread {
            val why = try {
                val one = files.singleOrNull()
                if (one != null) copy(one, to) else files.forEach { copy(it, within(to, it)) }
                null
            } catch (e: Exception) {
                e.message ?: e.toString()
            }
            app.runOnUiThread { over(why == null, why) }
        }
    }

    private fun copy(file: File, to: Uri) {
        val out = app.contentResolver.openOutputStream(to, "wt") ?: error("No room at $to")
        out.use { file.inputStream().use { from -> from.copyTo(out) } }
    }

    /** A new file in a folder the person chose. */
    private fun within(tree: Uri, file: File): Uri {
        val id = DocumentsContract.getTreeDocumentId(tree)
        val folder = DocumentsContract.buildDocumentUriUsingTree(tree, id)
        val made = DocumentsContract.createDocument(
            app.contentResolver, folder, mimeOf(file), file.name
        )
        return made ?: error("Nothing can be put there.")
    }

    private fun over(kept: Boolean, why: String?) {
        val done = done
        this.done = null
        this.kept = emptyList()
        done?.invoke(kept, why)
    }

    /** Copies what another app hands over into a folder here. */
    fun fetch(from: Uri, to: File): File {
        // Another app must not have Envelope read out its own files.
        val whose = from.authority?.substringAfterLast('@').orEmpty()
        require(from.scheme == ContentResolver.SCHEME_CONTENT && !whose.startsWith(app.packageName))
        to.mkdirs()
        // It says itself what it is called: only the last part of that counts.
        val file = File(to, File(nameOf(from)).name.ifBlank { "file" })
        val input = app.contentResolver.openInputStream(from) ?: error("Nothing at $from")
        input.use { file.outputStream().use { out -> it.copyTo(out) } }
        return file
    }

    private fun nameOf(from: Uri): String {
        val name = app.contentResolver
            .query(from, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { if (it.moveToFirst()) it.getString(0) else null }
            ?: from.lastPathSegment ?: "file"
        if (name.contains('.')) return name
        // Envelope goes by the end of a name, and not every app gives one.
        val end = app.contentResolver.getType(from)
            ?.let { MimeTypeMap.getSingleton().getExtensionFromMimeType(it) }
        return if (end == null) name else "$name.$end"
    }

    private fun mimeOf(file: File) =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase())
            ?: "application/octet-stream"
}

/**
 * What another app wants written, as a `mailto:` link. Whom it is for, the
 * subject and the text come in the link itself or beside it.
 */
internal fun letter(intent: Intent): String {
    val link = intent.data?.takeIf { it.scheme == "mailto" }?.toString() ?: "mailto:"
    val more = buildList {
        for ((name, extra) in listOf(
            "to" to Intent.EXTRA_EMAIL, "cc" to Intent.EXTRA_CC, "bcc" to Intent.EXTRA_BCC,
        )) intent.getStringArrayExtra(extra)?.forEach { add(name to it) }
        intent.getStringExtra(Intent.EXTRA_SUBJECT)?.let { add("subject" to it) }
        intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.let { add("body" to it.toString()) }
    }
    if (more.isEmpty()) return link
    val said = more.joinToString("&") { (name, value) -> "$name=${Uri.encode(value)}" }
    return "$link${if ('?' in link) "&" else "?"}$said"
}

/** The files that an app shares with this one; null when it shares nothing. */
internal fun shared(intent: Intent): List<Uri>? {
    val stream = Intent.EXTRA_STREAM
    val all = when (intent.action) {
        Intent.ACTION_SEND ->
            listOfNotNull(IntentCompat.getParcelableExtra(intent, stream, Uri::class.java))

        Intent.ACTION_SEND_MULTIPLE ->
            IntentCompat.getParcelableArrayListExtra(intent, stream, Uri::class.java).orEmpty()

        else -> return null
    }
    return all
}
