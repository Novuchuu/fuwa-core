package app.fuwa.core

import android.content.Context
import android.net.Uri
import androidx.documentfile.provider.DocumentFile

/**
 * Read and write encrypted blobs in a Storage Access Framework tree (for example a Google Drive folder).
 * Rust calls these as `@JvmStatic` methods. No network APIs — only the URI the person chose.
 *
 * Every method Rust calls catches `Throwable` and returns an empty/false result instead of throwing.
 * A Java exception left pending when a JNI call returns makes Android abort the whole app, and
 * providers such as Google Drive can throw (SecurityException on a stale permission, a null
 * DocumentFile, provider errors). A folder problem must only mean "couldn't use the folder".
 */
object AwayFolder {
  @JvmStatic
  fun listBins(context: Context, treeUri: String, appDir: String): Array<String> =
    safely(emptyArray()) {
      val tree = workTree(context, treeUri, appDir) ?: return@safely emptyArray()
      val out = ArrayList<String>()
      for (child in tree.listFiles()) {
        val name = child.name ?: continue
        val id = when {
          name.startsWith("fuwa-") && name.endsWith(".bin") -> name.removePrefix("fuwa-").removeSuffix(".bin")
          else -> continue
        }
        if (id.isEmpty() || id.length > 64) continue
        out.add(id)
        if (out.size >= 16) break
      }
      out.sort()
      out.toTypedArray()
    }

  @JvmStatic
  fun readFile(context: Context, treeUri: String, appDir: String, fileName: String): ByteArray? =
    safely(null) {
      if (!safeName(fileName)) return@safely null
      val doc = workTree(context, treeUri, appDir)?.findFile(fileName) ?: return@safely null
      context.contentResolver.openInputStream(doc.uri)?.use { it.readBytes() }
    }

  @JvmStatic
  fun writeFile(context: Context, treeUri: String, appDir: String, fileName: String, bytes: ByteArray): Boolean =
    safely(false) {
      if (!safeName(fileName)) return@safely false
      val tree = workTree(context, treeUri, appDir) ?: return@safely false
      val tmpName = "$fileName.tmp"
      tree.findFile(tmpName)?.delete()
      tree.findFile(fileName)?.delete()
      val tmp = tree.createFile("application/octet-stream", tmpName) ?: return@safely false
      context.contentResolver.openOutputStream(tmp.uri)?.use { it.write(bytes) } ?: return@safely false
      val finalDoc = tree.findFile(fileName)
      if (finalDoc != null) {
        finalDoc.delete()
      }
      val renamed = tmp.renameTo(fileName)
      if (renamed) return@safely true
      val dest = tree.createFile("application/octet-stream", fileName) ?: return@safely false
      context.contentResolver.openOutputStream(dest.uri)?.use { it.write(bytes) } ?: return@safely false
      tmp.delete()
      true
    }

  @JvmStatic
  fun deleteFile(context: Context, treeUri: String, appDir: String, fileName: String): Boolean =
    safely(false) {
      if (!safeName(fileName)) return@safely false
      workTree(context, treeUri, appDir)?.findFile(fileName)?.delete() == true
    }

  private inline fun <T> safely(fallback: T, block: () -> T): T =
    try {
      block()
    } catch (_: Throwable) {
      fallback
    }

  /** This app's subfolder inside the picked folder. Null when it is missing and can't be made. */
  private fun workTree(context: Context, treeUri: String, appDir: String): DocumentFile? {
    val root = tree(context, treeUri) ?: return null
    if (appDir.isBlank()) return root
    if (!root.canRead()) return null
    val sub = root.findFile(appDir)
    if (sub != null && sub.isDirectory) return sub
    if (sub != null) return null
    if (!root.canWrite()) return null
    val made = root.createDirectory(appDir) ?: return null
    // Some providers answer with a renamed copy ("focus (1)") when the name is taken; use the real one if it is there.
    if (made.name != null && made.name != appDir) {
      val again = root.findFile(appDir)
      if (again != null && again.isDirectory) return again
    }
    return made
  }

  private fun tree(context: Context, treeUri: String): DocumentFile? {
    return try {
      DocumentFile.fromTreeUri(context, Uri.parse(treeUri))
    } catch (_: Throwable) {
      null
    }
  }

  private fun safeName(name: String): Boolean =
    name.matches(Regex("^fuwa-[a-fA-F0-9]{1,32}(-snap-[0-9]+)?\\.bin(\\.tmp)?$"))
}
