package dev.papamo.psms

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SealTest {
    private val key = "0123456789abcdef0123456789abcdef"

    /** The same vector as `android_uploads_open` in the Rust archive (src/decrypt.rs). */
    @Test
    fun sealsTheBytesTheArchiveOpens() {
        val sealed = Seal.seal(key, """{"sender":"+15550100","body":"pSMS test one"}""", ByteArray(12) { 7 })
        assertEquals(VECTOR, sealed)
        assertEquals("""{"sender":"+15550100","body":"pSMS test one"}""", Seal.open(key, sealed))
        assertNull(Seal.open("vutsrqponmlkjihgfedcba9876543210", sealed))
    }

    @Test
    fun anUploadIsAStableSealedRecord() {
        val first = Seal.upload(key, "+15550100", "Your code is 123456", 1_765_000_000_123, outgoing = false)
        val again = Seal.upload(key, "+15550100", "Your code is 123456", 1_765_000_000_123, outgoing = false)
        assertEquals(first.getString("id"), again.getString("id"))
        assertTrue(first.getString("id").matches(Regex("[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}")))
        assertEquals(Seal.MARKER, first.getString("sender"))
        assertEquals(CONTACT, first.getString("contact_id"))
        val record = JSONObject(Seal.open(key, first.getString("body"))!!)
        assertEquals("+15550100", record.getString("sender"))
        assertEquals("Your code is 123456", record.getString("body"))
        assertEquals(1_765_000_000L, record.getLong("sent_at"))
        assertTrue(!record.has("direction"))
        val reply = Seal.upload(key, "+15550100", "Your code is 123456", 1_765_000_000_123, outgoing = true)
        assertTrue(reply.getString("id") != first.getString("id"))
        assertEquals("out", JSONObject(Seal.open(key, reply.getString("body"))!!).getString("direction"))
    }

    companion object {
        const val VECTOR =
            "BwcHBwcHBwcHBwcHz6CEYmH2IVFv9g+9h0Z7WI+43QX0vBgrtzCNMfclUQclJZwNHE+7RAkYLsR2nKNvc6lSCd+dSpHAtdwm5w=="
        const val CONTACT = "e3f9718936f36183ee737ccdbcd08ad341ae280a102bc71e6c67ed0499c8bb9a"
    }
}
