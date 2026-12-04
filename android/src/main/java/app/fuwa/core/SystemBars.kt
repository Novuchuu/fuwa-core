package app.fuwa.core

import android.app.Activity
import android.view.View
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat

/**
 * targetSdk 37 cannot leave edge-to-edge, and env(safe-area-inset-*) stays 0 on WebView before 144.
 * Pad the page by the status bar, the display cutout, the gesture bar and the keyboard, so those bars
 * do not cover it. The padding shows the activity's own window background, which each app sets to its page colour.
 * Call this from MainActivity.onCreate, after super.onCreate, and keep enableEdgeToEdge().
 */
fun Activity.padForSystemBars() {
  val content = findViewById<View>(android.R.id.content) ?: return
  ViewCompat.setOnApplyWindowInsetsListener(content) { view, insets ->
    val bars = insets.getInsets(WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout())
    val ime = insets.getInsets(WindowInsetsCompat.Type.ime()).bottom
    view.setPadding(bars.left, bars.top, bars.right, maxOf(bars.bottom, ime))
    WindowInsetsCompat.CONSUMED
  }
  ViewCompat.requestApplyInsets(content)
}
