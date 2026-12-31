package io.github.anscarlett.solidcraft

import android.app.NativeActivity
import android.graphics.Rect
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.inputmethod.InputMethodManager

/**
 * The Rust app's activity, with what only the Android side can do: full screen, and keeping the
 * side edges for the app's swipe-in bars instead of the system's Back swipe.
 */
class MainActivity : NativeActivity() {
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
}
