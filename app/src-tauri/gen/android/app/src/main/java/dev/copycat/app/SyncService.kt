package dev.copycat.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.net.wifi.WifiManager
import android.os.IBinder
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

// Keeps Copycat's process alive once the user leaves the app, so the node keeps
// receiving clips and ShareActivity finds it running. The node itself lives in
// the process, not here, and only MainActivity can start it. That is why this
// is not sticky: a service Android restarted alone would have no node to serve.
class SyncService : Service() {
  // MainActivity's lock goes when its screen does, and mDNS must outlive that.
  private var multicastLock: WifiManager.MulticastLock? = null

  override fun onCreate() {
    super.onCreate()
    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
    multicastLock = wifi.createMulticastLock("copycat-sync").apply {
      setReferenceCounted(false)
      acquire()
    }
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == ACTION_STOP) {
      stopForeground(STOP_FOREGROUND_REMOVE)
      stopSelf()
    } else {
      startForeground(NOTIFICATION_ID, notification())
    }
    return START_NOT_STICKY
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onDestroy() {
    multicastLock?.release()
    super.onDestroy()
  }

  private fun notification(): Notification {
    getSystemService(NotificationManager::class.java).createNotificationChannel(
      NotificationChannel(
        CHANNEL,
        getString(R.string.sync_channel),
        NotificationManager.IMPORTANCE_LOW,
      ),
    )
    val open = PendingIntent.getActivity(
      this,
      0,
      Intent(this, MainActivity::class.java),
      PendingIntent.FLAG_IMMUTABLE,
    )
    val stop = PendingIntent.getService(
      this,
      0,
      Intent(this, SyncService::class.java).setAction(ACTION_STOP),
      PendingIntent.FLAG_IMMUTABLE,
    )
    // Copy anywhere, then tap the notification itself: works in apps whose
    // menus have no Copycat entry. A tap and not a button, because a quiet
    // notification shows collapsed and its buttons cost a second tap.
    val send = PendingIntent.getActivity(
      this,
      1,
      Intent(this, SendClipboardActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
      PendingIntent.FLAG_IMMUTABLE,
    )
    return NotificationCompat.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_notification)
      .setContentTitle(getString(R.string.sync_running))
      .setContentText(getString(R.string.sync_tap_to_send))
      .setContentIntent(send)
      .addAction(0, getString(R.string.sync_open), open)
      .addAction(0, getString(R.string.sync_stop), stop)
      .setOngoing(true)
      .build()
  }

  companion object {
    private const val CHANNEL = "sync"
    private const val NOTIFICATION_ID = 1
    private const val ACTION_STOP = "dev.copycat.app.STOP_SYNC"

    // Android refuses this from the background, so call it only with a screen up.
    fun start(context: Context) {
      ContextCompat.startForegroundService(context, Intent(context, SyncService::class.java))
    }

    fun stop(context: Context) {
      context.stopService(Intent(context, SyncService::class.java))
    }
  }
}
