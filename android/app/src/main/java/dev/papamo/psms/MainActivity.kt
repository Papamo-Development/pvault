package dev.papamo.psms

import kotlin.concurrent.thread
import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.provider.Settings
import android.text.InputType
import android.text.format.DateUtils
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Switch
import android.widget.TextView
import android.widget.Toast

/**
 * The whole app: a list of the pVault servers this phone is paired with. Pairing starts in pVault
 * itself, on the web or a self-hosted server, which shows a code to scan; the code opens this
 * app. Reading messages happens there too, not here.
 */
class MainActivity : Activity() {
    private lateinit var root: LinearLayout
    private var content: LinearLayout? = null
    private val handler = Handler(Looper.getMainLooper())
    private val refresh = object : Runnable {
        override fun run() {
            if (!pasting) render()
            handler.postDelayed(this, 3_000)
        }
    }
    private var pasting = false
    private var askedSms = false
    private var pairingError: String? = null
    private var draft = ""

    private val debuggable get() = applicationInfo.flags and ApplicationInfo.FLAG_DEBUGGABLE != 0
    private fun dp(value: Int) = (value * resources.displayMetrics.density).toInt()
    private fun granted(permission: String) = checkSelfPermission(permission) == PackageManager.PERMISSION_GRANTED

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(24), dp(24), dp(24), dp(24))
        }
        val scroll = ScrollView(this).apply { addView(root) }
        scroll.setOnApplyWindowInsetsListener { view, insets ->
            if (Build.VERSION.SDK_INT >= 30) {
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.ime())
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
            } else {
                @Suppress("DEPRECATION")
                view.setPadding(
                    insets.systemWindowInsetLeft, insets.systemWindowInsetTop,
                    insets.systemWindowInsetRight, insets.systemWindowInsetBottom,
                )
            }
            insets
        }
        setContentView(scroll)
        offerPairing(intent)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        offerPairing(intent)
    }

    override fun onResume() {
        super.onResume()
        render()
        handler.postDelayed(refresh, 3_000)
        if (Setup.all(this).isNotEmpty()) {
            Uploader.schedule(this)
            if (granted(Manifest.permission.SEND_SMS)) SendService.sync(this)
            // A server disconnected in the inbox disappears from the list here.
            thread {
                Pairing.verify(this)
                runOnUiThread { if (!isFinishing && !isDestroyed) render() }
            }
        }
    }

    override fun onPause() {
        handler.removeCallbacks(refresh)
        super.onPause()
    }

    /**
     * A pairing link or scanned code opened the app. Pairing decides where this phone's texts
     * go, so the person confirms the server first: a link alone never pairs.
     */
    private fun offerPairing(intent: Intent?) {
        val link = intent?.takeIf { it.action == Intent.ACTION_VIEW }?.dataString ?: return
        intent.data = null
        val setup = Setup.parse(link, allowHttp = debuggable)
        if (setup == null) {
            pairingError = "That pairing code is not complete. Open Connect a phone in pVault and scan it again."
            return
        }
        confirmPairing(setup)
    }

    private fun confirmPairing(setup: Setup) {
        val again = Setup.find(this, setup.id) != null
        AlertDialog.Builder(this)
            .setTitle(if (again) "Pair with ${setup.host} again?" else "Pair with ${setup.host}?")
            .setMessage(
                "Texts this phone receives will be copied to the pVault archive at ${setup.host}, sealed with its key. " +
                    "Only continue if you opened this from your own pVault.",
            )
            .setPositiveButton("Pair") { _, _ -> pair(setup) }
            .setNegativeButton("Cancel", null)
            .show()
    }

    private fun pair(setup: Setup) {
        Pairing.clearNotice(this)
        Setup.add(this, setup)
        draft = ""
        pairingError = null
        pasting = false
        Uploader.schedule(this)
        // A first message, so the inbox shows that this phone is connected.
        Queue.get(this).add(
            setup.id,
            Seal.upload(
                setup.key, "pVault for Android",
                "Setup check: this phone can reach your inbox. Incoming texts will appear as their own conversations.",
                System.currentTimeMillis(), outgoing = false,
            ),
        )
        Uploader.kick(this)
        render()
        if (!granted(Manifest.permission.RECEIVE_SMS)) askSms()
    }

    private fun text(
        words: String, size: Float = 16f, bold: Boolean = false, top: Int = 12, into: LinearLayout? = content,
    ): TextView = TextView(this).apply {
        text = words
        textSize = size
        if (bold) setTypeface(typeface, Typeface.BOLD)
        layoutParams = LinearLayout.LayoutParams(
            ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
        ).apply { topMargin = dp(top) }
        into?.addView(this)
    }

    private fun button(label: String, top: Int = 12, into: LinearLayout? = content, action: () -> Unit): Button =
        Button(this).apply {
            text = label
            isAllCaps = false
            setOnClickListener { action() }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = dp(top) }
            into?.addView(this)
        }

    private fun warn(view: TextView) = view.setTextColor(0xFFB3261E.toInt())

    private fun ago(at: Long): String {
        val now = System.currentTimeMillis()
        return if (now - at < DateUtils.MINUTE_IN_MILLIS) "just now"
        else DateUtils.getRelativeTimeSpanString(at, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }

    private fun render() {
        // Build off-screen, then swap, so a refresh does not flicker.
        val fresh = LinearLayout(this).apply { orientation = LinearLayout.VERTICAL }
        content = fresh
        val archives = Setup.all(this)
        text("pVault", 28f, bold = true, top = 0)
        Pairing.notice(this)?.let { warn(text(it, top = 20)) }
        if (archives.isEmpty()) {
            text("No servers paired yet", 20f, bold = true, top = 28)
            text(
                "Open your pVault inbox at papamo.dev/sms/inbox, or your self-hosted pVault, on a computer. " +
                    "Choose Connect a phone and scan the code with this phone's camera.",
            )
            text("pVault then copies your texts to that archive, sealed with its key before they leave this phone.", 14f)
        } else {
            if (!granted(Manifest.permission.RECEIVE_SMS)) {
                warn(text("pVault needs permission to see incoming texts.", top = 20))
                button("Allow SMS access") { askSms() }
                if (askedSms) {
                    text("If Android says the setting is restricted: open App info, tap the menu in the top corner, choose Allow restricted settings, then come back and allow SMS.", 14f)
                    button("Open App info") { openAppInfo() }
                }
            }
            text("Paired servers", 20f, bold = true, top = 28)
            archives.forEach(::card)
            val power = getSystemService(PowerManager::class.java)
            if (Status.anySending(this) && !power.isIgnoringBatteryOptimizations(packageName)) {
                text("Android may pause pVault to save battery, which delays texts you send. Let it run in the background.", 14f, top = 20)
                button("Keep running in the background") {
                    try {
                        @Suppress("BatteryLife")
                        startActivity(
                            Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:$packageName")),
                        )
                    } catch (_: Exception) {
                        openAppInfo()
                    }
                }
            }
            text("To pair another server, scan its code from Connect a phone.", 14f, top = 28)
        }
        pairingError?.let { warn(text(it)) }
        if (pasting) pasteForm() else button("Paste a setup instead", top = 20) {
            pasting = true
            render()
        }
        root.removeAllViews()
        root.addView(fresh)
    }

    /** One paired server: where it is, whether uploads work, its sending switch, and Unpair. */
    private fun card(archive: Setup) {
        val id = archive.id
        val box = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(dp(16), dp(4), dp(16), dp(16))
            background = GradientDrawable().apply {
                cornerRadius = dp(12).toFloat()
                setStroke(dp(1), 0x66808080)
            }
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = dp(12) }
        }
        content?.addView(box)
        text(archive.host, 18f, bold = true, into = box)
        val last = Status.lastUpload(this, id)
        val waiting = Queue.get(this).waiting(id)
        val problem = Status.problem(this, id)
        text(
            (if (last == 0L) "Nothing uploaded yet." else "Last upload ${ago(last)}.") +
                (if (waiting > 0) " $waiting waiting." else ""),
            14f, top = 4, into = box,
        )
        if (problem != null && (waiting > 0 || last == 0L)) warn(text(problem, 14f, top = 4, into = box))

        val on = Status.sendingOn(this, id)
        box.addView(
            Switch(this).apply {
                text = "Send texts queued there from this phone"
                textSize = 16f
                isChecked = on
                layoutParams = LinearLayout.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
                ).apply { topMargin = dp(12) }
                setOnCheckedChangeListener { _, checked -> setSending(id, checked) }
            },
        )
        if (on) {
            if (!granted(Manifest.permission.SEND_SMS)) {
                warn(text("pVault needs permission to send SMS.", 14f, top = 4, into = box))
                button("Allow sending", top = 4, into = box) { askSend() }
            } else {
                val sent = Status.lastSent(this, id)
                text(if (sent == 0L) "Waiting for a text to send." else "Last text sent ${ago(sent)}.", 14f, top = 4, into = box)
                Status.sendNote(this, id)?.let { warn(text(it, 14f, top = 4, into = box)) }
            }
        }
        button("Unpair", into = box) {
            AlertDialog.Builder(this)
                .setTitle("Unpair ${archive.host}?")
                .setMessage("This phone stops copying texts to it and sending for it, and forgets its key. Texts already in that archive stay there.")
                .setPositiveButton("Unpair") { _, _ -> unpair(id) }
                .setNegativeButton("Cancel", null)
                .show()
        }
    }

    /** For a server whose code cannot be scanned: paste the private phone setup it shows. */
    private fun pasteForm() {
        text("Paste the private phone setup", 18f, bold = true, top = 28)
        text("Copy it from Connect a phone in pVault, or from your self-hosted server's pVault.json.", 14f, top = 4)
        val field = EditText(this).apply {
            hint = "Private phone setup"
            setText(draft)
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS or InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD
            typeface = Typeface.MONOSPACE
            textSize = 13f
            minLines = 3
            maxLines = 6
            layoutParams = LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.WRAP_CONTENT,
            ).apply { topMargin = dp(12) }
        }
        content?.addView(field)
        button("Paste from clipboard") {
            val clip = (getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager).primaryClip
            val pasted = clip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString().orEmpty()
            if (pasted.isEmpty()) toast("The clipboard is empty.") else field.setText(pasted)
        }
        button("Pair") {
            draft = field.text.toString()
            val setup = Setup.parse(draft, allowHttp = debuggable)
            if (setup == null) {
                pairingError = "That is not a pVault phone setup. Copy it again, including the braces."
                render()
            } else {
                pairingError = null
                confirmPairing(setup)
            }
        }
        button("Cancel") {
            pasting = false
            draft = ""
            pairingError = null
            render()
        }
    }

    private fun askSms() {
        askedSms = true
        requestPermissions(arrayOf(Manifest.permission.RECEIVE_SMS, Manifest.permission.READ_SMS), 1)
    }

    private fun askSend() {
        val wanted = mutableListOf(Manifest.permission.SEND_SMS, Manifest.permission.READ_SMS)
        if (Build.VERSION.SDK_INT >= 33) wanted.add(Manifest.permission.POST_NOTIFICATIONS)
        requestPermissions(wanted.toTypedArray(), 2)
    }

    private fun setSending(id: String, on: Boolean) {
        Status.setSending(this, id, on)
        Status.sendNote(this, id, null)
        val ready = granted(Manifest.permission.SEND_SMS) &&
            (Build.VERSION.SDK_INT < 33 || granted(Manifest.permission.POST_NOTIFICATIONS))
        if (on && !ready) askSend() else SendService.sync(this)
        render()
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        SentSync.collect(this, Setup.all(this))
        if (requestCode == 2 && granted(Manifest.permission.SEND_SMS)) SendService.sync(this)
        render()
    }

    private fun openAppInfo() {
        startActivity(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
    }

    private fun unpair(id: String) {
        Setup.find(this, id)?.let { Pairing.leave(this, it) }
        render()
    }

    private fun toast(words: String) = Toast.makeText(this, words, Toast.LENGTH_LONG).show()
}
