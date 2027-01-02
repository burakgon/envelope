package io.github.burakgon.envelope.phone

import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Handler
import android.os.Looper
import androidx.appcompat.app.AppCompatActivity
import androidx.browser.auth.AuthTabColorSchemeParams
import androidx.browser.auth.AuthTabIntent
import androidx.browser.customtabs.CustomTabsClient
import androidx.browser.customtabs.CustomTabsIntent
import androidx.browser.customtabs.CustomTabsService
import androidx.core.net.toUri
import androidx.lifecycle.Lifecycle

/**
 * Shows a page of the server's, or of Google's or Microsoft's, in a tab of the
 * person's own browser: where they are signed in to what they are signed in
 * to anywhere, and where Envelope sees nothing of what they type.
 */
internal class Browser(private val app: AppCompatActivity) {
    private companion object {
        const val GROUND = 0xFF0A0A0A.toInt()

        /** For how long somebody is back in Envelope before it waits no more. What comes later is not lost either. */
        const val MOMENT = 500L
    }

    private var back: Uri? = null
    private var done: ((String?) -> Unit)? = null

    /** The page is gone, as far as Android or the browser knows. */
    private var gone = false
    private val hand = Handler(Looper.getMainLooper())
    private val giveUp = Runnable { over(null) }

    private val tab = app.activityResultRegistry.register(
        "envelope.visit", AuthTabIntent.AuthenticateUserResultContract()
    ) { result ->
        if (result.resultCode == AuthTabIntent.RESULT_OK) over(result.resultUri?.toString())
        else gone()
    }

    fun visit(url: String, back: String, done: (String?) -> Unit) {
        over(null)
        this.back = back.toUri()
        this.done = done
        // The page that asks somebody to sign in is dark, whatever the phone is.
        val night = AuthTabColorSchemeParams.Builder()
            .setToolbarColor(GROUND).setNavigationBarColor(GROUND).build()
        val page = AuthTabIntent.Builder()
            .setColorScheme(CustomTabsIntent.COLOR_SCHEME_DARK)
            .setDefaultColorSchemeParams(night)
            .build()
        page.intent.setPackage(browser())
        try {
            page.launch(tab, url.toUri(), this.back!!.scheme!!)
        } catch (_: ActivityNotFoundException) {
            if (open(url)) gone() else over(null)
        }
    }

    /**
     * Which browser shows it: the person's own, or else another one that has such tabs. It has to be named, because
     * other apps take links as well. Envelope's own web app on the home screen takes all of the server's, and the page
     * is then in no tab of this app's: Android says at once that it is over.
     */
    private fun browser(): String? {
        val tabs = Intent(CustomTabsService.ACTION_CUSTOM_TABS_CONNECTION)
        val have = app.packageManager.queryIntentServices(tabs, 0).map { it.serviceInfo.packageName }
        return CustomTabsClient.getPackageName(app, have)
    }

    /**
     * The tab is closed, it seems. A browser that knows no such tabs says the same just before it comes back with a
     * link, and where another app shows the page, Android says it while that opens. So it is only the end of it once
     * somebody is back in Envelope, and there is no link.
     */
    private fun gone() {
        gone = true
        if (app.lifecycle.currentState == Lifecycle.State.RESUMED) resumed()
    }

    fun resumed() {
        if (gone && done != null) hand.postDelayed(giveUp, MOMENT)
    }

    fun paused() = hand.removeCallbacks(giveUp)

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
        gone = false
        paused()
        // Android has ended Envelope meanwhile, and with it whoever waited.
        if (done != null) done(address) else if (address != null) Ear.say("link", "link" to address)
    }

    fun open(url: String): Boolean = try {
        app.startActivity(Intent(Intent.ACTION_VIEW, url.toUri()))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }
}
