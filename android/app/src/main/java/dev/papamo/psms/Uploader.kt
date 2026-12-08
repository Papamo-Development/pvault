package dev.papamo.psms

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequest
import androidx.work.PeriodicWorkRequest
import androidx.work.WorkManager
import androidx.work.Worker
import androidx.work.WorkerParameters
import java.util.concurrent.TimeUnit

/**
 * Sends queued uploads to each paired archive when there is a network, retrying with a growing
 * delay. It also copies texts sent from this phone and checks in on each regular pass, so an
 * inbox can warn when a phone has stopped sending.
 */
class Uploader(context: Context, params: WorkerParameters) : Worker(context, params) {
    override fun doWork(): Result {
        val context = applicationContext
        val archives = Setup.all(context)
        if (archives.isEmpty()) return Result.success()
        SentSync.collect(context, archives)
        var again = false
        for (archive in archives) {
            if (isStopped) return Result.retry()
            if (!drain(context, archive)) again = true
        }
        return if (again) Result.retry() else Result.success()
    }

    /** Returns false when uploads for this archive should be tried again later. */
    private fun drain(context: Context, archive: Setup): Boolean {
        val queue = Queue.get(context)
        val id = archive.id
        while (true) {
            val batch = queue.next(id)
            if (batch.isEmpty()) break
            for ((message, request) in batch) {
                if (isStopped) return false
                when (Api.post(archive, archive.endpoint, request).status) {
                    // Stored, already stored (a retry sealed again reads as a conflict), or
                    // deleted from the archive on purpose.
                    200, 201, 409, 410 -> {
                        queue.remove(id, message)
                        Status.uploaded(context, id)
                    }
                    // Disconnected in the inbox: this phone forgets the server too.
                    401 -> {
                        Pairing.dropped(context, archive)
                        return true
                    }
                    403 -> {
                        Status.problem(context, id, "This server no longer accepts this phone. Unpair it here, then scan a new code.")
                        return true
                    }
                    422 -> {
                        queue.remove(id, message)
                        Status.problem(context, id, "The server did not accept a text. Unpair and scan a new code.")
                    }
                    507 -> {
                        Status.problem(context, id, "The archive is full. Remove or unstar some messages.")
                        return false
                    }
                    else -> {
                        Status.problem(context, id, "Could not reach the server. Uploads will retry.")
                        return false
                    }
                }
            }
        }
        // The check-in is also how a quiet phone learns that the inbox disconnected it.
        if (System.currentTimeMillis() - Status.lastCheckin(context, id) > 25 * 60_000L) {
            when (Api.post(archive, "${archive.base}/checkin", null).status) {
                204 -> Status.checkedIn(context, id)
                401 -> Pairing.dropped(context, archive)
            }
        }
        return true
    }

    companion object {
        private val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()

        /** Uploads what is waiting as soon as the phone is online. */
        fun kick(context: Context) {
            val work = OneTimeWorkRequest.Builder(Uploader::class.java)
                .setConstraints(online)
                .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
                .build()
            WorkManager.getInstance(context).enqueueUniqueWork("upload", ExistingWorkPolicy.APPEND_OR_REPLACE, work)
        }

        /** A regular pass that catches texts sent from this phone and keeps the check-in fresh. */
        fun schedule(context: Context) {
            val work = PeriodicWorkRequest.Builder(Uploader::class.java, 30, TimeUnit.MINUTES)
                .setConstraints(online)
                .build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork("tick", ExistingPeriodicWorkPolicy.KEEP, work)
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork("upload")
            WorkManager.getInstance(context).cancelUniqueWork("tick")
        }
    }
}
