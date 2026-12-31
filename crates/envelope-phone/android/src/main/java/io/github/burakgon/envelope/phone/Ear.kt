package io.github.burakgon.envelope.phone

import app.tauri.plugin.Channel
import app.tauri.plugin.JSObject

/**
 * Passes on to the shell what the phone says (`Said` in lib.rs), and keeps
 * what it said before the shell listened.
 */
internal object Ear {
    private var to: Channel? = null
    private val waiting = mutableListOf<JSObject>()

    @Synchronized
    fun speakTo(channel: Channel) {
        to = channel
        waiting.forEach(channel::send)
        waiting.clear()
    }

    @Synchronized
    fun say(what: String, vararg with: Pair<String, Any?>) {
        val said = JSObject().put("what", what)
        for ((name, value) in with) said.put(name, value)
        to?.send(said) ?: waiting.add(said)
    }
}
