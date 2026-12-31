package io.github.burakgon.envelope.phone

import android.Manifest
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.tauri.annotation.InvokeArg

@InvokeArg
internal class Button {
    lateinit var action: String
    lateinit var text: String
}

@InvokeArg
internal class Note {
    lateinit var title: String
    var line: String? = null
    lateinit var text: String
    var sound = false
    lateinit var about: String
    lateinit var sort: String
    var buttons: Array<Button> = emptyArray()
}

@InvokeArg
internal class Sort {
    lateinit var id: String
    lateinit var name: String
}

/** Notifications. */
internal class Notices(private val app: AppCompatActivity) {
    private val all = NotificationManagerCompat.from(app)
    private val asked = app.activityResultRegistry.register(
        "envelope.notify", RequestPermission()
    ) { }

    fun ask() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (!allowed(app)) asked.launch(Manifest.permission.POST_NOTIFICATIONS)
    }

    /** The person finds them by these names in the settings of the phone. */
    fun name(sorts: List<Sort>) {
        all.createNotificationChannelsCompat(sorts.map {
            NotificationChannelCompat.Builder(it.id, NotificationManagerCompat.IMPORTANCE_HIGH)
                .setName(it.name)
                .build()
        })
    }

    fun show(note: Note) {
        if (!allowed(app)) return
        if (all.getNotificationChannelCompat(note.sort) == null) {
            name(listOf(Sort().apply { id = note.sort; name = note.sort }))
        }
        val text = listOfNotNull(note.line, note.text).joinToString("\n")
        val built = NotificationCompat.Builder(app, note.sort)
            .setSmallIcon(R.drawable.ic_note)
            .setContentTitle(note.title)
            .setContentText(note.line ?: note.text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setContentIntent(opens(note.about))
            .setSilent(!note.sound)
            .setAutoCancel(true)
        for (button in note.buttons) {
            built.addAction(0, button.text, presses(note.about, button.action))
        }
        @Suppress("MissingPermission") // it is `allowed`
        all.notify(note.about, 0, built.build())
    }

    fun takeBack(about: List<String>) = about.forEach { all.cancel(it, 0) }

    private fun opens(about: String): PendingIntent = PendingIntent.getActivity(
        app, about.hashCode(),
        Intent(app, app.javaClass)
            .setAction("envelope.open")
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            .putExtra(ABOUT, about),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    private fun presses(about: String, action: String): PendingIntent = PendingIntent.getBroadcast(
        app, "$action $about".hashCode(),
        Intent(app, PressedReceiver::class.java)
            .setAction(action)
            .putExtra(ABOUT, about),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
    )

    companion object {
        const val ABOUT = "about"

        fun allowed(context: Context) =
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
        NotificationManagerCompat.from(context).cancel(about, 0)
        Ear.say("pressed", "about" to about, "action" to intent.action)
    }
}
