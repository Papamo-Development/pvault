package dev.papamo.psms

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assume.assumeTrue
import org.junit.Test

/**
 * Talks to a running archive the way the app does. Skipped unless PSMS_ANDROID_TEST holds
 * "<messages endpoint> <upload token> <archive key> <owner token>".
 */
class ArchiveTest {
    @Test
    fun uploadsAndSendsThroughARealArchive() {
        val given = System.getenv("PSMS_ANDROID_TEST").orEmpty().split(" ")
        assumeTrue(given.size == 4)
        val setup = Setup(given[0], given[1], given[2])
        val owner = Setup(given[0], given[3], given[2])

        // An incoming text: stored once, and a re-sealed repeat reads as already stored.
        val at = System.currentTimeMillis()
        val text = Seal.upload(setup.key, "+15550100", "Your code is 482913", at, outgoing = false)
        assertEquals(201, Api.post(setup, setup.endpoint, text).status)
        assertEquals(200, Api.post(setup, setup.endpoint, text).status)
        val resealed = Seal.upload(setup.key, "+15550100", "Your code is 482913", at, outgoing = false)
        assertEquals(409, Api.post(setup, setup.endpoint, resealed).status)
        assertEquals(204, Api.post(setup, "${setup.base}/checkin", null).status)

        // A text queued by the owner reaches the phone's waiting claim, and the phone reports it.
        assertEquals(0, Api.post(setup, "${setup.base}/outbox/claim?wait=1", null).body!!.getJSONArray("messages").length())
        val queued = Api.post(owner, "${setup.base}/outbox", JSONObject().put("to", "+15550101").put("body", "On my way"))
        assertEquals(202, queued.status)
        val claimed = Api.post(setup, "${setup.base}/outbox/claim?wait=25", null, readTimeoutMs = 45_000)
            .body!!.getJSONArray("messages")
        assertEquals(1, claimed.length())
        val item = claimed.getJSONObject(0)
        assertEquals("+15550101", item.getString("to"))
        assertEquals("On my way", item.getString("body"))
        val copy = Seal.upload(setup.key, item.getString("to"), item.getString("body"), at, outgoing = true)
        assertEquals(201, Api.post(setup, setup.endpoint, copy).status)
        val result = "${setup.base}/outbox/${item.getString("id")}/result"
        assertEquals(204, Api.post(setup, result, JSONObject().put("status", "sent")).status)
    }
}
