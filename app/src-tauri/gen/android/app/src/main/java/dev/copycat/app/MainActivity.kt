package dev.copycat.app

import android.app.StatusBarManager
import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import android.system.Os
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.widget.Toast
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  // Android drops incoming multicast to save battery unless an app holds this,
  // so without it mDNS discovery hears no other device.
  private var multicastLock: WifiManager.MulticastLock? = null

  // Text another app handed over until the page takes it. ShareActivity sends
  // it without opening Copycat when it can; it lands here only when Android
  // had closed Copycat and the node has to start first.
  @Volatile private var shared: String? = null

  // The node is running, so opening the app restarts a stopped SyncService.
  private var syncWanted = false

  override fun onCreate(savedInstanceState: Bundle?) {
    // Tauri builds its screen once per process. After a swipe from recents the
    // node lives on under SyncService, but a second screen would stay blank.
    if (screenClosed) {
      startActivity(
        Intent(intent).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
      )
      hangUp()
      Runtime.getRuntime().exit(0)
    }
    // Received clips are written through the application context: the plugin
    // needs this activity, which is gone after a swipe from recents.
    registerClipboard(applicationContext)
    // Join requests become notifications, posted from the node's own thread,
    // so they reach the user with no screen open either.
    registerJoinRequests(JoinRequests(applicationContext))
    enableEdgeToEdge()
    // Android has no hostname. The name the user gave the phone in Settings
    // (the model name until they change it) is what other devices should show;
    // lib.rs reads it before the node starts, during super.onCreate.
    val name = Settings.Global.getString(contentResolver, "device_name") ?: Build.MODEL
    Os.setenv("COPYCAT_NAME", name, false)
    super.onCreate(savedInstanceState)
    takeShared(intent)

    // Android 17 blocks every local-network socket — mDNS, and QUIC to a LAN
    // address — for apps targeting it, until the user grants this. Earlier
    // versions grant it implicitly with INTERNET.
    if (Build.VERSION.SDK_INT >= 37 &&
        checkSelfPermission(LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED) {
      requestPermissions(arrayOf(LOCAL_NETWORK), 1)
    }

    val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
    multicastLock = wifi.createMulticastLock("copycat-mdns").apply {
      setReferenceCounted(false)
      acquire()
    }
  }

  override fun onResume() {
    super.onResume()
    if (syncWanted) SyncService.start(this)
  }

  // A notification posted before the grant stays hidden, so post it again.
  override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
  ) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode == NOTIFICATIONS_REQUEST) SyncService.start(this)
  }

  // Asked once, not on every launch: a refusal is an answer. Without it the
  // service still runs, but its notification and Stop button stay hidden.
  private fun askForNotifications() {
    val prefs = getPreferences(MODE_PRIVATE)
    if (Build.VERSION.SDK_INT < 33 || prefs.getBoolean(ASKED_NOTIFICATIONS, false)) return
    prefs.edit().putBoolean(ASKED_NOTIFICATIONS, true).apply()
    requestPermissions(arrayOf(NOTIFICATIONS), NOTIFICATIONS_REQUEST)
  }

  // singleTask: a share while Copycat is running arrives here, not in onCreate.
  override fun onNewIntent(intent: Intent) {
    super.onNewIntent(intent)
    takeShared(intent)
  }

  override fun onWebViewCreate(webView: WebView) {
    webView.addJavascriptInterface(ShareBridge(), "CopycatAndroid")
  }

  private fun takeShared(intent: Intent?) {
    if (intent?.action == Intent.ACTION_SEND) {
      shared = intent.getCharSequenceExtra(Intent.EXTRA_TEXT)?.toString()
    }
  }

  // Called from the page: `copycat.sendShared()` in copycat.svelte.ts.
  inner class ShareBridge {
    @JavascriptInterface
    fun takeShared(): String? = shared.also { shared = null }

    // The node is up: keep the process alive from here on.
    @JavascriptInterface
    fun syncReady() = runOnUiThread {
      syncWanted = true
      SyncService.start(this@MainActivity)
      askForNotifications()
    }

    // Left the group: nothing to keep alive until the next one.
    @JavascriptInterface
    fun syncStopped() = runOnUiThread {
      syncWanted = false
      SyncService.stop(this@MainActivity)
    }

    // Sent: say so over whatever is on screen, and return to the app the text
    // came from, as if Copycat had never opened.
    @JavascriptInterface
    fun done(message: String) = runOnUiThread {
      Toast.makeText(this@MainActivity, message, Toast.LENGTH_SHORT).show()
      moveTaskToBack(true)
    }

    // One UI hides other apps' selection-menu entries until the user turns
    // them on, so the setup step explains how — on Samsung only.
    @JavascriptInterface
    fun isSamsung(): Boolean = Build.MANUFACTURER.equals("samsung", ignoreCase = true)

    // One UI's own "Manage apps" sheet, the one behind ⋮ in a selection menu.
    // Undocumented, so false when this One UI has no such screen or refuses
    // it; the step then spells out the way there instead.
    @JavascriptInterface
    fun openMenuSettings(): Boolean = try {
      startActivity(Intent().setClassName("com.android.settings", MENU_SETTINGS))
      true
    } catch (e: Exception) {
      false
    }

    // Android 13+ can offer to put the "Send clipboard" tile in Quick
    // Settings; older versions leave it to the user's own panel editing.
    @JavascriptInterface
    fun canAddTile(): Boolean = Build.VERSION.SDK_INT >= 33

    // Installed by the Play Store, which updates it. An app from there must not
    // point to another place to update from.
    @JavascriptInterface
    fun fromStore(): Boolean {
      val installer = if (Build.VERSION.SDK_INT >= 30) {
        packageManager.getInstallSourceInfo(packageName).installingPackageName
      } else {
        @Suppress("DEPRECATION")
        packageManager.getInstallerPackageName(packageName)
      }
      return installer == "com.android.vending"
    }

    // Android's own "Add tile?" prompt. The answer comes back as a toast.
    @JavascriptInterface
    fun addTile() = runOnUiThread {
      if (Build.VERSION.SDK_INT < 33) return@runOnUiThread
      getSystemService(StatusBarManager::class.java).requestAddTileService(
        ComponentName(this@MainActivity, SendClipboardTile::class.java),
        getString(R.string.send_clipboard),
        Icon.createWithResource(this@MainActivity, R.drawable.ic_notification),
        mainExecutor,
      ) { result ->
        val message = when (result) {
          StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED -> R.string.tile_added
          StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED -> R.string.tile_already
          else -> null
        }
        message?.let { Toast.makeText(this@MainActivity, it, Toast.LENGTH_SHORT).show() }
      }
    }

    // The selection-menu step (MenuSetup.svelte): shown once after joining,
    // reopened from Settings. While it is open, ShareActivity takes a
    // selection-menu tap as the test instead of sending.
    @JavascriptInterface
    fun menuSetupSeen(): Boolean =
      getPreferences(MODE_PRIVATE).getBoolean(MENU_SETUP_SEEN, false)

    @JavascriptInterface
    fun markMenuSetupSeen() =
      getPreferences(MODE_PRIVATE).edit().putBoolean(MENU_SETUP_SEEN, true).apply()

    @JavascriptInterface
    fun startMenuTest() {
      ShareActivity.tested = false
      ShareActivity.testing = true
    }

    @JavascriptInterface
    fun menuTested(): Boolean = ShareActivity.tested

    @JavascriptInterface
    fun stopMenuTest() {
      ShareActivity.testing = false
    }

    // Android 13+: the app that copied marked it sensitive — password managers
    // do. Readable only while Copycat is in front, which it is whenever
    // "Send my clipboard" is tapped.
    @JavascriptInterface
    fun clipConcealed(): Boolean {
      if (Build.VERSION.SDK_INT < 33) return false
      val clipboard = getSystemService(ClipboardManager::class.java)
      return clipboard.primaryClipDescription?.extras
        ?.getBoolean(ClipDescription.EXTRA_IS_SENSITIVE) == true
    }
  }

  override fun onDestroy() {
    if (!isChangingConfigurations) screenClosed = true
    multicastLock?.release()
    super.onDestroy()
  }

  // In lib.rs.
  private external fun hangUp()

  private external fun registerClipboard(context: Context)

  private external fun registerJoinRequests(notifier: JoinRequests)

  private companion object {
    init {
      // Loaded before super.onCreate, which would load it too, so
      // registerClipboard can run first.
      System.loadLibrary("copycat_lib")
    }

    var screenClosed = false
    const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
    const val NOTIFICATIONS = "android.permission.POST_NOTIFICATIONS"
    const val NOTIFICATIONS_REQUEST = 2
    const val ASKED_NOTIFICATIONS = "askedNotifications"
    const val MENU_SETUP_SEEN = "menuSetupSeen"
    const val MENU_SETTINGS =
      "com.samsung.android.settings.display.SecProcessTextManageAppsFragment"
  }
}
