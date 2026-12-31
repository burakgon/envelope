package io.github.burakgon.envelope.phone

import android.Manifest
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import androidx.core.content.edit
import androidx.work.Constraints
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.OutOfQuotaPolicy
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import app.tauri.annotation.InvokeArg
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL

@InvokeArg
internal class Button {
    lateinit var action: String
    lateinit var text: String
}

/** Somebody to show with it. */
internal class Face(val name: String, val address: String, val machine: Boolean)

@InvokeArg
internal class Note {
    lateinit var title: String
    var line: String? = null
    lateinit var text: String
    var sound = false
    lateinit var about: String
    lateinit var sort: String
    var buttons: Array<Button> = emptyArray()

    /** What the server says more than the shell: when it was, and from whom. */
    var at = 0L
    var face: Face? = null

    /** Lets the buttons do what they say where Envelope does not run. */
    var slip: String? = null

    /** Of several messages: how many, and the subjects of the first. */
    var count = 0
    var lines: Array<String> = emptyArray()

    companion object {
        const val COUNT = "envelope.count"
        const val SUBJECTS = "envelope.subjects"
    }
}

@InvokeArg
internal class Sort {
    lateinit var id: String
    lateinit var name: String
}

/** Notifications. */
internal class Notices(private val app: AppCompatActivity) {
    private var answered: ((Boolean) -> Unit)? = null
    private val asked = app.activityResultRegistry.register(
        "envelope.notify", RequestPermission()
    ) { yes ->
        answered?.invoke(yes)
        answered = null
    }

    /**
     * Whether Envelope may show them: "yes", "no", or "unasked" where the
     * phone would still ask the person. It asks twice at the most.
     */
    fun may(): String = when {
        NotificationManagerCompat.from(app).areNotificationsEnabled() -> "yes"
        Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || granted(app) -> "no"
        !kept().getBoolean(ASKED, false) -> "unasked"
        app.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) -> "unasked"
        else -> "no"
    }

    /** Asks the person, where the phone lets Envelope ask. `again`: also after a no. */
    fun ask(again: Boolean, then: (Boolean) -> Unit) {
        val may = may()
        val before = kept().getBoolean(ASKED, false)
        if (may != "unasked" || Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || (before && !again)) {
            return then(may == "yes")
        }
        kept().edit { putBoolean(ASKED, true) }
        answered = then
        asked.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    /** Where the phone lets the person say it. */
    fun settings() {
        val page = Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS)
            .putExtra(Settings.EXTRA_APP_PACKAGE, app.packageName)
        app.startActivity(page)
    }

    private fun kept() = app.getSharedPreferences("envelope.notices", Context.MODE_PRIVATE)

    companion object {
        const val ABOUT = "about"
        private const val ASKED = "asked"

        /** What there is to see at the moment, by what each is about. */
        fun shown(context: Context): List<String> =
            NotificationManagerCompat.from(context).activeNotifications.mapNotNull { it.tag }

        fun takeBack(context: Context, about: List<String>) =
            about.forEach { NotificationManagerCompat.from(context).cancel(it, 0) }

        /** The person finds them by these names in the settings of the phone. */
        fun name(context: Context, sorts: List<Sort>) {
            NotificationManagerCompat.from(context).createNotificationChannelsCompat(sorts.map {
                NotificationChannelCompat.Builder(it.id, NotificationManagerCompat.IMPORTANCE_HIGH)
                    .setName(it.name)
                    .build()
            })
        }

        /** Also where Envelope does not run. */
        fun show(context: Context, note: Note) {
            if (!granted(context)) return
            val all = NotificationManagerCompat.from(context)
            if (all.getNotificationChannelCompat(note.sort) == null) {
                name(context, listOf(Sort().apply { id = note.sort; name = note.sort }))
            }
            val text = listOfNotNull(note.line, note.text.ifEmpty { null }).joinToString("\n")
            val built = NotificationCompat.Builder(context, note.sort)
                .setSmallIcon(R.drawable.ic_note)
                .setContentTitle(note.title)
                .setContentText(note.line ?: note.lines.joinToString(" · ").ifEmpty { note.text })
                .setStyle(NotificationCompat.BigTextStyle().bigText(text))
                .setCategory(
                    when (note.sort) {
                        "mail" -> NotificationCompat.CATEGORY_EMAIL
                        "envelope" -> NotificationCompat.CATEGORY_ERROR
                        else -> NotificationCompat.CATEGORY_REMINDER
                    }
                )
                .setContentIntent(opens(context, note.about))
                .setSilent(!note.sound)
                .setAutoCancel(true)
            if (note.at > 0) built.setWhen(note.at).setShowWhen(true)
            note.face?.let { built.setLargeIcon(face(context, it.name, it.address, it.machine)) }
            if (note.count > 0) built.addExtras(Bundle().apply {
                putInt(Note.COUNT, note.count)
                putStringArray(Note.SUBJECTS, note.lines)
            })
            for (button in note.buttons) {
                built.addAction(0, button.text, presses(context, note, button.action))
            }
            @Suppress("MissingPermission") // it is `granted`
            all.notify(note.about, 0, built.build())
        }

        private fun opens(context: Context, about: String): PendingIntent = PendingIntent.getActivity(
            context, about.hashCode(),
            context.packageManager.getLaunchIntentForPackage(context.packageName)!!
                .setAction("envelope.open")
                .setPackage(null)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(ABOUT, about),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        private fun presses(context: Context, note: Note, action: String): PendingIntent =
            PendingIntent.getBroadcast(
                context, "$action ${note.about}".hashCode(),
                Intent(context, PressedReceiver::class.java)
                    .setAction(action)
                    .putExtra(ABOUT, note.about)
                    .putExtra(PressedWorker.SLIP, note.slip),
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
            )

        private fun granted(context: Context) =
            Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
                ContextCompat.checkSelfPermission(
                    context, Manifest.permission.POST_NOTIFICATIONS
                ) == PackageManager.PERMISSION_GRANTED
    }
}

