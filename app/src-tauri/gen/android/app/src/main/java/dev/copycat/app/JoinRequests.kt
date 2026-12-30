package dev.copycat.app

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.core.app.NotificationCompat

// A device asking to join the group, as a notification with Approve and Deny,
// so it can be answered without opening Copycat — the desktop shows the same
// request as a dialog. lib.rs posts and clears these from the node's pairing
// events; the buttons go to JoinRequestReceiver.
class JoinRequests(private val context: Context) {
  private val manager = context.getSystemService(NotificationManager::class.java)

  init {
    manager.createNotificationChannel(
      NotificationChannel(
        CHANNEL,
        context.getString(R.string.join_channel),
        NotificationManager.IMPORTANCE_HIGH,
      ),
    )
  }

  // Called from lib.rs. `words` are the three the other screen shows too.
  fun show(deviceId: String, publicKey: String, name: String, words: String) =
    post(deviceId, publicKey, context.getString(R.string.join_title, name), words)

  // Called from lib.rs for a device already in the group, meeting this one
  // for the first time: same request, the title says so instead of "join".
  fun showMember(deviceId: String, publicKey: String, name: String, words: String) =
    post(deviceId, publicKey, context.getString(R.string.join_title_member, name), words)

  // Called from lib.rs for a request of our own: the words have to be
  // confirmed on this phone too, not only on the device it asked.
  fun showOwn(deviceId: String, publicKey: String, name: String, words: String) =
    post(deviceId, publicKey, context.getString(R.string.join_title_own, name), words)

  private fun post(deviceId: String, publicKey: String, title: String, words: String) {
    val open = PendingIntent.getActivity(
      context,
      0,
      Intent(context, MainActivity::class.java),
      PendingIntent.FLAG_IMMUTABLE,
    )
    val text = context.getString(R.string.join_words, words)
    val notification = NotificationCompat.Builder(context, CHANNEL)
      .setSmallIcon(R.drawable.ic_notification)
      .setContentTitle(title)
      .setContentText(text)
      .setStyle(NotificationCompat.BigTextStyle().bigText(text))
      .setPriority(NotificationCompat.PRIORITY_HIGH)
      .setContentIntent(open)
      // The node gives up on the request after two minutes; so does this.
      .setTimeoutAfter(TIMEOUT_MS)
      .addAction(0, context.getString(R.string.join_deny), answer(deviceId, publicKey, false))
      .addAction(0, context.getString(R.string.join_approve), answer(deviceId, publicKey, true))
      .build()
    // Without the notification permission this is dropped, and the request
    // waits in the app's own dialog instead.
    manager.notify(deviceId, NOTIFICATION_ID, notification)
  }

  // Called from lib.rs once the request is answered anywhere, or expires.
  fun dismiss(deviceId: String) = manager.cancel(deviceId, NOTIFICATION_ID)

  private fun answer(deviceId: String, publicKey: String, approve: Boolean): PendingIntent =
    PendingIntent.getBroadcast(
      context,
      // Distinct per device and per button, or the two would share extras.
      (deviceId + approve).hashCode(),
      Intent(context, JoinRequestReceiver::class.java)
        .setAction(if (approve) ACTION_APPROVE else ACTION_DENY)
        .putExtra(EXTRA_DEVICE, deviceId)
        .putExtra(EXTRA_KEY, publicKey),
      PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
    )

  companion object {
    const val CHANNEL = "join_requests"
    const val NOTIFICATION_ID = 2
    const val TIMEOUT_MS = 120_000L
    const val ACTION_APPROVE = "dev.copycat.app.APPROVE_JOIN"
    const val ACTION_DENY = "dev.copycat.app.DENY_JOIN"
    const val EXTRA_DEVICE = "device"
    const val EXTRA_KEY = "publicKey"
  }
}

// Approve or Deny on a join-request notification.
class JoinRequestReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    val key = intent.getStringExtra(JoinRequests.EXTRA_KEY) ?: return
    val device = intent.getStringExtra(JoinRequests.EXTRA_DEVICE) ?: return
    // False when the request is gone: answered elsewhere, expired, or the
    // process was restarted and the request with it.
    if (!answer(key, intent.action == JoinRequests.ACTION_APPROVE)) {
      Toast.makeText(context, R.string.join_gone, Toast.LENGTH_SHORT).show()
    }
    context.getSystemService(NotificationManager::class.java)
      .cancel(device, JoinRequests.NOTIFICATION_ID)
  }

  // In lib.rs.
  private external fun answer(publicKey: String, approve: Boolean): Boolean

  private companion object {
    init {
      System.loadLibrary("copycat_lib")
    }
  }
}
