package io.github.burakgon.envelope.phone

import android.content.Context
import org.json.JSONException
import org.json.JSONObject
import java.io.File
import java.io.IOException

/**
 * The words of notifications in the language of the interface: the shell keeps
 * them for when it does not run (strings.rs). What is not there is in English.
 */
internal class Words(context: Context) {
    private val all: JSONObject? = try {
        val kept = File(context.dataDir, "envelope/native-strings.json").readText()
        JSONObject(kept).getJSONObject("strings")
    } catch (_: IOException) {
        null
    } catch (_: JSONException) {
        null
    }

    fun say(key: String, english: String, vararg with: Pair<String, Any>): String {
        val text = all?.optString("native.$key").orEmpty().ifEmpty { english }
        return with.fold(text) { said, (name, value) -> said.replace("{$name}", "$value") }
    }
}
