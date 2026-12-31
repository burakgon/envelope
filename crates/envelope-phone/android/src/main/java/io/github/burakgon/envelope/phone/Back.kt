package io.github.burakgon.envelope.phone

import android.os.Build
import android.webkit.WebView
import android.window.OnBackInvokedDispatcher
import android.window.SystemOnBackInvokedCallbacks
import androidx.activity.BackEventCompat
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import app.tauri.plugin.JSObject

/**
 * Android's own way back: its button, and its gesture from the edge of the
 * screen. As long as there is a step to go back in Envelope, the interface
 * hears of the gesture from its beginning, and shows where it leads. From the
 * inbox it leads out of the app, which stays as it is behind the others.
 */
internal class Back(private val app: AppCompatActivity) {
    private var web: WebView? = null

    private val steps = object : OnBackPressedCallback(false) {
        override fun handleOnBackStarted(backEvent: BackEventCompat) = tell("moves", backEvent)
        override fun handleOnBackProgressed(backEvent: BackEventCompat) = tell("moves", backEvent)
        override fun handleOnBackCancelled() = tell("stays")
        override fun handleOnBackPressed() = tell("goes")
    }

    init {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            // Android shows then what is behind the app while the finger is still on its way.
            app.onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                SystemOnBackInvokedCallbacks.moveTaskToBackCallback(app),
            )
        } else {
            app.onBackPressedDispatcher.addCallback(app, object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    app.moveTaskToBack(true)
                }
            })
        }
        app.onBackPressedDispatcher.addCallback(app, steps)
    }

    fun load(web: WebView) {
        this.web = web
    }

    /** Whether there is a step to go back. */
    fun leads(yes: Boolean) {
        steps.isEnabled = yes
    }

    /** `Back` of the interface (src/lib/native.ts). */
    private fun tell(how: String, event: BackEventCompat? = null) {
        val said = JSObject().put("how", how)
        if (event != null) {
            said.put("far", event.progress.toDouble())
            said.put("side", if (event.swipeEdge == BackEventCompat.EDGE_RIGHT) -1 else 1)
        }
        web?.evaluateJavascript("window.onback?.($said)", null)
    }
}
