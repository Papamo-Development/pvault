package dev.papamo.psms

import android.content.ContentValues
import android.content.Context
import android.database.sqlite.SQLiteDatabase
import android.database.sqlite.SQLiteOpenHelper
import org.json.JSONObject

/**
 * Sealed uploads waiting for the network, per paired archive. A text is sealed the moment it
 * arrives, so only its encrypted form is ever written to this phone's storage, and a retry
 * sends the same bytes.
 */
class Queue private constructor(context: Context) :
    SQLiteOpenHelper(context.applicationContext, "queue.db", null, 2) {

    override fun onCreate(db: SQLiteDatabase) {
        db.execSQL(
            "CREATE TABLE uploads(archive TEXT NOT NULL, id TEXT NOT NULL, request TEXT NOT NULL, " +
                "added INTEGER NOT NULL, PRIMARY KEY(archive, id))",
        )
    }

    override fun onUpgrade(db: SQLiteDatabase, from: Int, to: Int) {
        db.execSQL("DROP TABLE IF EXISTS uploads")
        onCreate(db)
    }

    fun add(archive: String, request: JSONObject) {
        val row = ContentValues().apply {
            put("archive", archive)
            put("id", request.getString("id"))
            put("request", request.toString())
            put("added", System.currentTimeMillis())
        }
        writableDatabase.insertWithOnConflict("uploads", null, row, SQLiteDatabase.CONFLICT_IGNORE)
    }

    /** The oldest waiting uploads for one archive, as (id, request). */
    fun next(archive: String, limit: Int = 20): List<Pair<String, JSONObject>> =
        readableDatabase.rawQuery(
            "SELECT id, request FROM uploads WHERE archive=? ORDER BY added LIMIT $limit", arrayOf(archive),
        ).use { c ->
            buildList { while (c.moveToNext()) add(c.getString(0) to JSONObject(c.getString(1))) }
        }

    fun remove(archive: String, id: String) {
        writableDatabase.delete("uploads", "archive=? AND id=?", arrayOf(archive, id))
    }

    fun waiting(archive: String): Int =
        readableDatabase.rawQuery("SELECT count(*) FROM uploads WHERE archive=?", arrayOf(archive)).use { c ->
            if (c.moveToFirst()) c.getInt(0) else 0
        }

    fun clear(archive: String) {
        writableDatabase.delete("uploads", "archive=?", arrayOf(archive))
    }

    companion object {
        @Volatile private var instance: Queue? = null
        fun get(context: Context): Queue =
            instance ?: synchronized(this) { instance ?: Queue(context).also { instance = it } }
    }
}
