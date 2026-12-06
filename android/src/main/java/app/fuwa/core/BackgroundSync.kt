package app.fuwa.core

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.os.SystemClock

/**
 * Optional background sync. Off until [setEnabled] is called with true.
 * An inexact alarm, about every 30 minutes, and only while Wi-Fi is connected.
 * No notification, and no server. The app registers [Tick] and, when [due] is set, runs its own sync
 * with devices it has already paired. The merge stays in the app.
 *
 * [setEnabled], [due] and [clearDue] are `@JvmStatic`. Rust looks them up as static Java methods.
 * A Kotlin `object` method without that annotation is an instance method, and the lookup throws.
 */
object BackgroundSync {
  const val ACTION = "app.fuwa.core.BACKGROUND_SYNC"
  private const val PREF = "fuwa-background"
  private const val ON = "on"
  private const val DUE = "due"
  private const val INTERVAL_MS = 30 * 60 * 1000L

  @JvmStatic
  fun setEnabled(context: Context, on: Boolean) {
    prefs(context).edit().putBoolean(ON, on).apply()
    if (on) schedule(context) else cancel(context)
  }

  fun enabled(context: Context): Boolean = prefs(context).getBoolean(ON, false)

  /** True after a tick found Wi-Fi. The app clears it once it has synced. */
  @JvmStatic
  fun due(context: Context): Boolean = prefs(context).getBoolean(DUE, false)

  @JvmStatic
  fun clearDue(context: Context) {
    prefs(context).edit().putBoolean(DUE, false).apply()
  }

  fun onWifi(context: Context): Boolean {
    val cm = context.getSystemService(ConnectivityManager::class.java) ?: return false
    val network = cm.activeNetwork ?: return false
    val caps = cm.getNetworkCapabilities(network) ?: return false
    return caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)
  }

  fun schedule(context: Context) {
    if (!enabled(context)) return
    val am = context.getSystemService(AlarmManager::class.java) ?: return
    am.set(AlarmManager.ELAPSED_REALTIME, SystemClock.elapsedRealtime() + INTERVAL_MS, pending(context))
  }

  fun cancel(context: Context) {
    val am = context.getSystemService(AlarmManager::class.java) ?: return
    am.cancel(pending(context))
    clearDue(context)
  }

  private fun prefs(context: Context) = context.getSharedPreferences(PREF, Context.MODE_PRIVATE)

  private fun pending(context: Context): PendingIntent {
    val intent = Intent(context, Tick::class.java).setAction(ACTION)
    return PendingIntent.getBroadcast(context, 0, intent, PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
  }

  class Tick : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
      if (!enabled(context)) return
      if (onWifi(context)) prefs(context).edit().putBoolean(DUE, true).apply()
      schedule(context)
    }
  }
}
