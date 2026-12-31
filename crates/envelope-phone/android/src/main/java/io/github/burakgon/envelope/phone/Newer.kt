package io.github.burakgon.envelope.phone

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.content.pm.PackageInstaller.SessionParams
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.os.Build
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.PendingIntentCompat
import androidx.core.content.IntentCompat
import androidx.core.content.edit
import androidx.work.ExistingWorkPolicy
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import app.tauri.plugin.JSObject
import java.io.File
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Newer versions of Envelope, where no shop brings them: Android puts one in the place of this one, which ends then. It
 * asks the person first, until they have let Envelope do that. From then on it goes without a word, while nobody looks.
 */
internal object Newer {
    /** What the notification is known by that says that it is there. */
    const val ABOUT = "newer"
    private const val KEPT = "envelope.newer"
    private const val ASKED = "asked"
    private const val WORK = "envelope.newer"

    /** So long nobody has to have looked: they may only have gone to choose a file, or to sign in. */
    private const val MINUTES = 15L

    /** These see to newer versions of what they have brought. */
    private val SHOPS = setOf(
        "com.android.vending",
        "com.amazon.venezia",
        "com.sec.android.app.samsungapps",
        "dev.imranr.obtainium",
        "dev.imranr.obtainium.fdroid",
        "org.fdroid.basic",
        "org.fdroid.fdroid",
    )

    private var hears: ((Intent) -> Unit)? = null

    fun may(context: Context): JSObject {
        val itself = isItself(context)
        val networks = context.getSystemService(ConnectivityManager::class.java)
        return JSObject()
            .put("itself", itself)
            .put("quietly", itself && isLet(context))
            .put("free", !networks.isActiveNetworkMetered)
            .put("system", Build.VERSION.SDK_INT)
    }

