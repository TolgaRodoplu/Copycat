package dev.copycat.app

import android.content.Context

// What lib.rs's send_from_phone returns to ShareActivity and
// SendClipboardActivity: zero or more is sent, with that many devices in
// reach. The words are string resources, so they follow the phone's language.
// The codes must match the SEND_ constants in lib.rs.
internal object SendResult {
  // Nothing sent: the node is not running in this process.
  const val NOT_RUNNING = -1
  private const val SENSITIVE = -2
  private const val PAUSED = -3
  private const val NOTHING_NEW = -4

  fun toast(context: Context, code: Int): String = when (code) {
    SENSITIVE -> context.getString(R.string.send_sensitive)
    PAUSED -> context.getString(R.string.send_paused)
    NOTHING_NEW -> context.getString(R.string.send_nothing_new)
    0 -> context.getString(R.string.send_no_device)
    else -> context.resources.getQuantityString(R.plurals.send_sent, code, code)
  }
}
