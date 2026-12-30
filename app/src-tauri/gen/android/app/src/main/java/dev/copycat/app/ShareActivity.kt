package dev.copycat.app

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Intent
import android.os.Bundle
import android.widget.Toast

// "Copycat" in other apps' text-selection menus, and in the Share sheet.
//
// Invisible: it hands the text straight to the running node and closes, so the
// app the user is in never leaves the screen. Only when the node is not
// running in this process — Android closed Copycat, or it has not joined a
// group — does it open the full app, which starts the node and sends from there.
class ShareActivity : Activity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    val text = when (intent?.action) {
      Intent.ACTION_PROCESS_TEXT -> intent.getCharSequenceExtra(Intent.EXTRA_PROCESS_TEXT)
      Intent.ACTION_SEND -> intent.getCharSequenceExtra(Intent.EXTRA_TEXT)
      else -> null
    }?.toString()

    if (text != null && intent?.action == Intent.ACTION_PROCESS_TEXT && testing) {
      // The selection-menu setup step is open: this tap proves the entry is
      // switched on. Nothing is sent to the user's devices.
      tested = true
      Toast.makeText(applicationContext, R.string.menu_works, Toast.LENGTH_SHORT).show()
    } else if (text != null) {
      // Every other device gets it on its clipboard, so this one does too.
      getSystemService(ClipboardManager::class.java)
        .setPrimaryClip(ClipData.newPlainText("Copycat", text))
      val result = sendText(text)
      if (result != SendResult.NOT_RUNNING) {
        val message = SendResult.toast(applicationContext, result)
        Toast.makeText(applicationContext, message, Toast.LENGTH_SHORT).show()
      } else {
        startActivity(
          Intent(this, MainActivity::class.java)
            .setAction(Intent.ACTION_SEND)
            .putExtra(Intent.EXTRA_TEXT, text),
        )
      }
    }
    finish()
  }

  // In lib.rs. Returns a SendResult code.
  private external fun sendText(text: String): Int

  companion object {
    init {
      System.loadLibrary("copycat_lib")
    }

    // Set by MainActivity's bridge while the selection-menu step is on screen.
    // Same process, so a static is enough; a restart ends the test anyway.
    @Volatile var testing = false
    @Volatile var tested = false
  }
}
