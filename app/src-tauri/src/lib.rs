//! The app shell, desktop and phone.
//!
//! Deliberately thin: every command here forwards to [`copycat_core::sync::Node`],
//! and every event is a `SyncEvent` relayed to the webview. No protocol logic
//! lives in this crate, so the mobile targets and the share extensions can reuse
//! the core without reimplementing anything.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use copycat_core::identity::parse_hex_key;
use copycat_core::state::{AppState, Filter, Retention, default_device_name};
use copycat_core::sync::{Node, NodeConfig, create_group_code, saved_group_code};
use copycat_core::transport::DEFAULT_PORT;
#[cfg(desktop)]
use tauri::menu::{Menu, MenuItem};
#[cfg(desktop)]
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager};

/// Every `SyncEvent` arrives on this one channel, tagged by its `type` field.
/// One channel rather than many keeps the Svelte side to a single listener.
const EVENT: &str = "copycat://event";

/// What the UI needs before it can decide which screen to show.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    /// False on a fresh install: show onboarding instead of the main window.
    running: bool,
    group_code: Option<String>,
    device_name: String,
    device_id: Option<String>,
    key_fingerprint: Option<String>,
    /// Running, but not let into the group yet.
    waiting: bool,
    version: String,
    /// Whether this copy looks for new releases itself: `install` if it can also
    /// install them, `link` if it can only point to the download. `None` for
    /// builds from source, whose owner updates them.
    updates: Option<&'static str>,
}

struct App {
    node: Mutex<Option<Arc<Node>>>,
    data_dir: PathBuf,
}

impl App {
    fn node(&self) -> Result<Arc<Node>, String> {
        self.node
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "Copycat has not joined a group yet".to_string())
    }
}

/// This device's name: the hostname, unless overridden.
///
/// `COPYCAT_NAME` exists so two instances on one machine are tellable apart
/// while testing — the same override the core examples take. Android sets it
/// too: it has no hostname, so `MainActivity` passes the phone's name from
/// Settings. Unset in a real desktop install.
fn device_name() -> String {
    std::env::var("COPYCAT_NAME").unwrap_or_else(|_| default_device_name())
}

/// anyhow errors do not cross into the webview, so everything is flattened to a
/// string the UI can display. `{:#}` keeps the whole context chain.
fn err(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

/// See [`Bootstrap::updates`].
fn update_mode() -> Option<&'static str> {
    if cfg!(debug_assertions) {
        return None;
    }
    #[cfg(desktop)]
    {
        use tauri::utils::config::BundleType;
        match tauri::utils::platform::bundle_type()? {
            // Installed by the system's package manager, which needs the
            // administrator's password. Left to the user.
            BundleType::Deb | BundleType::Rpm => Some("link"),
            _ => Some("install"),
        }
    }
    // The page rules out a copy that came from the Play Store.
    #[cfg(target_os = "android")]
    {
        Some("link")
    }
    #[cfg(target_os = "ios")]
    {
        None
    }
}

/// The version of the latest release, if it is newer than this one. Asks
/// GitHub, the only server Copycat ever contacts, and only when the page does:
/// the user can turn it off in Settings.
#[cfg(desktop)]
#[tauri::command]
async fn check_update(handle: tauri::AppHandle) -> Result<Option<String>, String> {
    use tauri_plugin_updater::UpdaterExt;

    let updater = handle.updater().map_err(err)?;
    let update = updater.check().await.map_err(err)?;
    Ok(update.map(|update| update.version))
}

/// Phones cannot use the updater plugin. The page asks GitHub itself.
#[cfg(mobile)]
#[tauri::command]
fn check_update() -> Result<Option<String>, String> {
    Ok(None)
}

/// Download the latest release, check its signature, install it and restart.
#[cfg(desktop)]
#[tauri::command]
async fn install_update(handle: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;

    // The Windows installer ends this process from inside `install`, without
    // the goodbye that quitting says. On its own thread, since `hang_up` blocks
    // and this runs on the async runtime.
    let leaving = handle.clone();
    let updater = handle
        .updater_builder()
        .on_before_exit(move || {
            if let Ok(node) = leaving.state::<App>().node() {
                let _ = std::thread::spawn(move || node.hang_up()).join();
            }
        })
        .build()
        .map_err(err)?;
    let update = updater
        .check()
        .await
        .map_err(err)?
        .ok_or("Copycat is already up to date")?;
    log::info!("updating to {}", update.version);
    update
        .download_and_install(|_, _| {}, || {})
        .await
        .map_err(err)?;
    handle.restart()
}

