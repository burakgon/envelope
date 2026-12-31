package io.github.burakgon.envelope.phone

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import java.security.KeyStore
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Seals what nobody else should read with a key that never leaves the phone's
 * secure hardware. A copy of the file on another phone opens to nobody.
 */
internal object Secrets {
    private const val STORE = "AndroidKeyStore"
    private const val KEY = "envelope.session"
    private const val HOW = "AES/GCM/NoPadding"
    private const val NONCE = 12

    private fun key(): SecretKey? =
        KeyStore.getInstance(STORE).apply { load(null) }.getKey(KEY, null) as? SecretKey

    private fun newKey(): SecretKey =
        KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, STORE).run {
            val uses = KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
            init(
                KeyGenParameterSpec.Builder(KEY, uses)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
            generateKey()
        }

    @Synchronized
    fun seal(text: String): String {
        val cipher = Cipher.getInstance(HOW)
        cipher.init(Cipher.ENCRYPT_MODE, key() ?: newKey())
        val sealed = cipher.iv + cipher.doFinal(text.toByteArray())
        return Base64.encodeToString(sealed, Base64.NO_WRAP)
    }

    /** Null where the key is not there any more: then nobody opens it. */
    @Synchronized
    fun open(sealed: String): String? {
        val key = key() ?: return null
        val bytes = Base64.decode(sealed, Base64.NO_WRAP)
        return try {
            val cipher = Cipher.getInstance(HOW)
            cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, bytes, 0, NONCE))
            String(cipher.doFinal(bytes, NONCE, bytes.size - NONCE))
        } catch (_: AEADBadTagException) {
            null
        } catch (_: KeyPermanentlyInvalidatedException) {
            null
        }
    }
}
