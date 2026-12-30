package dev.copycat.app

import android.app.Activity
import android.app.PendingIntent
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Intent
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.widget.Toast

// "Send clipboard" from the sync notification or the Quick Settings tile: the
// way to send from apps whose own menus have no Copycat entry, WhatsApp's
// message bubbles among them. Copy there as usual, then tap.
//
// Invisible, like ShareActivity. Android 10+ lets an app read the clipboard
// only while one of its windows has focus, so this waits for focus, reads,
// hands the text to the running node and closes.
class SendClipboardActivity : Activity() {
  private val handler = Handler(Looper.getMainLooper())
  private var done = false

  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    // Focus that never comes would leave an invisible window over the user's
    // app, swallowing taps.
    handler.postDelayed({ finishWith(getString(R.string.send_unreadable)) }, FOCUS_WAIT_MS)
  }

  override fun onWindowFocusChanged(hasFocus: Boolean) {
    super.onWindowFocusChanged(hasFocus)
    if (!hasFocus || done) return
    val clipboard = getSystemService(ClipboardManager::class.java)
    val text = clipboard.primaryClip
      ?.takeIf { it.itemCount > 0 }
      ?.getItemAt(0)
      ?.coerceToText(this)
      ?.toString()
    if (text.isNullOrEmpty()) {
      finishWith(getString(R.string.send_empty))
      return
    }
    // Android 13+: what password managers set on a copied password.
    val concealed = Build.VERSION.SDK_INT >= 33 &&
      clipboard.primaryClipDescription?.extras
        ?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true
    val result = sendClipboard(text, concealed)
    if (result == SendResult.NOT_RUNNING) {
      // The node is not running in this process: open the app, which starts
      // it and sends what it was handed, as with a share. A concealed copy is
      // not handed over at all.
      startActivity(
        Intent(this, MainActivity::class.java).apply {
          if (!concealed) setAction(Intent.ACTION_SEND).putExtra(Intent.EXTRA_TEXT, text)
        },
      )
      finishWith(null)
    } else {
      finishWith(SendResult.toast(this, result))
    }
  }

  private fun finishWith(message: String?) {
    if (done) return
    done = true
    handler.removeCallbacksAndMessages(null)
    message?.let { Toast.makeText(applicationContext, it, Toast.LENGTH_SHORT).show() }
    finish()
  }

  // In lib.rs. Returns a SendResult code.
  private external fun sendClipboard(text: String, concealed: Boolean): Int

  private companion object {
    const val FOCUS_WAIT_MS = 2_000L

    init {
      System.loadLibrary("copycat_lib")
    }
  }
}

// The Quick Settings tile. A button, not a toggle: it never shows as on.
class SendClipboardTile : TileService() {
  override fun onStartListening() {
    super.onStartListening()
    qsTile?.apply {
      state = Tile.STATE_INACTIVE
      updateTile()
    }
  }

  override fun onClick() {
    super.onClick()
    // Reading a clipboard from the lock screen would hand it to whoever holds
    // the phone.
    if (isLocked) unlockAndRun { open() } else open()
  }

  private fun open() {
    val intent = Intent(this, SendClipboardActivity::class.java)
      .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    if (Build.VERSION.SDK_INT >= 34) {
      startActivityAndCollapse(
        PendingIntent.getActivity(this, 0, intent, PendingIntent.FLAG_IMMUTABLE),
      )
    } else {
      @Suppress("DEPRECATION")
      startActivityAndCollapse(intent)
    }
  }
}