#[cfg(mobile)]
#[tauri::command]
fn install_update() -> Result<(), String> {
    Err("phones update through their store or a new APK".into())
}

#[tauri::command]
fn bootstrap(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> Result<Bootstrap, String> {
    let code = saved_group_code(&app.data_dir).map_err(err)?;
    let node = app.node.lock().unwrap_or_else(|e| e.into_inner()).clone();

    Ok(Bootstrap {
        running: node.is_some(),
        group_code: code,
        device_name: device_name(),
        device_id: node.as_ref().map(|n| n.device_id()),
        key_fingerprint: node.as_ref().map(|n| n.key_fingerprint()),
        waiting: node.as_ref().is_some_and(|n| n.is_joining()),
        version: handle.package_info().version.to_string(),
        updates: update_mode(),
    })
}

/// Generate a code for a new group, without joining it yet.
#[tauri::command]
fn suggest_code() -> Result<String, String> {
    create_group_code().map_err(err)
}

/// Join (or create) a group and start syncing. `joining` is true when other
/// devices already use the code, so one of them has to approve this one.
///
/// Starting a second node would bind a second endpoint and advertise twice, so
/// an existing one is rejected rather than silently replaced: changing the code
/// goes through [`leave_group`] first.
#[tauri::command]
async fn join_group(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    code: String,
    joining: bool,
) -> Result<(), String> {
    if app.node.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
        return Err("already syncing — leave the group first".into());
    }
    start(&app, &handle, code, joining).map_err(err)
}

/// Leave the group and go back to the first screen. History stays.
#[tauri::command]
async fn leave_group(app: tauri::State<'_, App>, handle: tauri::AppHandle) -> Result<(), String> {
    let node = app
        .node
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or("Copycat is not in a group")?;
    let left = node.leave().await.map_err(err);
    // The node is stopped either way, and the tray popover has to know too.
    let _ = handle.emit(EVENT, serde_json::json!({ "type": "left" }));
    left
}

/// Build the node, wire its events to the webview, and set it running.
///
/// Events go to the `AppHandle` rather than one window, so the tray popover
/// receives them without any extra plumbing.
fn start(app: &App, handle: &tauri::AppHandle, code: String, joining: bool) -> anyhow::Result<()> {
    let node = Node::new(NodeConfig {
        data_dir: app.data_dir.clone(),
        device_name: device_name(),
        group_code: code,
        port: DEFAULT_PORT,
        joining,
    })?;

    // Relay before `run`, so nothing emitted during startup is missed.
    let mut events = node.subscribe();
    let target = handle.clone();
    let relayed = Arc::downgrade(&node);
    tauri::async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => {
                    #[cfg(target_os = "android")]
                    android_join::on_event(&event);
                    // Leaving the group: its last events are not news.
                    let current = target
                        .state::<App>()
                        .node
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .as_ref()
                        .is_some_and(|node| std::ptr::eq(Arc::as_ptr(node), relayed.as_ptr()));
                    if !current {
                        continue;
                    }
                    // A shut-down app is the normal end of this task.
                    if target.emit(EVENT, &event).is_err() {
                        return;
                    }
                }
                // The UI fell behind a burst. The next poll of `state` resyncs
                // it, so dropping events is recoverable.
                Err(copycat_core::tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => return,
            }
        }
    });

    #[cfg(mobile)]
    write_received_clips(handle, &node);

    *app.node.lock().unwrap_or_else(|e| e.into_inner()) = Some(node.clone());

    tauri::async_runtime::spawn(async move {
        if let Err(e) = node.run().await {
            log::error!("the sync node stopped: {e:#}");
        }
    });

    Ok(())
}

