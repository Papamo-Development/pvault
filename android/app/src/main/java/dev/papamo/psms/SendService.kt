package dev.papamo.psms

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.database.ContentObserver
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.telephony.SmsManager
import org.json.JSONObject
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * Sends texts queued in pVault through this phone's SIM. For each paired archive with sending on,
 * it holds one request open (`POST /outbox/claim?wait=25`) so a queued text arrives within
 * moments, sends it, and reports the result. Android requires a visible notification for work
 * that stays running.
 */
class SendService : Service() {
    @Volatile private var running = false
    private val workers = HashMap<String, Thread>()
    private val sentObserver = object : ContentObserver(Handler(Looper.getMainLooper())) {
        // A text sent from the messaging app: copy it to the archive.
        override fun onChange(selfChange: Boolean) = Uploader.kick(this@SendService)
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        val manager = getSystemService(NotificationManager::class.java)
        manager.createNotificationChannel(
            NotificationChannel(CHANNEL, "Sending texts", NotificationManager.IMPORTANCE_LOW).apply {
                description = "Shown while pVault can send texts queued in your inbox."
                setShowBadge(false)
            },
        )
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val notification = Notification.Builder(this, CHANNEL)
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("pVault can send texts")
            .setContentText("Texts queued in your inbox are sent from this phone.")
            .setContentIntent(open)
            .setOngoing(true)
            .build()
        if (Build.VERSION.SDK_INT >= 34) {
            startForeground(1, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_REMOTE_MESSAGING)
        } else {
            startForeground(1, notification)
        }
        try {
            contentResolver.registerContentObserver(Uri.parse("content://sms"), true, sentObserver)
        } catch (_: Exception) {
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        running = true
        // One waiting request per archive this phone sends for.
        synchronized(workers) {
            for (archive in Setup.all(this)) {
                val id = archive.id
                if (Status.sendingOn(this, id) && workers[id]?.isAlive != true) {
                    workers[id] = Thread({ loop(id) }, "psms-send-$id").also { it.start() }
                }
            }
            if (workers.isEmpty()) stopSelf()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        synchronized(workers) { workers.values.forEach(Thread::interrupt) }
        try {
            contentResolver.unregisterContentObserver(sentObserver)
        } catch (_: Exception) {
        }
        super.onDestroy()
    }

    private fun loop(id: String) {
        var delay = 5_000L
        while (running) {
            val setup = Setup.find(this, id)
            if (setup == null || !Status.sendingOn(this, id)) break
            val reply = Api.post(setup, "${setup.base}/outbox/claim?wait=25", null, readTimeoutMs = 45_000)
            if (!running) return
            when (reply.status) {
                200 -> {
                    delay = 5_000L
                    Status.sendNote(this, id, null)
                    val items = reply.body?.optJSONArray("messages")
                    for (i in 0 until (items?.length() ?: 0)) {
                        if (!running) return
                        deliver(setup, items!!.getJSONObject(i))
                    }
                }
                401 -> {
                    // A server from before phones could send refuses the claim the same way a
                    // server that disconnected this phone does. The check-in tells them apart.
                    if (Api.post(setup, "${setup.base}/checkin", null).status == 401) {
                        Pairing.dropped(this, setup)
                        break
                    }
                    Status.sendNote(this, id, "This server is too old to send from a phone. Update pVault on the server.")
                    if (!pause(300_000L)) return
                }
                403 -> {
                    Status.sendNote(this, id, "This server no longer accepts this phone. Unpair it here, then scan a new code.")
                    break
                }
                404 -> {
                    Status.sendNote(this, id, "This server is too old to send from a phone. Update pVault on the server.")
                    if (!pause(300_000L)) return
                }
                else -> {
                    Status.sendNote(this, id, "Could not reach the server. Trying again.")
                    if (!pause(delay)) return
                    delay = (delay * 2).coerceAtMost(300_000L)
                }
            }
        }
        synchronized(workers) {
            workers.remove(id)
            if (workers.isEmpty()) stopSelf()
        }
    }

    private fun pause(ms: Long): Boolean = try {
        Thread.sleep(ms)
        running
    } catch (_: InterruptedException) {
        false
    }

    /** Sends one claimed text and tells the archive how it went. */
    private fun deliver(setup: Setup, item: JSONObject) {
        val id = item.optString("id")
        if (id.isEmpty()) return
        // A hosted inbox seals {to, body} with the archive key; a self-hosted queue sends them plain.
        val request = item.optString("envelope").takeIf { it.isNotEmpty() && !item.isNull("envelope") }
            ?.let { Seal.open(setup.key, it) }?.let { runCatching { JSONObject(it) }.getOrNull() }
            ?: item.takeIf { it.has("to") }
        val to = request?.optString("to").orEmpty()
        val text = request?.optString("body").orEmpty()
        val failure = when {
            request == null -> "This phone could not open the text. Pair it again with the archive's setup."
            to.isEmpty() || text.isEmpty() -> "The text had no recipient or no words."
            to.contains(";") -> "Group chats from Messages can only be sent by pVault for Mac."
            else -> send(id, to, text)
        }
        if (failure == null) {
            Status.sent(this, setup.id)
            // Every paired archive keeps the sent copy, not only the one that queued it.
            val at = System.currentTimeMillis()
            for (archive in Setup.all(this)) {
                Queue.get(this).add(archive.id, Seal.upload(archive.key, to, text, at, outgoing = true))
            }
            Uploader.kick(this)
        }
        val outcome = JSONObject().put("status", if (failure == null) "sent" else "failed")
        if (failure != null) outcome.put("error", failure)
        // Without this report the archive would hand the text out again after five minutes.
        for (attempt in 0 until 6) {
            val status = Api.post(setup, "${setup.base}/outbox/$id/result", outcome).status
            if (status in 200..499) break
            if (!pause(5_000L * (attempt + 1))) break
        }
    }

    /** Returns null when the phone's radio accepted every part, or why it did not. */
    private fun send(id: String, to: String, text: String): String? {
        val manager = if (Build.VERSION.SDK_INT >= 31) getSystemService(SmsManager::class.java) else {
            @Suppress("DEPRECATION") SmsManager.getDefault()
        } ?: return "This phone cannot send texts."
        val parts = try {
            manager.divideMessage(text)
        } catch (_: Exception) {
            return "This phone could not prepare the text."
        }
        val action = "dev.papamo.psms.SENT.$id"
        val done = CountDownLatch(parts.size)
        val worst = AtomicInteger(Activity.RESULT_OK)
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (resultCode != Activity.RESULT_OK) worst.set(resultCode)
                done.countDown()
            }
        }
        if (Build.VERSION.SDK_INT >= 33) {
            registerReceiver(receiver, IntentFilter(action), Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag") registerReceiver(receiver, IntentFilter(action))
        }
        try {
            val intents = ArrayList<PendingIntent>(parts.size)
            for (i in parts.indices) {
                intents.add(
                    PendingIntent.getBroadcast(
                        this, i, Intent(action).setPackage(packageName),
                        PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_ONE_SHOT,
                    ),
                )
            }
            try {
                manager.sendMultipartTextMessage(to, null, parts, intents, null)
            } catch (_: SecurityException) {
                return "Allow pVault to send SMS in this phone's settings."
            } catch (_: Exception) {
                return "This phone rejected the number or the text."
            }
            if (!done.await(90, TimeUnit.SECONDS)) return "The phone did not confirm the text was sent."
            return when (worst.get()) {
                Activity.RESULT_OK -> null
                SmsManager.RESULT_ERROR_NO_SERVICE -> "The phone has no mobile signal."
                SmsManager.RESULT_ERROR_RADIO_OFF -> "The phone is in airplane mode."
                else -> "The mobile network did not accept the text."
            }
        } catch (_: InterruptedException) {
            return "Sending was interrupted."
        } finally {
            unregisterReceiver(receiver)
        }
    }

    companion object {
        private const val CHANNEL = "sending"

        fun start(context: Context) {
            try {
                context.startForegroundService(Intent(context, SendService::class.java))
            } catch (_: Exception) {
                // Android refused a background start; opening the app starts it again.
            }
        }

        /** Starts, or stops, to match which archives have sending on. */
        fun sync(context: Context) {
            if (Status.anySending(context)) start(context) else context.stopService(Intent(context, SendService::class.java))
        }
    }
}
