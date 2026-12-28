package io.github.anscarlett.solidcraft

import android.app.NativeActivity
import android.graphics.Rect
import android.os.Build
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController

/**
 * The Rust app's activity, with what only the Android side can do: full screen, and keeping the
 * left edge for the app's swipe-in model tree instead of the system's Back swipe. The right edge
 * is left alone, so Back still works there.
 */
class MainActivity : NativeActivity() {
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) {
            fullScreen()
            claimLeftEdge()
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

    private fun claimLeftEdge() {
        val view = window.decorView
        view.post {
            val width = (32 * resources.displayMetrics.density).toInt()
            view.systemGestureExclusionRects = listOf(Rect(0, 0, width, view.height))
        }
    }
}
