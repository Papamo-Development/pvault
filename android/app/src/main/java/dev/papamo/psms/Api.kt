package dev.papamo.psms

import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Calls to the pSMS archive with the phone's upload token. Nothing here is logged. */
object Api {
    class Reply(val status: Int, val body: JSONObject?)

    /** Returns the HTTP status and JSON body, or status 0 when the server could not be reached. */
    fun post(setup: Setup, url: String, body: JSONObject?, readTimeoutMs: Int = 20_000): Reply =
        call("POST", setup, url, body, readTimeoutMs)

    /** Ends this phone's pairing on a server that keeps a list of phones. Others answer 404 or 405. */
    fun unpair(setup: Setup): Reply = call("DELETE", setup, "${setup.base}/pair", null, 10_000)

    private fun call(method: String, setup: Setup, url: String, body: JSONObject?, readTimeoutMs: Int): Reply {
        var connection: HttpURLConnection? = null
        return try {
            connection = (URL(url).openConnection() as HttpURLConnection).apply {
                requestMethod = method
                connectTimeout = 15_000
                readTimeout = readTimeoutMs
                setRequestProperty("Authorization", "Bearer ${setup.token}")
                // Lets the inbox list this phone as an Android phone.
                setRequestProperty("User-Agent", "pSMS-Android")
                setRequestProperty("X-pSMS-Recovery-Version", "2")
                if (setup.key.length == 64) {
                    val digest = java.security.MessageDigest.getInstance("SHA-256")
                    digest.update("pVault/sms-writer/v2:".toByteArray())
                    setRequestProperty("X-pVault-Writer", digest.digest(setup.key.toByteArray()).joinToString("") { "%02x".format(it) })
                }
                if (method == "POST") {
                    setRequestProperty("Content-Type", "application/json")
                    doOutput = true
                    val bytes = (body?.toString() ?: "").toByteArray()
                    setFixedLengthStreamingMode(bytes.size)
                    outputStream.use { it.write(bytes) }
                }
            }
            val status = connection.responseCode
            val text = (if (status < 400) connection.inputStream else connection.errorStream)
                ?.use { it.readBytes().toString(Charsets.UTF_8) }.orEmpty()
            Reply(status, try { JSONObject(text) } catch (_: Exception) { null })
        } catch (_: Exception) {
            Reply(0, null)
        } finally {
            connection?.disconnect()
        }
    }
}
