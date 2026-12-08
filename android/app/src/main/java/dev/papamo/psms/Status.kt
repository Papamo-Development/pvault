package dev.papamo.psms

import android.content.Context

/**
 * What the screen shows for each paired archive. Holds times and short notes only, never
 * message contents.
 */
object Status {
    private fun prefs(context: Context) = context.getSharedPreferences("status", Context.MODE_PRIVATE)

    fun uploaded(context: Context, archive: String) =
        prefs(context).edit().putLong("$archive.uploaded_at", System.currentTimeMillis()).remove("$archive.problem").apply()

    fun lastUpload(context: Context, archive: String): Long = prefs(context).getLong("$archive.uploaded_at", 0)
    fun problem(context: Context, archive: String, note: String) =
        prefs(context).edit().putString("$archive.problem", note).apply()

    fun problem(context: Context, archive: String): String? = prefs(context).getString("$archive.problem", null)

    fun sent(context: Context, archive: String) =
        prefs(context).edit().putLong("$archive.sent_at", System.currentTimeMillis()).apply()

    fun lastSent(context: Context, archive: String): Long = prefs(context).getLong("$archive.sent_at", 0)
    fun sendNote(context: Context, archive: String, note: String?) =
        prefs(context).edit().putString("$archive.send_note", note).apply()

    fun sendNote(context: Context, archive: String): String? = prefs(context).getString("$archive.send_note", null)

    /** Whether this phone sends the texts queued in that archive. */
    fun sendingOn(context: Context, archive: String): Boolean = prefs(context).getBoolean("$archive.sending", false)
    fun setSending(context: Context, archive: String, on: Boolean) =
        prefs(context).edit().putBoolean("$archive.sending", on).apply()

    fun anySending(context: Context): Boolean = Setup.all(context).any { sendingOn(context, it.id) }

    fun checkedIn(context: Context, archive: String) =
        prefs(context).edit().putLong("$archive.checked_in_at", System.currentTimeMillis()).apply()

    fun lastCheckin(context: Context, archive: String): Long = prefs(context).getLong("$archive.checked_in_at", 0)

    /** The newest sent text this phone has already copied to its archives. */
    fun sentCursor(context: Context): Long = prefs(context).getLong("sent_cursor", -1)
    fun setSentCursor(context: Context, id: Long) = prefs(context).edit().putLong("sent_cursor", id).apply()

    fun clear(context: Context, archive: String) {
        val edit = prefs(context).edit()
        prefs(context).all.keys.filter { it.startsWith("$archive.") }.forEach(edit::remove)
        edit.apply()
    }
}
