package io.github.burakgon.envelope.phone

import android.app.UiModeManager
import android.graphics.Rect
import android.hardware.Sensor
import android.hardware.SensorEvent
import android.hardware.SensorEventListener
import android.hardware.SensorManager
import android.os.Build
import android.provider.Settings
import android.view.HapticFeedbackConstants
import android.view.View
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsAnimationCompat
import androidx.core.view.WindowInsetsAnimationCompat.Callback.DISPATCH_MODE_CONTINUE_ON_SUBTREE
import androidx.core.view.WindowInsetsCompat
import androidx.lifecycle.lifecycleScope
import androidx.window.layout.FoldingFeature
import androidx.window.layout.WindowInfoTracker
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import kotlinx.coroutines.launch

/**
 * The page that Envelope's interface is, and what it needs of the window
 * around it: its shape, which way it folds, what fingers feel.
 */
internal class Page(private val app: AppCompatActivity) {
    private var web: WebView? = null
    private var insets: WindowInsetsCompat? = null
    private var folds = emptyList<FoldingFeature>()
    private var angle: Float? = null
    private var last = ""
    private var told = false

    /** Whether the page is dark, once it has said so. */
    private var night: Boolean? = null

    /** How much of the page the keyboard covers. */
    private var covered = 0
    private val waiting = mutableListOf<(JSObject) -> Unit>()

    private val sensors = app.getSystemService(SensorManager::class.java)
    private val hinge = sensors?.getDefaultSensor(Sensor.TYPE_HINGE_ANGLE)
    private val feel = object : SensorEventListener {
        override fun onSensorChanged(event: SensorEvent) {
            angle = event.values[0].coerceIn(0f, 180f)
            look()
        }

        override fun onAccuracyChanged(sensor: Sensor, accuracy: Int) = Unit
    }

    fun load(web: WebView) {
        this.web = web
        web.overScrollMode = View.OVER_SCROLL_NEVER
        web.isVerticalScrollBarEnabled = false
        web.isHorizontalScrollBarEnabled = false
        // As many pictures a second as the screen can show, while something
        // moves. The system is thrifty with what it doesn't move itself.
        if (Build.VERSION.SDK_INT >= 35) {
            web.requestedFrameRate = View.REQUESTED_FRAME_RATE_CATEGORY_HIGH
        }
        // Text is as large as the interface says, which has a setting for it.
        web.settings.textZoom = 100
        // What is typed on a keyboard of one's own is for the page from the
        // start, before a finger was on it, and chooses nothing in it.
        web.settings.setNeedInitialFocus(false)
        web.requestFocus()
        ViewCompat.setOnApplyWindowInsetsListener(app.window.decorView) { view, now ->
            insets = now
            look()
            keyboard(now)
            ViewCompat.onApplyWindowInsets(view, now)
        }
        // With somebody who goes along with it, the keyboard takes its time.
        ViewCompat.setWindowInsetsAnimationCallback(
            app.window.decorView,
            object : WindowInsetsAnimationCompat.Callback(DISPATCH_MODE_CONTINUE_ON_SUBTREE) {
                override fun onProgress(
                    now: WindowInsetsCompat, all: List<WindowInsetsAnimationCompat>
                ) = now
            }
        )
        web.addOnLayoutChangeListener { _, _, _, _, _, _, _, _, _ -> look() }
        app.lifecycleScope.launch {
            WindowInfoTracker.getOrCreate(app).windowLayoutInfo(app).collect { info ->
                folds = info.displayFeatures.filterIsInstance<FoldingFeature>()
                look()
            }
        }
        // A phone that turns dark or light sets the bars anew, as it is itself.
        app.addOnConfigurationChangedListener { app.window.decorView.post(::bars) }
        ViewCompat.requestApplyInsets(app.window.decorView)
        look()
    }

    fun resumed() {
        if (hinge != null) sensors?.registerListener(feel, hinge, SensorManager.SENSOR_DELAY_GAME)
    }

    fun paused() {
        if (hinge != null) sensors?.unregisterListener(feel)
    }

    /** Gives the interface the shape of the window, once it has one. */
    fun shaped(then: (JSObject) -> Unit) {
        val shape = shape()
        if (shape == null) {
            waiting.add(then)
        } else {
            told = true
            last = shape.toString()
            then(shape)
        }
    }

