package io.github.burakgon.envelope.phone

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import kotlin.concurrent.thread

@InvokeArg
internal class ListenArgs {
    lateinit var to: Channel
}

@InvokeArg
internal class VisitArgs {
    lateinit var url: String
    lateinit var back: String
}

@InvokeArg
internal class OpenArgs {
    lateinit var url: String
}

@InvokeArg
internal class FileArgs {
    lateinit var file: String
    var mime: String? = null
}

@InvokeArg
internal class KeepArgs {
    var files: Array<String> = emptyArray()
}

@InvokeArg
internal class FetchArgs {
    lateinit var url: String
    lateinit var to: String
}

@InvokeArg
internal class SortsArgs {
    var sorts: Array<Sort> = emptyArray()
}

@InvokeArg
internal class AboutArgs {
    var about: Array<String> = emptyArray()
}

@InvokeArg
internal class TextArgs {
    lateinit var text: String
}

@InvokeArg
internal class LookedArgs {
    var turn = 0
}

@InvokeArg
internal class TouchArgs {
    lateinit var kind: String
}

@InvokeArg
internal class DressArgs {
    var dark = false
    var auto = true
}

/**
 * What the shell asks of the phone, by the names it has in lib.rs, and what
 * the interface asks of it directly.
 */
@TauriPlugin
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
    private val app = activity as AppCompatActivity
    private val page = Page(app)
    private val browser = Browser(app)
    private val files = Files(app)
    private val notices = Notices(app)
    private val reach = Reach(app)

    init {
        Trust.begin(app.applicationContext)
        given(app.intent)
    }

    override fun load(webView: WebView) {
        page.load(webView)
        reach.watch()
    }

    override fun onNewIntent(intent: Intent) {
        if (!browser.cameBack(intent)) given(intent)
    }

    /** What the app was opened with: a notification, a link, a file, or what another app shares. */
    private fun given(intent: Intent) {
        val about = intent.getStringExtra(Notices.ABOUT)
        if (about != null) {
            intent.removeExtra(Notices.ABOUT)
            return Ear.say("pressed", "about" to about, "action" to "")
        }
        // Among the apps that were used last, the window still has what it once came with.
        if (intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0) return
        val action = intent.action
        val link = intent.data?.takeIf { action == Intent.ACTION_VIEW || action == Intent.ACTION_SENDTO }
        val shared = shared(intent)
        when {
            link?.scheme == ContentResolver.SCHEME_CONTENT -> Ear.say("file", "file" to link.toString())
            link?.scheme in setOf("webcal", "webcals") -> Ear.say("link", "link" to link.toString())
            link?.scheme == "mailto" || shared != null -> Ear.say(
                "shared",
                "letter" to letter(intent),
                "files" to JSArray(shared.orEmpty().map(Uri::toString)),
            )
            else -> return
        }
        // Once is enough: turned round, the window has the same again.
        intent.action = Intent.ACTION_MAIN
    }

    override fun onResume() {
        page.resumed()
        Ear.say("front", "yes" to true)
    }

    override fun onPause() {
        page.paused()
        Ear.say("front", "yes" to false)
    }

    // ----- what the shell asks

    @Command
    fun listen(invoke: Invoke) {
        Ear.speakTo(invoke.parseArgs(ListenArgs::class.java).to)
        invoke.resolve()
    }

    @Command
    fun name(invoke: Invoke) {
        invoke.resolve(JSObject().put("name", nameOf(app)))
    }

    @Command
    fun visit(invoke: Invoke) {
        val args = invoke.parseArgs(VisitArgs::class.java)
        browser.visit(args.url, args.back) { address ->
            if (address != null) invoke.resolve(JSObject().put("address", address))
            else invoke.reject("Cancelled", "cancelled")
        }
    }

    @Command
    fun leave(invoke: Invoke) {
        browser.leave()
        invoke.resolve()
    }

    @Command
    fun open(invoke: Invoke) {
        val url = invoke.parseArgs(OpenArgs::class.java).url
        if (browser.open(url)) invoke.resolve()
        else invoke.reject("No app on this phone opens this.")
    }

    @Command
    fun show(invoke: Invoke) {
        val args = invoke.parseArgs(FileArgs::class.java)
        if (files.show(args.file, args.mime)) invoke.resolve()
        else invoke.reject("No app on this phone opens this.")
    }

    @Command
    fun keep(invoke: Invoke) {
        val all = invoke.parseArgs(KeepArgs::class.java).files.map(::File)
        files.keep(all) { kept, why ->
            if (why != null) invoke.reject(why)
            else invoke.resolve(JSObject().put("kept", kept))
        }
    }

    @Command
    fun fetch(invoke: Invoke) {
        val args = invoke.parseArgs(FetchArgs::class.java)
        apart(invoke) {
            JSObject().put("file", files.fetch(Uri.parse(args.url), File(args.to)).path)
        }
    }

    @Command
    fun askToNotify(invoke: Invoke) {
        notices.ask()
        invoke.resolve()
    }

    @Command
    fun sorts(invoke: Invoke) {
        notices.name(invoke.parseArgs(SortsArgs::class.java).sorts.toList())
        invoke.resolve()
    }

    @Command
    fun notify(invoke: Invoke) {
        notices.show(invoke.parseArgs(Note::class.java))
        invoke.resolve()
    }

    @Command
    fun unnotify(invoke: Invoke) {
        notices.takeBack(invoke.parseArgs(AboutArgs::class.java).about.toList())
        invoke.resolve()
    }

    /** Android counts the notifications there are. */
    @Command
    fun badge(invoke: Invoke) {
        invoke.resolve()
    }

    @Command
    fun push(invoke: Invoke) {
        invoke.resolve()
    }

    @Command
    fun looked(invoke: Invoke) {
        invoke.resolve()
    }

    @Command
    fun seal(invoke: Invoke) {
        val text = invoke.parseArgs(TextArgs::class.java).text
        apart(invoke) { JSObject().put("text", Secrets.seal(text)) }
    }

    @Command
    fun unseal(invoke: Invoke) {
        val text = invoke.parseArgs(TextArgs::class.java).text
        apart(invoke) { JSObject().put("text", Secrets.open(text)) }
    }

    /** Does what takes a moment where nobody waits for it. */
    private fun apart(invoke: Invoke, work: () -> JSObject) {
        thread {
            try {
                invoke.resolve(work())
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    // ----- what the interface asks

    @Command
    fun touch(invoke: Invoke) {
        page.touch(invoke.parseArgs(TouchArgs::class.java).kind)
        invoke.resolve()
    }

    @Command
    fun dress(invoke: Invoke) {
        val args = invoke.parseArgs(DressArgs::class.java)
        page.dress(args.dark, args.auto)
        invoke.resolve()
    }

    @Command
    fun shaped(invoke: Invoke) {
        page.shaped { invoke.resolve(it) }
    }

    /** There is something to see. */
    @Command
    fun shown(invoke: Invoke) {
        Curtain.up()
        invoke.resolve()
    }
}
