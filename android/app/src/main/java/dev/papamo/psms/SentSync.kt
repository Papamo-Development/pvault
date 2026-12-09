package dev.papamo.psms

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri

/**
 * Copies texts sent from this phone's messaging app into every paired archive, so a conversation shows
 * both sides. Texts pVault sent itself are skipped here because it archives those when it sends
 * them. Only texts sent after pairing are copied.
 */
object SentSync {
    private val SMS = Uri.parse("content://sms")
    private const val SENT = 2
    private const val PENDING_LIMIT_MS = 10 * 60_000L

    @Synchronized
    fun collect(context: Context, archives: List<Setup>) {
        if (archives.isEmpty()) return
        if (context.checkSelfPermission(Manifest.permission.READ_SMS) != PackageManager.PERMISSION_GRANTED) return
        try {
            val resolver = context.contentResolver
            var cursor = Status.sentCursor(context)
            if (cursor < 0) {
                // Start from now: older history is not uploaded.
                val newest = resolver.query(SMS, arrayOf("_id"), null, null, "_id DESC LIMIT 1")?.use { c ->
                    if (c.moveToFirst()) c.getLong(0) else 0L
                } ?: 0L
                Status.setSentCursor(context, newest)
                return
            }
            val queue = Queue.get(context)
            // Sent (2), and still on their way: outbox (4) and queued (6).
            resolver.query(
                SMS, arrayOf("_id", "address", "body", "date", "type", "creator"),
                "_id > ? AND type IN (2, 4, 6)", arrayOf(cursor.toString()), "_id ASC",
            )?.use { c ->
                while (c.moveToNext()) {
                    val id = c.getLong(0)
                    val date = c.getLong(3)
                    if (c.getInt(4) != SENT) {
                        // Wait for a text that is still sending, unless it has been stuck.
                        if (System.currentTimeMillis() - date < PENDING_LIMIT_MS) break
                    } else if (c.getString(5) != context.packageName) {
                        val to = c.getString(1)
                        val text = c.getString(2)
                        if (!to.isNullOrEmpty() && text != null) {
                            for (archive in archives) {
                                queue.add(archive.id, Seal.upload(archive.key, to, text, date, outgoing = true))
                            }
                        }
                    }
                    cursor = id
                }
            }
            Status.setSentCursor(context, cursor)
        } catch (_: Exception) {
            // Some phones restrict this list; incoming capture does not depend on it.
        }
    }
}
