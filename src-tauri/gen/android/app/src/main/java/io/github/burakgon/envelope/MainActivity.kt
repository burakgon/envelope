package io.github.burakgon.envelope

import android.os.Bundle
import androidx.activity.enableEdgeToEdge
import io.github.burakgon.envelope.phone.Curtain

class MainActivity : TauriActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        Curtain.over(this)
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
    }
}
