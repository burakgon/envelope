package io.github.burakgon.envelope.phone

import android.content.ActivityNotFoundException
import android.content.Intent
import android.webkit.MimeTypeMap
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.FileProvider
import java.io.File
import kotlin.concurrent.thread

/** Shows files, and puts them where the person wants them. */
internal class Files(private val app: AppCompatActivity) {
    private var kept: File? = null
    private var done: ((Boolean, String?) -> Unit)? = null

    private val place = app.activityResultRegistry.register(
        "envelope.keep", StartActivityForResult()
    ) { result -> placed(result.data) }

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

    fun keep(path: String, mime: String?, done: (Boolean, String?) -> Unit) {
        this.done?.invoke(false, null)
        val file = File(path)
        kept = file
        this.done = done
        val ask = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType(mime ?: mimeOf(file))
            .putExtra(Intent.EXTRA_TITLE, file.name)
        try {
            place.launch(ask)
        } catch (_: ActivityNotFoundException) {
            over(false, "This phone has no place for files.")
        }
    }

    private fun placed(chosen: Intent?) {
        val file = kept
        val to = chosen?.data
        if (file == null || to == null) return over(false, null)
        thread {
            val why = try {
                app.contentResolver.openOutputStream(to, "wt")!!.use { out ->
                    file.inputStream().use { it.copyTo(out) }
                }
                null
            } catch (e: Exception) {
                e.message ?: e.toString()
            }
            app.runOnUiThread { over(why == null, why) }
        }
    }

    private fun over(kept: Boolean, why: String?) {
        val done = done
        this.done = null
        this.kept = null
        done?.invoke(kept, why)
    }

    private fun mimeOf(file: File) =
        MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()) ?: "*/*"
}
