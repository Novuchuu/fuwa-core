package app.fuwa.core

import android.content.Context
import android.net.Uri
import androidx.documentfile.provider.DocumentFile

/**
 * Read and write encrypted blobs in a Storage Access Framework tree (for example a Google Drive folder).
 * Rust calls these as `@JvmStatic` methods. No network APIs — only the URI the person chose.
 */
object AwayFolder {
  @JvmStatic
  fun listBins(context: Context, treeUri: String, appDir: String): Array<String> {
    val tree = workTree(context, treeUri, appDir) ?: return emptyArray()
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
    return out.toTypedArray()
  }

  @JvmStatic
  fun readFile(context: Context, treeUri: String, appDir: String, fileName: String): ByteArray? {
    if (!safeName(fileName)) return null
    val doc = workTree(context, treeUri, appDir)?.findFile(fileName) ?: return null
    return try {
      context.contentResolver.openInputStream(doc.uri)?.use { it.readBytes() }
    } catch (_: Exception) {
      null
    }
  }

  @JvmStatic
  fun writeFile(context: Context, treeUri: String, appDir: String, fileName: String, bytes: ByteArray): Boolean {
    if (!safeName(fileName)) return false
    val tree = workTree(context, treeUri, appDir) ?: return false
    val tmpName = "$fileName.tmp"
    return try {
      tree.findFile(tmpName)?.delete()
      tree.findFile(fileName)?.delete()
      val tmp = tree.createFile("application/octet-stream", tmpName) ?: return false
      context.contentResolver.openOutputStream(tmp.uri)?.use { it.write(bytes) } ?: return false
      val finalDoc = tree.findFile(fileName)
      if (finalDoc != null) {
        finalDoc.delete()
      }
      val renamed = tmp.renameTo(fileName)
      if (renamed) return true
      val dest = tree.createFile("application/octet-stream", fileName) ?: return false
      context.contentResolver.openOutputStream(dest.uri)?.use { it.write(bytes) } ?: return false
      tmp.delete()
      true
    } catch (_: Exception) {
      false
    }
  }

  @JvmStatic
  fun deleteFile(context: Context, treeUri: String, appDir: String, fileName: String): Boolean {
    if (!safeName(fileName)) return false
    return workTree(context, treeUri, appDir)?.findFile(fileName)?.delete() == true
  }

  private fun workTree(context: Context, treeUri: String, appDir: String): DocumentFile? {
    val root = tree(context, treeUri) ?: return null
  if (appDir.isBlank()) return root
    var sub = root.findFile(appDir)
    if (sub == null || !sub.isDirectory) {
      sub = root.createDirectory(appDir)
    }
    return sub
  }

  private fun tree(context: Context, treeUri: String): DocumentFile? {
    return try {
      DocumentFile.fromTreeUri(context, Uri.parse(treeUri))
    } catch (_: Exception) {
      null
    }
  }

  private fun safeName(name: String): Boolean =
    name.matches(Regex("^fuwa-[a-fA-F0-9]{1,32}(-snap-[0-9]+)?\\.bin(\\.tmp)?$"))
}