/// Phones have no clipboard watcher (see the mobile `clipboard::watch` in the
/// core), so clips from peers are put on the clipboard here — writing is
/// allowed in the background, unlike reading. Android writes through JNI, the
/// other phones through the clipboard plugin.
#[cfg(mobile)]
fn write_received_clips(handle: &tauri::AppHandle, node: &Node) {
    #[cfg(not(target_os = "android"))]
    use tauri_plugin_clipboard_manager::ClipboardExt;

    let Some(writes) = node.phone_clipboard().take_writes() else {
        return;
    };
    #[cfg(target_os = "android")]
    let _ = handle;
    #[cfg(not(target_os = "android"))]
    let handle = handle.clone();
    let spawned = std::thread::Builder::new()
        .name("copycat-clipboard".into())
        .spawn(move || {
            for text in writes {
                // Android: the plugin goes through the Activity, which is gone
                // after a swipe from recents while the node lives on.
                #[cfg(target_os = "android")]
                let written = android_clipboard::write(&text);
                #[cfg(not(target_os = "android"))]
                let written = handle.clipboard().write_text(text);
                if let Err(e) = written {
                    log::warn!("could not write the clipboard: {e}");
                }
            }
        });
    if let Err(e) = spawned {
        log::error!("could not start the clipboard writer: {e}");
    }
}

/// "Send my clipboard" on a phone: read it — only possible while Copycat is in
/// front — and announce it as a copy. False when there was nothing new to send.
///
/// `text`, when given, is sent instead of the clipboard: text another app
/// handed over through Android's selection menu or Share sheet. `concealed`:
/// the copying app marked the clipboard sensitive, which the page reads
/// through MainActivity — the clipboard plugin sees only the text.
#[cfg(mobile)]
#[tauri::command]
fn send_clipboard(
    app: tauri::State<'_, App>,
    handle: tauri::AppHandle,
    text: Option<String>,
    concealed: Option<bool>,
) -> Result<bool, String> {
    use tauri_plugin_clipboard_manager::ClipboardExt;

    let text = match text {
        Some(text) => text,
        None => handle.clipboard().read_text().map_err(err)?,
    };
    Ok(app
        .node()?
        .phone_clipboard()
        .copied_here(text, concealed.unwrap_or(false)))
}

/// Desktop watches the clipboard on its own; the button exists only on phones.
#[cfg(desktop)]
#[tauri::command]
fn send_clipboard() -> Result<bool, String> {
    Err("the clipboard is watched automatically on desktop".into())
}

#[tauri::command]
fn state(app: tauri::State<'_, App>, filter: Filter) -> Result<AppState, String> {
    app.node()?.state(filter).map_err(err)
}

#[tauri::command]
fn approve(app: tauri::State<'_, App>, public_key: String) -> Result<(), String> {
    let key = parse_hex_key(&public_key).ok_or("malformed public key")?;
    app.node()?.approve(&key).map_err(err)
}

#[tauri::command]
fn deny(app: tauri::State<'_, App>, public_key: String) -> Result<(), String> {
    let key = parse_hex_key(&public_key).ok_or("malformed public key")?;
    app.node()?.deny(&key).map_err(err)
}

/// Ask to join once more, after nobody answered or somebody refused.
#[tauri::command]
fn ask_again(app: tauri::State<'_, App>) -> Result<(), String> {
    app.node()?.ask_again().map_err(err)
}

#[tauri::command]
fn set_paused(app: tauri::State<'_, App>, paused: bool) -> Result<(), String> {
    app.node()?.set_paused(paused).map_err(err)
}

#[tauri::command]
fn set_device_sync(app: tauri::State<'_, App>, device_id: String, on: bool) -> Result<(), String> {
    app.node()?.set_device_sync(&device_id, on).map_err(err)
}

#[tauri::command]
fn rename_device(
    app: tauri::State<'_, App>,
    device_id: String,
    name: String,
) -> Result<(), String> {
    app.node()?.rename_device(&device_id, &name).map_err(err)
}

#[tauri::command]
fn remove_device(app: tauri::State<'_, App>, device_id: String) -> Result<(), String> {
    app.node()?.remove_device(&device_id).map_err(err)
}

#[tauri::command]
fn copy_clip(app: tauri::State<'_, App>, clip_id: String) -> Result<(), String> {
    app.node()?.copy_from_history(&clip_id).map_err(err)
}

/// Open a link from history in the user's browser.
///
/// The URL came off a clipboard, which means an attacker on the LAN could have
/// put it there, so the scheme is checked before the OS ever sees it. Anything
/// but http(s) is refused: `file:` would open a local document, and other
/// handlers can launch applications with arguments.
#[tauri::command]
fn open_link(url: String) -> Result<(), String> {
    let allowed = url.starts_with("http://") || url.starts_with("https://");
    if !allowed {
        return Err("only http and https links can be opened".into());
    }
    // Control characters and whitespace have no business in a URL and are how
    // argument-splitting tricks usually arrive.
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("that link contains characters a URL cannot have".into());
    }
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(err)
}

