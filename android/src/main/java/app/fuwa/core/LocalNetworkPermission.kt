package app.fuwa.core

import android.Manifest
import android.content.pm.PackageManager
import android.os.Build
import android.webkit.JavascriptInterface
import android.webkit.WebView
import androidx.activity.result.ActivityResultCaller
import androidx.activity.result.contract.ActivityResultContracts

/** Register with the activity before it starts. Only a user-initiated Wi-Fi action asks for access. */
class LocalNetworkPermission(caller: ActivityResultCaller) {
  private var web: WebView? = null
  private val launcher = caller.registerForActivityResult(ActivityResultContracts.RequestPermission()) {
    notifyPage()
  }

  fun attach(view: WebView) {
    if (Build.VERSION.SDK_INT < 37) return
    web = view
    view.addJavascriptInterface(this, "FuwaLocalNetwork")
  }

  @JavascriptInterface
  fun granted(): Boolean =
    web?.context?.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED

  @JavascriptInterface
  fun request() {
    web?.post {
      try {
        launcher.launch(Manifest.permission.ACCESS_LOCAL_NETWORK)
      } catch (_: IllegalStateException) {
        notifyPage()
      }
    }
  }

  private fun notifyPage() {
    web?.post {
      try {
        web?.evaluateJavascript("window.dispatchEvent(new Event('fuwa-local-network-result'))", null)
      } catch (_: IllegalStateException) {
      }
    }
  }
}
