package app.fuwa.core

import android.content.Intent
import android.webkit.JavascriptInterface
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity

/** System folder picker for away-folder sync. Create once in MainActivity and register [js] on the WebView. */
class AwayPicker(private val activity: AppCompatActivity) {
  @Volatile private var pending: String? = null
  private val launcher: ActivityResultLauncher<Intent> =
    activity.registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
      val uri = result.data?.data ?: return@registerForActivityResult
      // Keep only the read/write grants the picker actually gave; asking for more throws.
      val granted = (result.data?.flags ?: 0) and
        (Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
      val flags = if (granted != 0) granted else Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
      try {
        activity.contentResolver.takePersistableUriPermission(uri, flags)
      } catch (e: Exception) {
        android.util.Log.w("FuwaAway", "pick: couldn't keep folder permission: " + e.javaClass.simpleName + ": " + (e.message ?: ""))
        return@registerForActivityResult
      }
      pending = uri.toString()
    }

  val js =
    object {
      @JavascriptInterface
      fun startPick() {
        activity.runOnUiThread {
          if (activity.isFinishing) return@runOnUiThread
          val intent =
            Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
              addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                  Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                  Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION or
                  Intent.FLAG_GRANT_PREFIX_URI_PERMISSION
              )
            }
          launcher.launch(intent)
        }
      }

      @JavascriptInterface
      fun takeResult(): String {
        val u = pending ?: return ""
        pending = null
        return u
      }
    }
}