#[tauri::command]
fn set_retention(app: tauri::State<'_, App>, retention: Retention) -> Result<(), String> {
    app.node()?.set_retention(retention).map_err(err)
}

#[tauri::command]
fn clear_history(app: tauri::State<'_, App>) -> Result<usize, String> {
    app.node()?.clear_history().map_err(err)
}

/// Async because it waits on the purge reaching each trusted peer.
#[tauri::command]
async fn clear_history_everywhere(app: tauri::State<'_, App>) -> Result<usize, String> {
    let node = app.node()?;
    node.clear_history_everywhere().await.map_err(err)
}

#[tauri::command]
fn set_excluded_apps(app: tauri::State<'_, App>, apps: Vec<String>) -> Result<(), String> {
    app.node()?.set_excluded_apps(apps).map_err(err)
}

#[tauri::command]
fn key_fingerprint(app: tauri::State<'_, App>) -> Result<String, String> {
    Ok(app.node()?.key_fingerprint())
}

#[tauri::command]
fn set_skip_sensitive(app: tauri::State<'_, App>, skip: bool) -> Result<(), String> {
    app.node()?.set_skip_sensitive(skip).map_err(err)
}

/// The tray popover: a hidden window shown next to the tray icon on click.
#[cfg(desktop)]
///
/// A window rather than a native menu, because the tray popover is a rich panel —
/// latest clip, recent rows, device chips — and a platform menu cannot render
/// any of that.
fn toggle_popover(app: &tauri::AppHandle, at: Option<tauri::PhysicalPosition<f64>>) {
    let Some(window) = app.get_webview_window("tray") else {
        return;
    };

    // Clicking the icon while it is open should dismiss it.
    if window.is_visible().unwrap_or(false) {
        let _ = window.hide();
        return;
    }

    if let Some(at) = at {
        // Sit above the cursor so the popover does not cover the taskbar it was
        // summoned from — or below it, when the bar is at the top: the macOS
        // menu bar, a GNOME panel, a Windows taskbar moved up. Clamped to the
        // monitor so it cannot open off-screen on a secondary display.
        if let Ok(size) = window.outer_size() {
            let mut x = at.x - size.width as f64 / 2.0;
            let mut y = at.y - size.height as f64 - 12.0;

            if let Ok(Some(monitor)) = window.current_monitor() {
                let area = monitor.size();
                let origin = monitor.position();
                let max_x = (origin.x as f64 + area.width as f64) - size.width as f64 - 8.0;
                x = x.clamp(origin.x as f64 + 8.0, max_x.max(origin.x as f64 + 8.0));
                if y < origin.y as f64 + 8.0 {
                    y = at.y + 12.0;
                }
            }

            let _ = window.set_position(tauri::PhysicalPosition::new(x, y));
        }
    }

    let _ = window.show();
    let _ = window.set_focus();
}

/// The tray menu's words, in the system language: Turkish on a Turkish
/// system, English otherwise. Decided once, like the webview's (i18n.ts).
#[cfg(desktop)]
fn tray_labels() -> (&'static str, &'static str) {
    if sys_locale::get_locale().is_some_and(|locale| is_turkish(&locale)) {
        ("Copycat'i aç", "Copycat'ten çık")
    } else {
        ("Open Copycat", "Quit Copycat")
    }
}

/// "tr", "tr-TR", "tr_TR.UTF-8": the language part is Turkish.
#[cfg(desktop)]
fn is_turkish(locale: &str) -> bool {
    locale
        .split(['-', '_', '.', '@'])
        .next()
        .is_some_and(|language| language.eq_ignore_ascii_case("tr"))
}

