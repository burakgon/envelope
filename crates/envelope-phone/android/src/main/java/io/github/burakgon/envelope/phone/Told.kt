package io.github.burakgon.envelope.phone

import android.app.NotificationManager
import android.content.Context
import android.text.format.DateFormat
import androidx.core.app.NotificationManagerCompat
import org.json.JSONArray
import org.json.JSONObject
import java.util.Date
import kotlin.math.floor
import kotlin.math.roundToLong

/** So many subjects stand in one notification. */
private const val LINES = 4

/**
 * The notification for what the server sends (crates/envelope-rooms/ROUTES.md
 * has the forms), as the shell writes its own (notify.rs), and known by the
 * same `about`. Null for what this version does not know.
 */
internal fun told(context: Context, push: JSONObject): Note? {
    val words = Words(context)
    val note = when (push.optString("type")) {
        "newMail" -> newMail(context, words, push)
        "followUp" -> Note().apply {
            title = words.say("notify.noReply", "No reply yet")
            line = push.getString("subject")
            text = words.say("notify.followUp", "Follow up on this conversation?")
            about = JSONObject().put("followUp", push.getLong("threadId")).toString()
            sort = "mail"
        }

        "taskDue" -> Note().apply {
            val late = minutes(System.currentTimeMillis() - push.getLong("dueAt"))
            title = push.getString("title")
            text = if (late < 1) words.say("task.dueNow", "Due now")
            else words.say("task.overdue", "Overdue by {minutes} min", "minutes" to late)
            about = JSONObject().put("task", push.getLong("taskId")).toString()
            sort = "tasks"
            buttons = arrayOf(button("complete", words.say("task.complete", "Mark as Done")))
        }

        "reminder" -> Note().apply {
            val start = push.getLong("start")
            val event = JSONObject().put("id", push.getLong("eventId")).put("start", start)
            title = push.getString("title")
            text = listOf(until(context, words, start), push.text("location"))
                .filter { it.isNotEmpty() }.joinToString(" · ")
            about = JSONObject().put("event", event).toString()
            sort = "calendar"
        }

        "sendFailed" -> Note().apply {
            title = words.say("notify.notSent", "Message not sent")
            text = push.getString("error")
            about = "\"envelope\""
            sort = "envelope"
        }

        "sendUnclear" -> Note().apply {
            title = words.say("notify.unclear", "Message may not have been sent")
            line = push.text("subject").ifEmpty { null }
            text = words.say("notify.unclearText", "Look in Sent before you send it again.")
            about = "\"envelope\""
            sort = "envelope"
        }

        else -> null
    } ?: return null
    note.sound = !push.optBoolean("silent")
    note.at = push.optLong("at")
    note.slip = push.text("slip").ifEmpty { null }
    // Without a slip nobody would do what they say.
    if (note.slip == null) note.buttons = emptyArray()
    return note
}

/**
 * Takes back what nobody needs any more: it was read on another device, or is
 * done. What came later than this was said stays, and `note` takes the place
 * of the one before by itself.
 */
internal fun takeBack(context: Context, push: JSONObject, note: Note?) {
    val gone = gone(push)
    if (gone.isEmpty()) return
    val at = push.getLong("at")
    val old = NotificationManagerCompat.from(context).activeNotifications
        .filter { it.tag in gone && it.tag != note?.about && it.notification.`when` <= at }
    Notices.takeBack(context, old.map { it.tag })
}

private fun gone(push: JSONObject): Set<String> {
    val all = push.optJSONArray("gone") ?: return emptySet()
    return (0 until all.length()).mapTo(HashSet()) { all.getString(it) }
}

private fun newMail(context: Context, words: Words, push: JSONObject): Note? {
    val threads = push.getJSONArray("threads")
    val first = threads.optJSONObject(0) ?: return null
    if (push.getInt("count") == 1) return Note().apply {
        title = first.getString("from")
        line = first.text("subject").ifEmpty { null }
        text = first.text("snippet")
        about = JSONObject().put("mail", first.getLong("id")).toString()
        sort = "mail"
        face = Face(title, first.text("email").ifEmpty { title }, first.optBoolean("machine"))
        buttons = arrayOf(
            button("archive", words.say("notify.archive", "Archive")),
            button("read", words.say("notify.markRead", "Mark as Read")),
        )
    }
    return Note().apply {
        about = JSONObject().put("mail", JSONObject.NULL).toString()
        // Those of a moment ago that nobody has looked at yet are counted in.
        val before = context.getSystemService(NotificationManager::class.java)
            .activeNotifications.firstOrNull { it.tag == about && about !in gone(push) }
            ?.notification?.extras
        val subjects = (0 until threads.length()).map { threads.getJSONObject(it).text("subject") } +
            before?.getStringArray(Note.SUBJECTS).orEmpty()
        count = push.getInt("count") + (before?.getInt(Note.COUNT) ?: 0)
        lines = subjects.take(LINES).toTypedArray()
        title = words.say("notify.newMessages", "{count} new messages", "count" to count)
        text = lines.joinToString("\n") { "• $it" }
        sort = "mail"
    }
}

private fun button(action: String, text: String) = Button().also {
    it.action = action
    it.text = text
}

/** A text that may be missing. */
private fun JSONObject.text(name: String): String = if (isNull(name)) "" else optString(name).trim()

private fun minutes(ms: Long): Long = floor(ms / 60_000.0).toLong()

private fun until(context: Context, words: Words, start: Long): String {
    // It was on its way for a moment: of ten minutes, nine and a bit are left.
    val minutes = ((start - System.currentTimeMillis()) / 60_000.0).roundToLong()
    return when {
        // It came late, to a phone that was off: when it began, not "now".
        minutes < -5 -> DateFormat.getTimeFormat(context).format(Date(start))
        minutes <= 0 -> words.say("reminder.now", "Starting now")
        minutes == 1L -> words.say("reminder.inOneMinute", "In 1 minute")
        minutes < 60 -> words.say("reminder.inMinutes", "In {minutes} minutes", "minutes" to minutes)
        minutes % 60 == 0L -> words.say("reminder.inWholeHours", "In {hours} h", "hours" to minutes / 60)
        else -> words.say(
            "reminder.inHours", "In {hours} h {minutes} min", "hours" to minutes / 60, "minutes" to minutes % 60
        )
    }
}
