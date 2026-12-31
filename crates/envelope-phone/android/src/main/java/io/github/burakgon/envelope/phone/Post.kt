package io.github.burakgon.envelope.phone

import android.app.Activity
import android.content.Context
import androidx.core.content.edit
import app.tauri.plugin.JSObject
import org.json.JSONException
import org.json.JSONObject
import org.unifiedpush.android.connector.FailedReason
import org.unifiedpush.android.connector.PushService
import org.unifiedpush.android.connector.UnifiedPush
import org.unifiedpush.android.connector.data.PushEndpoint
import org.unifiedpush.android.connector.data.PushMessage

/**
 * The way from the server to a phone where Envelope does not run: web push, as
 * for browsers. It comes by the app that the person has for it (UnifiedPush),
 * or else by Google's services, which need nothing of ours in between. Neither
 * can read what they carry.
 */
internal object Post {
    private const val KEPT = "envelope.post"
    private const val SERVER = "server"

    /** The answer comes to [PostService]. */
    fun begin(activity: Activity, key: String, server: String) {
        kept(activity).edit { putString(SERVER, server) }
        UnifiedPush.tryUseCurrentOrDefaultDistributor(activity) { found ->
            if (found) UnifiedPush.register(activity, vapid = key)
            else Ear.say("push", "why" to "nobody")
        }
    }

    fun end(context: Context) {
        if (UnifiedPush.getSavedDistributor(context) != null) UnifiedPush.unregister(context)
        kept(context).edit { clear() }
    }

    /** Where the buttons of a notification do what they say. */
    fun server(context: Context): String? = kept(context).getString(SERVER, null)

    private fun kept(context: Context) = context.getSharedPreferences(KEPT, Context.MODE_PRIVATE)
}

/** Runs for a moment when something comes. */
class PostService : PushService() {
    override fun onNewEndpoint(endpoint: PushEndpoint, instance: String) {
        val keys = endpoint.pubKeySet ?: return
        val to = JSObject()
            .put("endpoint", endpoint.url)
            .put("p256dh", keys.pubKey)
            .put("auth", keys.auth)
        Ear.say("push", "to" to to)
    }

    override fun onMessage(message: PushMessage, instance: String) {
        if (!message.decrypted) return
        val note = try {
            val push = JSONObject(message.content.decodeToString())
            told(this, push).also { takeBack(this, push, it) }
        } catch (_: JSONException) {
            null
        } ?: return
        // New mail comes into the list that somebody is looking at.
        if (Ear.front && note.sort == "mail") return
        Notices.show(this, note)
    }

    override fun onRegistrationFailed(reason: FailedReason, instance: String) =
        Ear.say("push", "why" to reason.name.lowercase())

    override fun onUnregistered(instance: String) = Ear.say("push", "why" to "ended")
}
