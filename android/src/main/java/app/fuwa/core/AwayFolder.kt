package app.fuwa.core

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.util.Log

/**
 * Read and write encrypted blobs in a Storage Access Framework tree (for example a Google Drive folder).
 * Rust calls these as `@JvmStatic` methods. No network APIs; only the URI the person chose.
 *
 * Uses DocumentsContract directly instead of DocumentFile, so the tree URI is always addressed with
 * getTreeDocumentId and every provider error can be reported. Nothing throws across JNI: a Java
 * exception left pending when a JNI call returns makes Android abort the app. Instead each call
 * returns "" on success or a short reason (failing step plus exception class and message), which
 * Rust shows in the Sync status line. Every failure is also logged with Log.w("FuwaAway", ...).
 */
object AwayFolder {
  private const val TAG = "FuwaAway"
  private const val MIME_BIN = "application/octet-stream"
  private const val PERMISSION_LOST = "Folder permission lost, pick the folder again"

  private class Fail(val step: String, message: String) : Exception(message)

  private data class Child(val id: String, val name: String, val mime: String) {
    val isDir: Boolean get() = mime == DocumentsContract.Document.MIME_TYPE_DIR
  }

  /** Document ids listed in a folder: [id, ...]; on failure a single entry "ERR:<reason>". */
  @JvmStatic
  fun listBins(context: Context, treeUri: String, appDir: String): Array<String> {
    return try {
      val tree = tree(treeUri)
      checkPermission(context, tree)
      val dir = workDir(context, tree, appDir, create = false) ?: return emptyArray()
      val out = ArrayList<String>()
      for (c in children(context, tree, dir)) {
        if (c.isDir) continue
        val id = binId(c.name) ?: continue
        if (!out.contains(id)) out.add(id)
        if (out.size >= 16) break
      }
      out.sort()
      out.toTypedArray()
    } catch (t: Throwable) {
      arrayOf("ERR:" + reason("list", t))
    }
  }

  /** File bytes, or null when the file is missing or unreadable. */
  @JvmStatic
  fun readFile(context: Context, treeUri: String, appDir: String, fileName: String): ByteArray? {
    return try {
      if (!safeName(fileName)) return null
      val tree = tree(treeUri)
      checkPermission(context, tree)
      val dir = workDir(context, tree, appDir, create = false) ?: return null
      val doc = findBin(context, tree, dir, fileName) ?: return null
      context.contentResolver.openInputStream(docUri(tree, doc.id))?.use { it.readBytes() }
    } catch (t: Throwable) {
      reason("read", t)
      null
    }
  }

  /** "" when written, otherwise the reason. Writes in place; no temp file and no rename (Drive supports neither well). */
  @JvmStatic
  fun writeFile(context: Context, treeUri: String, appDir: String, fileName: String, bytes: ByteArray): String {
    return try {
      if (!safeName(fileName)) return "write: bad file name"
      val tree = tree(treeUri)
      checkPermission(context, tree)
      val dir = workDir(context, tree, appDir, create = true)
        ?: throw Fail("mkdir", "couldn't open or create the " + appDir + " folder")
      val existing = findBin(context, tree, dir, fileName)
      if (existing != null && writeInto(context, docUri(tree, existing.id), bytes)) return ""
      if (existing != null) {
        // Overwriting in place failed: replace the document.
        try {
          DocumentsContract.deleteDocument(context.contentResolver, docUri(tree, existing.id))
        } catch (t: Throwable) {
          Log.w(TAG, "write: delete before recreate failed: " + describe(t))
        }
      }
      val created = try {
        DocumentsContract.createDocument(context.contentResolver, docUri(tree, dir), MIME_BIN, fileName)
      } catch (t: Throwable) {
        throw Fail("write", "create failed: " + describe(t))
      } ?: throw Fail("write", "the folder provider did not create " + fileName)
      if (!writeInto(context, created, bytes)) {
        // Some providers hand back a URI that can't be opened; look the file up again by name.
        val again = findBin(context, tree, dir, fileName)
        if (again == null || !writeInto(context, docUri(tree, again.id), bytes)) {
          throw Fail("write", "couldn't open " + fileName + " for writing")
        }
      }
      ""
    } catch (t: Throwable) {
      reason("write", t)
    }
  }

  /** "" when deleted or already gone, otherwise the reason. */
  @JvmStatic
  fun deleteFile(context: Context, treeUri: String, appDir: String, fileName: String): String {
    return try {
      if (!safeName(fileName)) return ""
      val tree = tree(treeUri)
      checkPermission(context, tree)
      val dir = workDir(context, tree, appDir, create = false) ?: return ""
      val doc = findBin(context, tree, dir, fileName) ?: return ""
      if (DocumentsContract.deleteDocument(context.contentResolver, docUri(tree, doc.id))) "" else "delete: provider refused"
    } catch (t: Throwable) {
      reason("delete", t)
    }
  }

