package io.github.anscarlett.solidcraft

import android.app.Activity
import android.app.NativeActivity
import android.content.Intent
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.provider.OpenableColumns
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.inputmethod.InputMethodManager
import android.widget.Toast
import java.io.File
import java.util.concurrent.Executors

/**
 * The Rust app's activity, with what only the Android side can do: full screen, and keeping the
 * side edges for the app's swipe-in bars instead of the system's Back swipe.
 */
class MainActivity : NativeActivity() {
    /*
     * Files. The Rust app works with paths, Android's file picker with documents: each picked
     * document has a working copy in the app's own storage. An opened one is copied in first, and
     * whatever the app writes to a working copy is copied back out to its document.
     */

    /** The answer to the last pick, until Rust takes it: a path, or empty for none. */
    @Volatile private var picked: String? = null

    /** The file name asked for by a save, to give the document an extension if it lost it. */
    private var wanted = ""

    /** One thread for all copying, so two writes of a document never overlap. */
    private val copier = Executors.newSingleThreadExecutor()

    /** When each working copy was last the same as its document. */
    private val copied = HashMap<String, Long>()

    private val ticker = Handler(Looper.getMainLooper())

    private val tick = object : Runnable {
        override fun run() {
            writeBack()
            ticker.postDelayed(this, 1000)
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        ticker.postDelayed(tick, 1000)
    }

    override fun onPause() {
        writeBack()
        super.onPause()
    }

    override fun onDestroy() {
        ticker.removeCallbacks(tick)
        super.onDestroy()
    }

    /** Called from Rust: choose a document to open. */
    fun pickOpen() {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).addCategory(Intent.CATEGORY_OPENABLE).setType("*/*")
        launch(intent, OPEN)
    }

    /** Called from Rust: choose where to save a file of this name. */
    fun pickSave(name: String) {
        wanted = name
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT)
            .addCategory(Intent.CATEGORY_OPENABLE)
            .setType("application/octet-stream")
            .putExtra(Intent.EXTRA_TITLE, name)
        launch(intent, SAVE)
    }

    /** Called from Rust each frame while a pick is out: null until there is an answer. */
    fun takePicked(): String? {
        val answer = picked
        if (answer != null) picked = null
        return answer
    }

    private fun launch(intent: Intent, request: Int) {
        picked = null
        runOnUiThread {
            try {
                startActivityForResult(intent, request)
            } catch (e: Exception) {
                failed("No file picker: ${e.message}")
            }
        }
    }

    @Deprecated("NativeActivity has no result registry to use instead")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != OPEN && requestCode != SAVE) return
        val uri = data?.data
        if (resultCode != Activity.RESULT_OK || uri == null) {
            picked = ""
            return
        }
        // Kept, so that saving a design opened last week still reaches its document.
        val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
        try {
            contentResolver.takePersistableUriPermission(uri, data.flags and flags)
        } catch (e: SecurityException) {
            // Some providers grant access for this run only.
        }
        copier.execute {
            try {
                var name = displayName(uri) ?: "design"
                if (requestCode == SAVE && !name.contains('.') && wanted.contains('.')) {
                    name += "." + wanted.substringAfterLast('.')
                }
                val folder = File(filesDir, "documents/${System.currentTimeMillis()}")
                folder.mkdirs()
                val file = File(folder, name.replace('/', '_'))
                if (requestCode == OPEN) {
                    contentResolver.openInputStream(uri)!!.use { from -> file.outputStream().use { from.copyTo(it) } }
                }
                documents().edit().putString(file.absolutePath, uri.toString()).apply()
                copied[file.absolutePath] = file.lastModified()
                picked = file.absolutePath
            } catch (e: Exception) {
                failed("Could not read the file: ${e.message}")
            }
        }
    }

    private fun writeBack() {
        copier.execute {
            for ((path, uri) in documents().all) {
                val file = File(path)
                val changed = file.lastModified()
                if (!file.isFile || file.length() == 0L) continue
                // A copy from an earlier run counts as unchanged until it is written again.
                val last = copied.getOrPut(path) { changed }
                if (changed == last) continue
                copied[path] = changed
                try {
                    contentResolver.openOutputStream(Uri.parse(uri as String), "wt")!!.use { to ->
                        file.inputStream().use { it.copyTo(to) }
                    }
                } catch (e: Exception) {
                    say("Could not save ${file.name}: ${e.message}")
                }
            }
        }
    }

    private fun documents() = getSharedPreferences("documents", MODE_PRIVATE)

    private fun displayName(uri: Uri): String? =
        contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use {
            if (it.moveToFirst()) it.getString(0) else null
        }

    private fun failed(why: String) {
        say(why)
        picked = ""
    }

    private fun say(what: String) = runOnUiThread { Toast.makeText(this, what, Toast.LENGTH_LONG).show() }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            fullScreen()
            claimSideEdges()
        }
    }

    /** Called from Rust as a text field takes or leaves the keyboard. */
    fun setKeyboard(show: Boolean) {
        runOnUiThread {
            val input = getSystemService(InputMethodManager::class.java)
            val view = window.decorView
            if (show) {
                view.isFocusableInTouchMode = true
                view.requestFocus()
                input.showSoftInput(view, InputMethodManager.SHOW_FORCED)
            } else {
                input.hideSoftInputFromWindow(view.windowToken, 0)
            }
        }
    }

    private fun fullScreen() {
        if (Build.VERSION.SDK_INT >= 30) {
            window.insetsController?.let {
                it.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                it.hide(WindowInsets.Type.systemBars())
            }
        } else {
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = (View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                or View.SYSTEM_UI_FLAG_FULLSCREEN
                or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
                or View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                or View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                or View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION)
        }
    }

    private fun claimSideEdges() {
        val view = window.decorView
        view.post {
            val width = (32 * resources.displayMetrics.density).toInt()
            view.systemGestureExclusionRects = listOf(
                Rect(0, 0, width, view.height),
                Rect(view.width - width, 0, view.width, view.height),
            )
        }
    }

    private companion object {
        const val OPEN = 1
        const val SAVE = 2
    }
}
