package io.github.burakgon.envelope.phone

import android.content.Context

/** Lets Rust ask Android whom to trust (trust.rs). */
internal object Trust {
    external fun begin(context: Context)
}