    /** Whether nobody else sees to newer versions. What is made for a shop does not even ask for the permission. */
    private fun isItself(context: Context): Boolean {
        val (packages, us) = context.packageManager to context.packageName
        val asks = packages.getPackageInfo(us, PackageManager.GET_PERMISSIONS).requestedPermissions.orEmpty()
        if (Manifest.permission.REQUEST_INSTALL_PACKAGES !in asks) return false
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            @Suppress("DEPRECATION")
            return packages.getInstallerPackageName(us) !in SHOPS
        }
        val source = packages.getInstallSourceInfo(us)
        val shop = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            source.packageSource == PackageInstaller.PACKAGE_SOURCE_STORE
        return !shop && source.installingPackageName !in SHOPS
    }

    /** Whether Android would ask nobody. */
    private fun isLet(context: Context) =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && context.packageManager.canRequestPackageInstalls()

    /** Puts it there now, as the person asks. `then` hears why not, or null where they thought better of it. */
    fun put(app: AppCompatActivity, file: File, then: (String?) -> Unit) {
        kept(app).edit(commit = true) { putBoolean(ASKED, true) }
        give(app, file) { said ->
            val page = question(said)
            if (page != null) return@give app.startActivity(page)
            forget(app)
            then(if (thoughtBetter(said)) null else why(said))
        }
    }

    /** Puts it there while nobody looks, or no more if there is no `file`. */
    fun putLater(context: Context, file: String?) {
        val works = WorkManager.getInstance(context)
        if (file == null) {
            works.cancelUniqueWork(WORK)
            return
        }
        val work = OneTimeWorkRequestBuilder<NewerWorker>()
            .setInitialDelay(MINUTES, TimeUnit.MINUTES)
            .setInputData(workDataOf(NewerWorker.FILE to file))
        works.enqueueUniqueWork(WORK, ExistingWorkPolicy.REPLACE, work.build())
    }

    /** Whether nobody would notice. What Envelope has to say to the person at the moment would go with it. */
    fun goesUnseen(context: Context, file: File): Boolean =
        !Ear.front && isItself(context) && isLet(context) && Notices.shown(context).isEmpty() && isNewer(context, file)

    private fun isNewer(context: Context, file: File): Boolean {
        val packages = context.packageManager
        val it = packages.getPackageArchiveInfo(file.path, 0) ?: return false
        return it.longVersionCode > packages.getPackageInfo(context.packageName, 0).longVersionCode
    }

    /** Does it. Whoever still runs afterwards is still the one before. */
    fun putUnseen(context: Context, file: File) {
        val end = CountDownLatch(1)
        give(context, file) { end.countDown() }
        end.await(2, TimeUnit.MINUTES)
        // Android wants to ask after all, and nobody is there.
        abandon(context)
    }

    private fun give(context: Context, file: File, says: (Intent) -> Unit) {
        abandon(context)
        val how = SessionParams(SessionParams.MODE_FULL_INSTALL)
        how.setAppPackageName(context.packageName)
        how.setSize(file.length())
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            how.setRequireUserAction(SessionParams.USER_ACTION_NOT_REQUIRED)
        }
        val packages = context.packageManager.packageInstaller
        val id = packages.createSession(how)
        packages.openSession(id).use { session ->
            session.openWrite("envelope", 0, file.length()).use { out ->
                file.inputStream().use { it.copyTo(out) }
                session.fsync(out)
            }
            hears = says
            val back = Intent(context, NewerReceiver::class.java)
            session.commit(PendingIntentCompat.getBroadcast(context, id, back, 0, true)!!.intentSender)
        }
    }

    /** Those that never came to an end. */
    private fun abandon(context: Context) {
        val packages = context.packageManager.packageInstaller
        for (session in packages.mySessions) try {
            packages.abandonSession(session.sessionId)
        } catch (_: SecurityException) {
            // It has come to one meanwhile.
        }
    }

    /** What Android says of it. */
    fun said(what: Intent) = hears?.invoke(what)

    /** What Android wants to ask the person. */
    private fun question(said: Intent): Intent? =
        if (status(said) != PackageInstaller.STATUS_PENDING_USER_ACTION) null
        else IntentCompat.getParcelableExtra(said, Intent.EXTRA_INTENT, Intent::class.java)

    /** Whoever has made it can be unknown to Android, too: then nobody has thought better of it. */
    private fun thoughtBetter(said: Intent) = status(said) == PackageInstaller.STATUS_FAILURE_ABORTED &&
        !said.hasExtra("android.content.pm.extra.DEVELOPER_VERIFICATION_FAILURE_REASON")

    private fun why(said: Intent): String =
        if (status(said) == PackageInstaller.STATUS_FAILURE_STORAGE) "there is not enough room on this phone"
        else said.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE) ?: "Android did not take it"

    private fun status(said: Intent) =
        said.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)

    /** This is the newer one now. Whoever has asked for it was sent away for it, and can come back. */
    fun came(context: Context) {
        putLater(context, null)
        if (!kept(context).getBoolean(ASKED, false)) return
        forget(context)
        val version = context.packageManager.getPackageInfo(context.packageName, 0).versionName.orEmpty()
        val words = Words(context)
        Notices.show(context, Note().apply {
            title = words.say("update.done", "Envelope was updated to {version}", "version" to version)
            text = words.say("update.open", "Tap to open")
            about = ABOUT
            sort = "envelope"
        })
    }

    fun forget(context: Context) = kept(context).edit { clear() }

    private fun kept(context: Context) = context.getSharedPreferences(KEPT, Context.MODE_PRIVATE)
}

/** Hears from Android how it goes, and that this is the newer one. */
class NewerReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) Newer.came(context) else Newer.said(intent)
    }
}

/** Comes when nobody has looked at Envelope for a while. */
internal class NewerWorker(context: Context, with: WorkerParameters) : Worker(context, with) {
    override fun doWork(): Result {
        val file = File(inputData.getString(FILE) ?: return Result.failure())
        // Otherwise it comes again after the next time that somebody has looked.
        if (Newer.goesUnseen(applicationContext, file)) Newer.putUnseen(applicationContext, file)
        return Result.success()
    }

    companion object {
        const val FILE = "file"
    }
}