#[cfg(desktop)]
fn build_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    let (open, quit) = tray_labels();
    let open = MenuItem::with_id(app, "open", open, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", quit, true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;

    TrayIconBuilder::with_id("copycat")
        // The mark alone, not the app icon's tile. macOS draws it as a monochrome
        // template; Windows and Linux show the accent, readable on light and dark bars.
        .icon(tauri::include_image!("icons/tray.png"))
        .icon_as_template(true)
        .tooltip("Copycat")
        // The menu is right-click only; a left click opens the popover.
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => {
                if let Some(window) = app.get_webview_window("main") {
                    let _ = window.show();
                    let _ = window.set_focus();
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                position,
                ..
            } = event
            {
                toggle_popover(tray.app_handle(), Some(position));
            }
        })
        .build(app)?;
    Ok(())
}

/// Bring the main window forward, from the popover's "Open Copycat" button.
#[tauri::command]
fn show_main(app: tauri::AppHandle) -> Result<(), String> {
    let window = app.get_webview_window("main").ok_or("no main window")?;
    window.show().map_err(err)?;
    #[cfg(desktop)]
    let _ = window.unminimize();
    window.set_focus().map_err(err)?;
    if let Some(popover) = app.get_webview_window("tray") {
        let _ = popover.hide();
    }
    Ok(())
}

/// Dismiss the popover, e.g. after copying a clip from it.
#[tauri::command]
fn hide_popover(app: tauri::AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window("tray") {
        window.hide().map_err(err)?;
    }
    Ok(())
}

/// Writes received text to the phone's clipboard through the application
/// context, which outlives every screen, so it works under `SyncService` alone.
#[cfg(target_os = "android")]
mod android_clipboard {
    use jni::objects::{GlobalRef, JObject, JValue};
    use jni::{JNIEnv, JavaVM};
    use std::sync::OnceLock;

    static CONTEXT: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

    /// `MainActivity.registerClipboard`, once per process before the node starts.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_copycat_app_MainActivity_registerClipboard<'l>(
        env: JNIEnv<'l>,
        _activity: JObject<'l>,
        context: JObject<'l>,
    ) {
        let registered = (|| -> jni::errors::Result<()> {
            let vm = env.get_java_vm()?;
            let context = env.new_global_ref(context)?;
            // A recreated activity calls again in the same process; the
            // application context is the same object, so keep the first.
            let _ = CONTEXT.set((vm, context));
            Ok(())
        })();
        if let Err(e) = registered {
            log::error!("could not keep the application context: {e}");
        }
    }

    pub fn write(text: &str) -> Result<(), String> {
        let (vm, context) = CONTEXT
            .get()
            .ok_or("the application context was never registered")?;
        // The writer is one long-lived thread, so attach it once.
        let mut env = vm
            .attach_current_thread_permanently()
            .map_err(|e| e.to_string())?;
        // A local frame frees the references each write creates.
        let written = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
            let service = env.new_string("clipboard")?;
            let manager = env
                .call_method(
                    context.as_obj(),
                    "getSystemService",
                    "(Ljava/lang/String;)Ljava/lang/Object;",
                    &[JValue::Object(&service)],
                )?
                .l()?;
            let label = env.new_string("Copycat")?;
            let text = env.new_string(text)?;
            let clip = env
                .call_static_method(
                    "android/content/ClipData",
                    "newPlainText",
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;",
                    &[JValue::Object(&label), JValue::Object(&text)],
                )?
                .l()?;
            env.call_method(
                &manager,
                "setPrimaryClip",
                "(Landroid/content/ClipData;)V",
                &[JValue::Object(&clip)],
            )?;
            Ok(())
        });
        if written.is_err() && env.exception_check().unwrap_or(false) {
            // A pending Java exception would fail every later JNI call.
            let _ = env.exception_describe();
            let _ = env.exception_clear();
        }
        written.map_err(|e| e.to_string())
    }
}

/// Join requests as Android notifications, answered from their buttons.
///
/// The node runs with or without a screen, so its pairing events are turned
/// into notifications here rather than in the page: `JoinRequests.kt` posts
/// and clears them, and `JoinRequestReceiver` answers through [`answer`].
#[cfg(target_os = "android")]
mod android_join {
    use copycat_core::sync::SyncEvent;
    use jni::objects::{GlobalRef, JObject, JString, JValue};
    use jni::sys::jboolean;
    use jni::{JNIEnv, JavaVM};
    use std::sync::OnceLock;
    use tauri::Manager;

    static NOTIFIER: OnceLock<(JavaVM, GlobalRef)> = OnceLock::new();

