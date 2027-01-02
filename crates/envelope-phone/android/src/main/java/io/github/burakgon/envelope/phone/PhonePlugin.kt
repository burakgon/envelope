package io.github.burakgon.envelope.phone

import android.app.Activity
import android.content.ContentResolver
import android.content.Intent
import android.net.Uri
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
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
internal class AskArgs {
    var again = false
}

@InvokeArg
internal class PushArgs {
    var key: String? = null
    var server = ""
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
internal class LaterArgs {
    var file: String? = null
}

@InvokeArg
internal class TouchArgs {
    lateinit var kind: String
}

@InvokeArg
internal class BackArgs {
    var leads = false
}

@InvokeArg
internal class DressArgs {
    var dark = false
    var auto = true
    var night = false
}

/**
 * What the shell asks of the phone, by the names it has in lib.rs, and what
 * the interface asks of it directly.
 */
@TauriPlugin
class PhonePlugin(private val activity: Activity) : Plugin(activity) {
    private val app = activity as AppCompatActivity
    private val page = Page(app)
    private val back = Back(app)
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
        back.load(webView)
        reach.watch()
        Newer.forget(app)
        app.lifecycle.addObserver(looks)
    }

    /**
     * Whether somebody looks. Envelope is often in front before this plugin is there, and Tauri tells it only of what
     * comes afterwards: whoever watches the window itself hears of that, too.
     */
    private val looks = object : DefaultLifecycleObserver {
        override fun onResume(owner: LifecycleOwner) {
            page.resumed()
            browser.resumed()
            Notices.takeBack(app, listOf(Newer.ABOUT))
            Ear.look(true)
        }

        override fun onPause(owner: LifecycleOwner) {
            page.paused()
            browser.paused()
            Ear.look(false)
        }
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
            link?.scheme == "mailto" || shared != null -> Ear.say(
                "shared",
                "letter" to letter(intent),
                "files" to JSArray(shared.orEmpty().map(Uri::toString)),
            )
            // A calendar, or what a page came back with when nobody waited for it.
            link != null -> Ear.say("link", "link" to link.toString())
            else -> return
        }
        // Once is enough: turned round, the window has the same again.
        intent.action = Intent.ACTION_MAIN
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
    fun mayNotify(invoke: Invoke) {
        invoke.resolve(JSObject().put("may", notices.may()))
    }

    @Command
    fun askToNotify(invoke: Invoke) {
        notices.ask(invoke.parseArgs(AskArgs::class.java).again) { yes ->
            invoke.resolve(JSObject().put("yes", yes))
        }
    }

    @Command
    fun notifySettings(invoke: Invoke) {
        notices.settings()
        invoke.resolve()
    }

    @Command
    fun sorts(invoke: Invoke) {
        Notices.name(app, invoke.parseArgs(SortsArgs::class.java).sorts.toList())
        invoke.resolve()
    }

    @Command
    fun notify(invoke: Invoke) {
        Notices.show(app, invoke.parseArgs(Note::class.java))
        invoke.resolve()
    }

    @Command
    fun notified(invoke: Invoke) {
        invoke.resolve(JSObject().put("about", JSArray(Notices.shown(app))))
    }

    @Command
    fun unnotify(invoke: Invoke) {
        Notices.takeBack(app, invoke.parseArgs(AboutArgs::class.java).about.toList())
        invoke.resolve()
    }

    /** Android counts the notifications there are. */
    @Command
    fun badge(invoke: Invoke) {
        invoke.resolve()
    }

    @Command
    fun push(invoke: Invoke) {
        val args = invoke.parseArgs(PushArgs::class.java)
        val key = args.key
        if (key != null) Post.begin(app, key, args.server) else Post.end(app)
        invoke.resolve()
    }

    @Command
    fun looked(invoke: Invoke) {
        invoke.resolve()
    }

    @Command
    fun mayUpdate(invoke: Invoke) {
        invoke.resolve(Newer.may(app))
    }

    /** Whoever still runs to hear the answer is still the one before. */
    @Command
    fun update(invoke: Invoke) {
        val file = File(invoke.parseArgs(FileArgs::class.java).file)
        thread {
            try {
                Newer.put(app, file) { why -> if (why == null) invoke.reject("Cancelled", "cancelled") else invoke.reject(why) }
            } catch (e: Exception) {
                invoke.reject(e.message ?: e.toString())
            }
        }
    }

    @Command
    fun updateLater(invoke: Invoke) {
        Newer.putLater(app, invoke.parseArgs(LaterArgs::class.java).file)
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
        page.dress(args.dark, args.auto, args.night)
        invoke.resolve()
    }

    @Command
    fun shaped(invoke: Invoke) {
        page.shaped { invoke.resolve(it) }
    }

    /** Whether a step back leads somewhere in Envelope. */
    @Command
    fun back(invoke: Invoke) {
        back.leads(invoke.parseArgs(BackArgs::class.java).leads)
        invoke.resolve()
    }

    /** There is something to see. */
    @Command
    fun shown(invoke: Invoke) {
        Curtain.up()
        invoke.resolve()
    }
}