/** A button of a notification was pressed. */
class PressedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val about = intent.getStringExtra(Notices.ABOUT) ?: return
        val action = intent.action ?: return
        NotificationManagerCompat.from(context).cancel(about, 0)
        val slip = intent.getStringExtra(PressedWorker.SLIP)
        if (slip != null) PressedWorker.begin(context, action, slip)
        else Ear.say("pressed", "about" to about, "action" to action)
    }
}

/**
 * Does what a button says, at the server that sent the notification, as soon
 * as there is a network. Envelope itself need not run for it.
 */
internal class PressedWorker(context: Context, with: WorkerParameters) : Worker(context, with) {
    override fun doWork(): Result {
        val server = Post.server(applicationContext) ?: return Result.failure()
        val url = URL("${server.trimEnd('/')}/api/push/act/${inputData.getString(ACTION)}")
        val asks = url.openConnection() as HttpURLConnection
        return try {
            asks.requestMethod = "POST"
            asks.connectTimeout = PATIENCE
            asks.readTimeout = PATIENCE
            asks.instanceFollowRedirects = false
            asks.doOutput = true
            asks.setFixedLengthStreamingMode(0)
            asks.setRequestProperty("Authorization", "Slip ${inputData.getString(SLIP)}")
            when (asks.responseCode) {
                in 200..299 -> Result.success()
                429, in 500..599 -> later()
                else -> Result.failure()
            }
        } catch (_: IOException) {
            later()
        } finally {
            asks.disconnect()
        }
    }

    private fun later() = if (runAttemptCount < OFTEN) Result.retry() else Result.failure()

    companion object {
        const val SLIP = "slip"
        private const val ACTION = "action"
        private const val PATIENCE = 20_000
        private const val OFTEN = 10

        fun begin(context: Context, action: String, slip: String) {
            val work = OneTimeWorkRequestBuilder<PressedWorker>()
                .setConstraints(Constraints(requiredNetworkType = NetworkType.CONNECTED))
                .setInputData(workDataOf(ACTION to action, SLIP to slip))
            // Before that, one that hurries has to show a notification of its own.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                work.setExpedited(OutOfQuotaPolicy.RUN_AS_NON_EXPEDITED_WORK_REQUEST)
            }
            WorkManager.getInstance(context).enqueue(work.build())
        }
    }
}
