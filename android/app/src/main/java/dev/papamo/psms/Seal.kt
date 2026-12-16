package dev.papamo.psms

import org.json.JSONObject
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.spec.GCMParameterSpec
import javax.crypto.spec.SecretKeySpec

/**
 * The pSMS upload format, shared with the iPhone shortcut and pSMS for Mac: a record is JSON
 * sealed with AES-256-GCM under the archive key, sent as base64 of nonce (12 bytes) followed by
 * ciphertext and tag. The server stores it without being able to read it.
 */
object Seal {
    const val MARKER = "papamo:encrypted:v1"
    private val random = SecureRandom()

    fun validKey(key: String): Boolean = key.toByteArray().size == 32 || key.matches(Regex("[0-9a-f]{64}"))

    private fun keyBytes(key: String): ByteArray {
        require(validKey(key)) { "Invalid archive key" }
        return if (key.length == 64) ByteArray(32) { key.substring(2 * it, 2 * it + 2).toInt(16).toByte() } else key.toByteArray()
    }

    fun seal(key: String, clear: String, nonce: ByteArray = ByteArray(12).also(random::nextBytes)): String {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, SecretKeySpec(keyBytes(key), "AES"), GCMParameterSpec(128, nonce))
        return Base64.getEncoder().encodeToString(nonce + cipher.doFinal(clear.toByteArray()))
    }

    /** Opens an envelope, or returns null when the key does not fit. */
    fun open(key: String, envelope: String): String? = try {
        val bytes = Base64.getDecoder().decode(envelope)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, SecretKeySpec(keyBytes(key), "AES"), GCMParameterSpec(128, bytes, 0, 12))
        String(cipher.doFinal(bytes, 12, bytes.size - 12))
    } catch (_: Exception) {
        null
    }

    private fun sha256(text: String): ByteArray = MessageDigest.getInstance("SHA-256").digest(text.toByteArray())
    private fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it) }

    /** The archive's private ID for the other person, as the shortcut and the Mac compute it. */
    fun contactId(party: String, key: String): String = hex(sha256("psms-contact-v1\n$party\n$key"))

    /**
     * A stable archive ID for a text on this phone, so the same text uploaded twice is stored
     * once. It is derived with the archive key, so the server cannot link it to the text.
     */
    fun recordId(seed: String, key: String): String {
        val b = sha256("psms-android-v1\n$seed\n$key").copyOf(16)
        b[6] = ((b[6].toInt() and 0x0f) or 0x40).toByte()
        b[8] = ((b[8].toInt() and 0x3f) or 0x80).toByte()
        val h = hex(b)
        return "${h.substring(0, 8)}-${h.substring(8, 12)}-${h.substring(12, 16)}-${h.substring(16, 20)}-${h.substring(20)}"
    }

    /**
     * The upload request for one text. [party] is the other person: the sender of an incoming
     * text or the recipient of one sent from this phone. [atMillis] is when it was sent.
     */
    fun upload(key: String, party: String, text: String, atMillis: Long, outgoing: Boolean): JSONObject {
        val record = JSONObject()
            .put("sender", party)
            .put("body", text)
            .put("source", "android")
            .put("service", "SMS")
            .put("sent_at", atMillis / 1000)
        if (outgoing) record.put("direction", "out")
        val seed = "${if (outgoing) "out" else "in"}\n$party\n$atMillis\n$text"
        return JSONObject()
            .put("id", recordId(seed, key))
            .put("sender", MARKER)
            .put("body", seal(key, record.toString()))
            .put("contact_id", contactId(party, key))
    }
}
