package dev.papamo.psms

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.security.KeyStore
import java.security.MessageDigest
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * One paired archive: where to upload, the upload token and the archive key. It is the same
 * private phone setup the iPhone shortcut takes. A phone can be paired with several archives,
 * such as a papamo.dev inbox and a self-hosted server. The list is kept encrypted with a key
 * held by the Android Keystore.
 */
data class Setup(val endpoint: String, val token: String, val key: String) {
    /** The API root: the endpoint without its trailing `/messages`. */
    val base: String get() = endpoint.removeSuffix("/messages")
    val host: String get() = try { java.net.URL(endpoint).host } catch (_: Exception) { endpoint }

    /** Names this archive on this phone. Pairing the same archive again replaces its entry. */
    val id: String
        get() = MessageDigest.getInstance("SHA-256").digest("psms-android-archive\n$key".toByteArray())
            .take(8).joinToString("") { "%02x".format(it) }

    private fun json() = JSONObject().put("endpoint", endpoint).put("token", token).put("key", key)

    companion object {
        private const val PREFS = "setup"
        private const val ALIAS = "psms-setup"

        /** Reads a pairing link, which carries the setup after `#s=`, or the setup JSON itself. */
        fun parse(given: String, allowHttp: Boolean): Setup? = try {
            val text = given.trim()
            val json = if (text.startsWith("{")) text else {
                val encoded = text.substringAfter("#s=", "").substringBefore("&")
                String(Base64.decode(encoded, Base64.URL_SAFE))
            }
            val o = JSONObject(json)
            val setup = Setup(o.getString("endpoint").trim(), o.getString("token").trim(), o.getString("key"))
            val secure = setup.endpoint.startsWith("https://") || (allowHttp && setup.endpoint.startsWith("http://"))
            if (secure && setup.endpoint.endsWith("/messages") && setup.token.isNotEmpty() &&
                setup.key.toByteArray().size == 32
            ) setup else null
        } catch (_: Exception) {
            null
        }

        private fun wrappingKey(): SecretKey {
            val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
            (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
            val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build()
            return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
                init(spec)
                generateKey()
            }
        }

        @Volatile private var cached: List<Setup>? = null

        /** Every paired archive, in the order they were paired. */
        @Synchronized
        fun all(context: Context): List<Setup> {
            cached?.let { return it }
            val stored = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("sealed", null)
            val list = if (stored == null) emptyList() else try {
                val bytes = Base64.decode(stored, Base64.NO_WRAP)
                val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                cipher.init(Cipher.DECRYPT_MODE, wrappingKey(), GCMParameterSpec(128, bytes, 0, 12))
                val items = JSONArray(String(cipher.doFinal(bytes, 12, bytes.size - 12)))
                List(items.length()) { i ->
                    val o = items.getJSONObject(i)
                    Setup(o.getString("endpoint"), o.getString("token"), o.getString("key"))
                }
            } catch (_: Exception) {
                emptyList()
            }
            cached = list
            return list
        }

        fun find(context: Context, id: String): Setup? = all(context).firstOrNull { it.id == id }

        private fun store(context: Context, list: List<Setup>) {
            val prefs = context.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
            if (list.isEmpty()) {
                prefs.edit().clear().apply()
            } else {
                val clear = JSONArray(list.map { it.json() }).toString()
                val cipher = Cipher.getInstance("AES/GCM/NoPadding").apply { init(Cipher.ENCRYPT_MODE, wrappingKey()) }
                val sealed = cipher.iv + cipher.doFinal(clear.toByteArray())
                prefs.edit().putString("sealed", Base64.encodeToString(sealed, Base64.NO_WRAP)).apply()
            }
            cached = list
        }

        /** Adds an archive, or replaces its entry when this phone is already paired with it. */
        @Synchronized
        fun add(context: Context, setup: Setup) {
            store(context, all(context).filter { it.id != setup.id } + setup)
        }

        @Synchronized
        fun remove(context: Context, id: String) {
            store(context, all(context).filter { it.id != id })
        }
    }
}
