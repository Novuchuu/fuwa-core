package app.fuwa.core

import android.content.Intent
import android.webkit.JavascriptInterface
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity

/** System folder picker for away-folder sync. Create once in MainActivity and register [js] on the WebView. */
class AwayPicker(activity: AppCompatActivity) {
  private var pending: String? = null
  private val launcher: ActivityResultLauncher<Intent> =
    activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
      val uri = result.data?.data ?: return@registerForActivityResult
      val flags = Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
      try {
        activity.contentResolver.takePersistableUriPermission(uri, flags)
      } catch (_: Exception) {
        return@registerForActivityResult
      }
      pending = uri.toString()
    }

  val js =
    object {
      @JavascriptInterface
      fun startPick() {
        val intent =
          Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
              Intent.FLAG_GRANT_READ_URI_PERMISSION or
                Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
            )
          }
        launcher.launch(intent)
      }

      @JavascriptInterface
      fun takeResult(): String {
        val u = pending ?: return ""
        pending = null
        return u
      }
    }
}