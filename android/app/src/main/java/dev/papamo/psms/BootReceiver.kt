package dev.papamo.psms

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Resumes sending after the phone restarts or the app is updated. Uploads resume by themselves. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (Setup.all(context).isEmpty()) return
        Uploader.schedule(context)
        Uploader.kick(context)
        if (Status.anySending(context)) SendService.start(context)
    }
}