    /// `MainActivity.registerJoinRequests`, once per process before the node
    /// starts. Held as an object, not looked up by class name: `FindClass` from
    /// a native thread cannot see the app's own classes.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_copycat_app_MainActivity_registerJoinRequests<'l>(
        env: JNIEnv<'l>,
        _activity: JObject<'l>,
        notifier: JObject<'l>,
    ) {
        let registered = (|| -> jni::errors::Result<()> {
            let vm = env.get_java_vm()?;
            let _ = NOTIFIER.set((vm, env.new_global_ref(notifier)?));
            Ok(())
        })();
        if let Err(e) = registered {
            log::error!("could not keep the join-request notifier: {e}");
        }
    }

    /// Mirror a pairing event as a notification, or clear one.
    pub fn on_event(event: &SyncEvent) {
        let call = |method: &str, sig: &str, args: &[&str]| {
            let Some((vm, notifier)) = NOTIFIER.get() else {
                return;
            };
            let Ok(mut env) = vm.attach_current_thread_permanently() else {
                return;
            };
            let called = env.with_local_frame(8, |env| -> jni::errors::Result<()> {
                let strings = args
                    .iter()
                    .map(|s| env.new_string(s).map(JObject::from))
                    .collect::<Result<Vec<_>, _>>()?;
                let values: Vec<JValue> = strings.iter().map(JValue::Object).collect();
                env.call_method(notifier.as_obj(), method, sig, &values)?;
                Ok(())
            });
            if let Err(e) = called {
                log::warn!("join-request notification failed: {e}");
                // A pending Java exception would fail every later JNI call.
                if env.exception_check().unwrap_or(false) {
                    let _ = env.exception_describe();
                    let _ = env.exception_clear();
                }
            }
        };
        match event {
            SyncEvent::PairingRequested {
                public_key,
                device_id,
                name,
                fingerprint,
                member,
                ..
            } => call(
                // Same request, different title: "already in your group".
                if *member { "showMember" } else { "show" },
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[device_id, public_key, name, fingerprint].map(String::as_str),
            ),
            SyncEvent::AwaitingApproval {
                public_key,
                device_id,
                name,
                fingerprint,
                ..
            } => call(
                "showOwn",
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)V",
                &[device_id, public_key, name, fingerprint].map(String::as_str),
            ),
            SyncEvent::PairingResolved { device_id, .. } => {
                call("dismiss", "(Ljava/lang/String;)V", &[device_id.as_str()])
            }
            _ => {}
        }
    }

    /// `JoinRequestReceiver.answer`: Approve or Deny from the notification.
    /// False when there is no such request any more, or no node to ask.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_copycat_app_JoinRequestReceiver_answer<'l>(
        mut env: JNIEnv<'l>,
        _receiver: JObject<'l>,
        public_key: JString<'l>,
        approve: jboolean,
    ) -> jboolean {
        let answered = (|| {
            let node = super::HANDLE.get()?.state::<super::App>().node().ok()?;
            let key: String = env.get_string(&public_key).ok()?.into();
            let key = super::parse_hex_key(&key)?;
            let result = if approve != 0 {
                node.approve(&key)
            } else {
                node.deny(&key)
            };
            result
                .map_err(|e| log::info!("join request not answered: {e:#}"))
                .ok()
        })();
        answered.is_some() as jboolean
    }
}

/// `MainActivity.hangUp`, just before the process exits to rebuild its screen.
/// The other devices notice at once, so a join request that was waiting here
/// comes back seconds after the app has reopened.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_copycat_app_MainActivity_hangUp<'l>(
    _env: jni::JNIEnv<'l>,
    _activity: jni::objects::JObject<'l>,
) {
    if let Some(node) = HANDLE.get().and_then(|h| h.state::<App>().node().ok()) {
        node.hang_up();
    }
}

/// The running app, for `ShareActivity`'s JNI call, which arrives outside any
/// Tauri command.
#[cfg(target_os = "android")]
static HANDLE: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

// What `send_from_phone` did, as a code for the activities: zero or more is
// sent, with that many devices in reach. `SendResult.kt` turns it into the
// toast, so the words come from Android's string resources and follow the
// phone's language. The two lists must match.
#[cfg(target_os = "android")]
const SEND_NOT_RUNNING: jni::sys::jint = -1;
#[cfg(target_os = "android")]
const SEND_SENSITIVE: jni::sys::jint = -2;
#[cfg(target_os = "android")]
const SEND_PAUSED: jni::sys::jint = -3;
#[cfg(target_os = "android")]
const SEND_NOTHING_NEW: jni::sys::jint = -4;

