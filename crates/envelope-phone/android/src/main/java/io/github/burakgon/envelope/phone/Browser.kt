package io.github.burakgon.envelope.phone

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import androidx.appcompat.app.AppCompatActivity
import androidx.browser.auth.AuthTabColorSchemeParams
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsIntent
import androidx.core.net.toUri

/**
 * Shows a page of the server's, or of Google's or Microsoft's, in a tab of the
 * person's own browser: where they are signed in to what they are signed in
 * to anywhere, and where Envelope sees nothing of what they type.
 */
internal class Browser(private val app: AppCompatActivity) {
    private companion object {
        const val GROUND = 0xFF0A0A0A.toInt()
    }

    private var back: Uri? = null
    private var done: ((String?) -> Unit)? = null

    private val tab = app.activityResultRegistry.register(
        "envelope.visit", AuthTabIntent.AuthenticateUserResultContract()
    ) { result ->
        // A browser that knows no such tabs shows an ordinary one, which comes
        // back with a link to the app: it is here before this.
        if (result.resultCode == AuthTabIntent.RESULT_OK) over(result.resultUri?.toString())
        else over(null)
    }

    fun visit(url: String, back: String, done: (String?) -> Unit) {
        over(null)
        this.back = back.toUri()
        this.done = done
        try {
            // The page that asks somebody to sign in is dark, whatever the phone is.
            val night = AuthTabColorSchemeParams.Builder()
                .setToolbarColor(GROUND).setNavigationBarColor(GROUND).build()
            AuthTabIntent.Builder()
                .setColorScheme(CustomTabsIntent.COLOR_SCHEME_DARK)
                .setDefaultColorSchemeParams(night)
                .build()
                .launch(tab, url.toUri(), this.back!!.scheme!!)
        } catch (_: ActivityNotFoundException) {
            if (!open(url)) over(null)
        }
    }

    /** The link that a page came back with. */
    fun cameBack(intent: Intent): Boolean {
        val address = intent.data ?: return false
        if (back == null || address.scheme != back?.scheme) return false
        over(address.toString())
        return true
    }

    /** Puts the page away: Envelope comes to the front, and it goes with it. */
    fun leave() {
        if (done == null) return
        over(null)
        app.startActivity(
            Intent(app, app.javaClass)
                .addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        )
    }

    private fun over(address: String?) {
        val done = done
        this.done = null
        back = null
        done?.invoke(address)
    }

    fun open(url: String): Boolean = try {
        app.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }
}
