package io.github.burakgon.envelope.phone

import android.app.Activity
import android.os.SystemClock
import android.view.animation.PathInterpolator
import androidx.core.splashscreen.SplashScreen.Companion.installSplashScreen

/**
 * What the phone shows while Envelope starts: its icon, which stays until
 * there is an interface to see, and then opens onto it.
 */
object Curtain {
    /** Whoever waits for so long would rather see that something is wrong. */
    private const val LONGEST = 5_000L
    private var down = true

    /** Before the window is made. */
    fun over(app: Activity) {
        val since = SystemClock.uptimeMillis()
        val screen = app.installSplashScreen()
        screen.setKeepOnScreenCondition { down && SystemClock.uptimeMillis() - since < LONGEST }
        screen.setOnExitAnimationListener { gone ->
            down = false
            val way = PathInterpolator(.2f, .8f, .2f, 1f)
            gone.iconView.animate().scaleX(1.12f).scaleY(1.12f).alpha(0f)
                .setDuration(220).setInterpolator(way)
            gone.view.animate().alpha(0f)
                .setStartDelay(40).setDuration(240).setInterpolator(way)
                .withEndAction(gone::remove)
        }
    }

    internal fun up() {
        down = false
    }
}