/// Send text from the phone without bringing Copycat forward, for the JNI
/// entry points below. Returns what happened (the `SEND_` codes), or `None`
/// when the node is not running in this process — a cold start, or not
/// joined yet — and the activity hands the text to the full app instead.
#[cfg(target_os = "android")]
fn send_from_phone(text: String, concealed: bool) -> Option<jni::sys::jint> {
    let node = HANDLE.get()?.state::<App>().node().ok()?;
    let state = node.state(Filter::All).ok()?;
    // Checked before sending: the node records a concealed or paused copy
    // without sending it, and the toast must not claim otherwise.
    let skipped = if concealed && state.skip_sensitive {
        Some(SEND_SENSITIVE)
    } else if state.paused_all {
        Some(SEND_PAUSED)
    } else {
        None
    };
    if !node.phone_clipboard().copied_here(text, concealed) {
        return Some(SEND_NOTHING_NEW);
    }
    if skipped.is_some() {
        return skipped;
    }
    let reached = state
        .devices
        .iter()
        .filter(|d| d.online && d.sync_on)
        .count();
    Some(reached.try_into().unwrap_or(jni::sys::jint::MAX))
}

/// `ShareActivity.sendText`: text from another app's selection menu or Share
/// sheet. See [`send_from_phone`].
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_copycat_app_ShareActivity_sendText<'l>(
    mut env: jni::JNIEnv<'l>,
    _activity: jni::objects::JObject<'l>,
    text: jni::objects::JString<'l>,
) -> jni::sys::jint {
    env.get_string(&text)
        .ok()
        .map(String::from)
        // Text the user selected and chose to send: no sensitivity marker
        // travels with it, and the choice was explicit.
        .and_then(|text| send_from_phone(text, false))
        .unwrap_or(SEND_NOT_RUNNING)
}

