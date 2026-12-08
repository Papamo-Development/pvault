package dev.papamo.psms

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.provider.Telephony

/** Seals each incoming text for every paired archive and queues it for upload. */
class SmsReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Telephony.Sms.Intents.SMS_RECEIVED_ACTION) return
        val archives = Setup.all(context)
        if (archives.isEmpty()) return
        val parts = Telephony.Sms.Intents.getMessagesFromIntent(intent) ?: return
        // A long text arrives in several parts from the same sender.
        val bySender = LinkedHashMap<String, MutableList<android.telephony.SmsMessage>>()
        for (part in parts) {
            val sender = part.originatingAddress ?: part.displayOriginatingAddress ?: continue
            bySender.getOrPut(sender) { mutableListOf() }.add(part)
        }
        val queue = Queue.get(context)
        for ((sender, pieces) in bySender) {
            val text = pieces.joinToString("") { it.messageBody.orEmpty() }
            val at = pieces.first().timestampMillis.takeIf { it > 0 } ?: System.currentTimeMillis()
            for (archive in archives) {
                queue.add(archive.id, Seal.upload(archive.key, sender, text, at, outgoing = false))
            }
        }
        Uploader.kick(context)
    }
}
