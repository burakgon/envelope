package io.github.burakgon.envelope

import android.content.Intent
import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import io.github.burakgon.envelope.phone.Curtain

class MainActivity : TauriActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        Curtain.over(this)
        enableEdgeToEdge()
        // Android has ended the app and brings its window back: what it was once opened with is long done.
        if (savedInstanceState != null) intent = Intent(this, javaClass)
        super.onCreate(savedInstanceState)
    }

    override fun onNewIntent(intent: Intent) {
        // Whoever hears of it (PhonePlugin) may only just be starting, and looks here then.
        setIntent(intent)
        super.onNewIntent(intent)
    }
}
