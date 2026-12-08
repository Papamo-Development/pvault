package dev.papamo.psms

import android.content.Context
import kotlin.concurrent.thread

/**
 * Ending a pairing, from either side. Unpairing here tells the server, so the inbox stops
 * listing this phone. A server that refuses this phone's token has disconnected it, so the
 * phone forgets that server.
 */
object Pairing {
    private fun prefs(context: Context) = context.getSharedPreferences("pairing", Context.MODE_PRIVATE)

    /** What the screen says after a server disconnected this phone. */
    fun notice(context: Context): String? = prefs(context).getString("notice", null)
    fun clearNotice(context: Context) = prefs(context).edit().remove("notice").apply()

    /** The person unpaired a server on this phone. */
    fun leave(context: Context, setup: Setup) {
        val app = context.applicationContext
        forget(app, setup.id)
        // Best effort: without a network the phone stays listed until it is disconnected there.
        thread { Api.unpair(setup) }
    }

    /** The server answered that it no longer knows this phone. */
    fun dropped(context: Context, setup: Setup) {
        val app = context.applicationContext
        if (Setup.find(app, setup.id) == null) return
        forget(app, setup.id)
        prefs(app).edit().putString("notice", "${setup.host} disconnected this phone, so it was unpaired here.").apply()
    }

    /** Asks each paired server whether it still knows this phone. Call off the main thread. */
    fun verify(context: Context) {
        val app = context.applicationContext
        for (setup in Setup.all(app)) {
            when (Api.post(setup, "${setup.base}/checkin", null).status) {
                204 -> Status.checkedIn(app, setup.id)
                401 -> dropped(app, setup)
            }
        }
    }

    private fun forget(context: Context, id: String) {
        Status.setSending(context, id, false)
        Setup.remove(context, id)
        Queue.get(context).clear(id)
        Status.clear(context, id)
        SendService.sync(context)
        if (Setup.all(context).isEmpty()) Uploader.cancel(context)
    }
}