/// `SendClipboardActivity.sendClipboard`: the clipboard, read by the
/// invisible activity behind the notification button and the Quick Settings
/// tile. `concealed`: Android 13's `EXTRA_IS_SENSITIVE`. See
/// [`send_from_phone`].
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn Java_dev_copycat_app_SendClipboardActivity_sendClipboard<'l>(
    mut env: jni::JNIEnv<'l>,
    _activity: jni::objects::JObject<'l>,
    text: jni::objects::JString<'l>,
    concealed: jni::sys::jboolean,
) -> jni::sys::jint {
    env.get_string(&text)
        .ok()
        .map(String::from)
        .and_then(|text| send_from_phone(text, concealed != 0))
        .unwrap_or(SEND_NOT_RUNNING)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // WebKitGTK's DMA-BUF renderer dies with "Error 71 (Protocol error)" before
    // a window appears on NVIDIA under Wayland. Safe here: no thread exists yet.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::path::Path::new("/sys/module/nvidia").exists()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
    {
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }

    let builder = tauri::Builder::default();

    // Closing the window leaves Copycat in the tray, so launching it again is a
    // normal way to get the window back. A second process would run a second
    // node with the same identity. Two instances with their own data folders
    // are fine; that is how sync is tested on one machine.
    #[cfg(desktop)]
    let builder = if std::env::var_os("COPYCAT_DATA_DIR").is_none() {
        builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let _ = show_main(app.clone());
        }))
    } else {
        builder
    };

    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            // Release builds log too, at Info: devices found and lost, pairing,
            // failed sends and errors, so a problem on a tester's device can be
            // read back afterwards (a file in the app's log folder on desktops,
            // logcat on Android). Nothing at Info carries a clip's text.
            // Debug adds per-clip hashes and is for development builds.
            let ours = if cfg!(debug_assertions) {
                log::LevelFilter::Debug
            } else {
                log::LevelFilter::Info
            };
            app.handle().plugin(
                tauri_plugin_log::Builder::default()
                    // Our own crates only above Info. At a global Debug level,
                    // mdns-sd alone logged every multicast packet on the
                    // network and buried everything useful at a ratio of
                    // about 10 to 1.
                    .level(log::LevelFilter::Info)
                    .level_for("copycat_core", ours)
                    .level_for("copycat_lib", ours)
                    .level_for("mdns_sd", log::LevelFilter::Warn)
                    .level_for("quinn", log::LevelFilter::Warn)
                    .level_for("quinn_proto", log::LevelFilter::Warn)
                    .level_for("tao", log::LevelFilter::Warn)
                    .level_for("wry", log::LevelFilter::Warn)
                    .level_for("zbus", log::LevelFilter::Warn)
                    // One file, replaced when full: the plugin's 40 KB default
                    // holds only minutes of a busy session.
                    .max_file_size(1_000_000)
                    .build(),
            )?;

            // `COPYCAT_DATA_DIR` is what lets two instances run on one machine
            // with separate identities — the same override the core examples use.
            let data_dir = match std::env::var("COPYCAT_DATA_DIR") {
                Ok(dir) => PathBuf::from(dir),
                Err(_) => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&data_dir)?;
            log::info!("data dir: {}", data_dir.display());

            app.manage(App {
                node: Mutex::new(None),
                data_dir: data_dir.clone(),
            });
            #[cfg(target_os = "android")]
            let _ = HANDLE.set(app.handle().clone());
            #[cfg(desktop)]
            build_tray(app.handle())?;

            // Already in a group: start syncing without waiting for the UI, so a
            // clip copied seconds after launch is not missed.
            if let Some(code) = saved_group_code(&data_dir)? {
                let handle = app.handle().clone();
                // `block_on` because `setup` runs outside tokio and binding a
                // QUIC endpoint needs a runtime in context. It only waits for
                // the node to exist, so the page finds it running.
                tauri::async_runtime::block_on(async {
                    let state = handle.state::<App>();
                    // Not the first start: the node remembers whether it was
                    // joining, so the flag is ignored here.
                    if let Err(e) = start(&state, &handle, code, false) {
                        log::error!("could not resume the group: {e:#}");
                    }
                });
            }

            // Last, and so `create: false` in tauri.conf.json and its Android
            // counterpart. Tauri opens other configured windows before `setup`,
            // and on Windows opening the second one runs the first one's page,
            // whose commands then fail because `App` is not managed yet.
            let windows = app.config().app.windows.clone();
            for window in windows.into_iter().filter(|w| !w.create) {
                tauri::WebviewWindowBuilder::from_config(app.handle(), &window)?.build()?;
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            suggest_code,
            join_group,
            leave_group,
            state,
            approve,
            deny,
            ask_again,
            set_paused,
            set_device_sync,
            rename_device,
            remove_device,
            copy_clip,
            open_link,
            set_retention,
            set_skip_sensitive,
            clear_history,
            clear_history_everywhere,
            set_excluded_apps,
            key_fingerprint,
            show_main,
            hide_popover,
            send_clipboard,
            check_update,
            install_update,
        ])
        // Closing the window hides it: Copycat keeps syncing from the tray, and
        // "Open Copycat" there needs a window left to show. Quitting is the
        // tray menu's job.
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && window.label() == "main"
            {
                api.prevent_close();
                let _ = window.hide();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|_app, _event| {
            // Android closes the window on a swipe from recents. The node must
            // outlive it, and SyncService keeps the process for exactly that.
            #[cfg(target_os = "android")]
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &_event
            {
                api.prevent_exit();
            }

            // Quitting: say goodbye, or this device would look online to the
            // others until their connection to it times out.
            #[cfg(desktop)]
            if let tauri::RunEvent::Exit = &_event
                && let Ok(node) = _app.state::<App>().node()
            {
                node.hang_up();
            }

            // Clicking the Dock icon of a running app with no window showing.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen {
                has_visible_windows: false,
                ..
            } = _event
                && let Some(window) = _app.get_webview_window("main")
            {
                let _ = window.show();
                let _ = window.set_focus();
            }
        });
}

#[cfg(all(test, desktop))]
mod tests {
    use super::is_turkish;

    #[test]
    fn turkish_locales() {
        for locale in ["tr", "tr-TR", "TR-tr", "tr_TR.UTF-8", "tr_TR@euro"] {
            assert!(is_turkish(locale), "{locale}");
        }
        for locale in ["en-US", "en_GB.UTF-8", "trv", "C", "POSIX", ""] {
            assert!(!is_turkish(locale), "{locale}");
        }
    }
}
