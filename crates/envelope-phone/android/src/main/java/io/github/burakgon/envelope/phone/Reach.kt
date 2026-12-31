package io.github.burakgon.envelope.phone

import android.net.ConnectivityManager
import android.net.Network
import androidx.appcompat.app.AppCompatActivity

/** Says when the phone has another network, or none. */
internal class Reach(app: AppCompatActivity) {
    private val networks = app.getSystemService(ConnectivityManager::class.java)
    private var watched = false
    private var before: Network? = null

    fun watch() {
        if (watched) return
        watched = true
        before = networks.activeNetwork
        networks.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = changed(network)
            override fun onLost(network: Network) = changed(null)
        })
    }

    private fun changed(now: Network?) {
        if (now == before) return
        before = now
        Ear.say("network", "available" to (now != null))
    }
}