    /** Says how the window is, if that is not how it was. */
    private fun look() {
        val shape = shape() ?: return
        for (then in waiting) {
            told = true
            last = shape.toString()
            then(shape)
        }
        waiting.clear()
        val text = shape.toString()
        if (!told || text == last) return
        last = text
        web?.evaluateJavascript("window.onshape?.($text)", null)
    }

    /**
     * The interface hears where the keyboard will be before it sets off, and
     * makes room together with it. The page itself knows only afterwards.
     */
    private fun keyboard(now: WindowInsetsCompat) {
        val high = now.getInsets(WindowInsetsCompat.Type.ime()).bottom
        if (high == covered) return
        covered = high
        val density = app.resources.displayMetrics.density.toDouble()
        web?.evaluateJavascript("window.onkeyboard?.(${high / density})", null)
    }

    /** `Told` of the interface (src/lib/stores/shape.svelte.ts), in its pixels. */
    private fun shape(): JSObject? {
        val web = web?.takeIf { it.width > 0 } ?: return null
        val density = app.resources.displayMetrics.density.toDouble()
        val at = IntArray(2).also(web::getLocationInWindow)
        val edges = (insets ?: ViewCompat.getRootWindowInsets(web))?.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        )
        return JSObject().apply {
            put("top", (edges?.top ?: 0) / density)
            put("right", (edges?.right ?: 0) / density)
            put("bottom", (edges?.bottom ?: 0) / density)
            put("left", (edges?.left ?: 0) / density)
            put("folds", JSArray(folds.map { box(it.bounds, at, density) }))
            put("half", folds.any { it.state == FoldingFeature.State.HALF_OPENED })
            angle?.let { put("angle", it.toDouble()) }
            put("bends", hinge != null)
        }
    }

    private fun box(bounds: Rect, at: IntArray, density: Double) = JSObject().apply {
        put("x", (bounds.left - at[0]) / density)
        put("y", (bounds.top - at[1]) / density)
        put("w", bounds.width() / density)
        put("h", bounds.height() / density)
    }

    /**
     * Dark or light as Envelope is: the clock and the bar below on it, and
     * what the phone shows the next time before there is a page. `auto`: as
     * the phone is. `night`: the page itself is dark, which the pages before
     * the app are in a light one, too.
     */
    fun dress(dark: Boolean, auto: Boolean, night: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            app.getSystemService(UiModeManager::class.java)?.setApplicationNightMode(
                if (auto) UiModeManager.MODE_NIGHT_AUTO
                else if (dark) UiModeManager.MODE_NIGHT_YES
                else UiModeManager.MODE_NIGHT_NO
            )
        }
        this.night = night
        bars()
    }

    /** What is seen of the phone above and below the page, on the page. */
    private fun bars() {
        val light = !(night ?: return)
        val bars = WindowCompat.getInsetsController(app.window, app.window.decorView)
        bars.isAppearanceLightStatusBars = light
        bars.isAppearanceLightNavigationBars = light
    }

    fun touch(kind: String) {
        val newest = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
        val newer = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
        val feel = when (kind) {
            "tick" -> if (newest) HapticFeedbackConstants.SEGMENT_TICK
            else HapticFeedbackConstants.CLOCK_TICK

            "firm" -> if (newest) HapticFeedbackConstants.GESTURE_THRESHOLD_ACTIVATE
            else HapticFeedbackConstants.CONTEXT_CLICK

            "soft" -> if (newest) HapticFeedbackConstants.GESTURE_THRESHOLD_DEACTIVATE
            else HapticFeedbackConstants.CLOCK_TICK

            "done" -> if (newer) HapticFeedbackConstants.CONFIRM
            else HapticFeedbackConstants.CONTEXT_CLICK

            "no" -> if (newer) HapticFeedbackConstants.REJECT
            else HapticFeedbackConstants.LONG_PRESS

            else -> HapticFeedbackConstants.CONTEXT_CLICK
        }
        web?.performHapticFeedback(feel)
    }
}

/** What the person calls the phone, or what it is. */
internal fun nameOf(app: AppCompatActivity): String =
    Settings.Global.getString(app.contentResolver, Settings.Global.DEVICE_NAME)
        ?.takeIf { it.isNotBlank() }
        ?: "${Build.MANUFACTURER} ${Build.MODEL}".replaceFirstChar(Char::uppercase)
