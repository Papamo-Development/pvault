package dev.papamo.psms

import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL

/** Calls to the pSMS archive with the phone's upload token. Nothing here is logged. */
object Api {
    class Reply(val status: Int, val body: JSONObject?)

    /** Returns the HTTP status and JSON body, or status 0 when the server could not be reached. */
    fun post(setup: Setup, url: String, body: JSONObject?, readTimeoutMs: Int = 20_000): Reply {
        var connection: HttpURLConnection? = null
        return try {
            connection = (URL(url).openConnection() as HttpURLConnection).apply {
                requestMethod = "POST"
                connectTimeout = 15_000
                readTimeout = readTimeoutMs
                setRequestProperty("Authorization", "Bearer ${setup.token}")
                setRequestProperty("Content-Type", "application/json")
                doOutput = true
                val bytes = (body?.toString() ?: "").toByteArray()
                setFixedLengthStreamingMode(bytes.size)
                outputStream.use { it.write(bytes) }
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