  private fun tree(treeUri: String): Uri {
    val u = Uri.parse(treeUri)
    if (!DocumentsContract.isTreeUri(u)) throw Fail("folder", "the saved folder link is not a folder")
    return u
  }

  /** The picked tree itself, addressed by its tree document id. */
  private fun rootDocUri(tree: Uri): Uri =
    DocumentsContract.buildDocumentUriUsingTree(tree, DocumentsContract.getTreeDocumentId(tree))

  private fun docUri(tree: Uri, docId: String): Uri = DocumentsContract.buildDocumentUriUsingTree(tree, docId)

  private fun childrenUri(tree: Uri, parentId: String): Uri =
    DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId)

  private fun checkPermission(context: Context, tree: Uri) {
    val held = try {
      context.contentResolver.persistedUriPermissions.any {
        it.uri == tree && it.isReadPermission && it.isWritePermission
      }
    } catch (_: Throwable) {
      true
    }
    if (!held) throw Fail("permission", PERMISSION_LOST)
  }

  private fun children(context: Context, tree: Uri, parentId: String): List<Child> {
    val proj = arrayOf(
      DocumentsContract.Document.COLUMN_DOCUMENT_ID,
      DocumentsContract.Document.COLUMN_DISPLAY_NAME,
      DocumentsContract.Document.COLUMN_MIME_TYPE,
    )
    val cursor = try {
      context.contentResolver.query(childrenUri(tree, parentId), proj, null, null, null)
    } catch (t: Throwable) {
      throw Fail("list", describe(t))
    } ?: throw Fail("list", "the folder provider returned nothing")
    val out = ArrayList<Child>()
    cursor.use { c ->
      while (c.moveToNext()) {
        val id = c.getString(0) ?: continue
        val name = c.getString(1) ?: continue
        out.add(Child(id, name, c.getString(2) ?: ""))
      }
    }
    return out
  }

  /** Document id of this app's subfolder. Drive may answer createDocument with a different id, so look it up again by name. */
  private fun workDir(context: Context, tree: Uri, appDir: String, create: Boolean): String? {
    val rootId = DocumentsContract.getTreeDocumentId(tree)
    if (appDir.isBlank()) return rootId
    findDir(context, tree, rootId, appDir)?.let { return it }
    if (!create) return null
    val made = try {
      DocumentsContract.createDocument(context.contentResolver, rootDocUri(tree), DocumentsContract.Document.MIME_TYPE_DIR, appDir)
    } catch (t: Throwable) {
      throw Fail("mkdir", describe(t))
    }
    findDir(context, tree, rootId, appDir)?.let { return it }
    if (made != null) return DocumentsContract.getDocumentId(made)
    throw Fail("mkdir", "the folder provider did not create the " + appDir + " folder")
  }

  private fun findDir(context: Context, tree: Uri, parentId: String, name: String): String? =
    children(context, tree, parentId).firstOrNull { it.isDir && it.name == name }?.id

  /** The file with this name, or a provider-renamed copy such as "name (1)". */
  private fun findBin(context: Context, tree: Uri, dirId: String, fileName: String): Child? {
    val all = children(context, tree, dirId).filter { !it.isDir }
    return all.firstOrNull { it.name == fileName } ?: all.firstOrNull { sameName(it.name, fileName) }
  }

  private fun writeInto(context: Context, uri: Uri, bytes: ByteArray): Boolean {
    for (mode in arrayOf("w", "wt", "rwt")) {
      try {
        val out = context.contentResolver.openOutputStream(uri, mode) ?: continue
        out.use {
          it.write(bytes)
          it.flush()
        }
        return true
      } catch (t: Throwable) {
        Log.w(TAG, "write: openOutputStream(" + mode + ") failed: " + describe(t))
      }
    }
    return false
  }

  private fun reason(step: String, t: Throwable): String {
    val r = if (t is Fail) {
      if (t.message == PERMISSION_LOST) PERMISSION_LOST else t.step + ": " + (t.message ?: "")
    } else {
      step + ": " + describe(t)
    }
    Log.w(TAG, r, t)
    return r.take(300)
  }

  private fun describe(t: Throwable): String {
    val name = t.javaClass.simpleName
    val msg = t.message?.trim().orEmpty()
    return if (msg.isEmpty()) name else name + ": " + msg
  }

  private val BIN = Regex("^fuwa-([a-fA-F0-9]{1,32}(?:-snap-[0-9]+)?)\\.bin(?: \\(\\d+\\))?$")

  /** Id part of a bin file name, ignoring a Drive " (1)" duplicate suffix. */
  fun binId(name: String): String? = BIN.find(name)?.groupValues?.get(1)

  fun sameName(actual: String, wanted: String): Boolean {
    if (actual == wanted) return true
    val a = binId(actual) ?: return false
    val w = binId(wanted) ?: return false
    return a == w
  }

  private fun safeName(name: String): Boolean =
    name.matches(Regex("^fuwa-[a-fA-F0-9]{1,32}(-snap-[0-9]+)?\\.bin$"))
}
