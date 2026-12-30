//! Watching the local clipboard, and applying clips that arrive from peers.
//!
//! Copycat syncs text, and links as a kind of text. Images and files are left
//! alone: sending those is a different tool's job.
//!
//! # The echo problem
//!
//! Applying a received clip *is* a clipboard write, so a naive watcher sees it,
//! decides the user copied something, and sends it straight back. The peer does
//! the same, and one copy ping-pongs forever. [`EchoGuard`] holds the hashes of
//! clips we wrote ourselves and refuses to announce them.
//!
//! # Why a dedicated thread
//!
//! Clipboard handles are not portable across threads — X11 keeps a live
//! connection, and the Win32 clipboard is tied to the thread that opens it. One
//! thread owns the handle and talks to the rest of the app over channels, so
//! nothing has to pretend `Clipboard` is `Send`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

use crate::state::{ClipKind, Millis};

/// How often the clipboard is sampled.
///
/// Also the debounce: a burst of writes inside one interval is seen once, which
/// matters because some applications write a clipboard several times in a row
/// while converting formats.
pub const POLL_INTERVAL: Duration = Duration::from_millis(300);

/// How long a clip we wrote stays un-announceable.
///
/// Generous on purpose: a slow peer may echo the same content back seconds
/// later, and re-announcing it would restart the loop.
const ECHO_TTL: Duration = Duration::from_secs(10);

/// Longest text clip accepted. Beyond this it is a document, not a clipboard
/// snippet. [`crate::transport::MAX_MESSAGE`] is sized so a clip this long always
/// fits in one message.
pub const MAX_TEXT: usize = 1024 * 1024;

/// Something the user copied here, ready to announce to peers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalClip {
    pub kind: ClipKind,
    pub mime: String,
    /// BLAKE3 of the text, hex. Drives dedupe and the echo guard.
    pub hash: String,
    pub text: String,
    pub preview: String,
    /// Length of the text in bytes.
    pub size: u64,
    /// A concealed copy. Recorded in history so the user can see it was
    /// skipped, never sent, never copyable.
    pub sensitive: bool,
}

impl LocalClip {
    /// A copy of `text`, whose hash the caller already has.
    ///
    /// A concealed clip keeps its hash and kind — so history can show that
    /// something was skipped — and nothing else.
    pub(crate) fn of(text: String, hash: String, sensitive: bool) -> Self {
        if sensitive {
            return LocalClip {
                kind: ClipKind::Text,
                mime: String::new(),
                hash,
                text: String::new(),
                preview: String::new(),
                size: 0,
                sensitive: true,
            };
        }
        LocalClip {
            kind: kind_of(&text),
            mime: "text/plain".into(),
            hash,
            size: text.len() as u64,
            preview: preview_of(&text),
            text,
            sensitive: false,
        }
    }
}

/// User settings that change what the watcher reports, adjustable while running.
#[derive(Debug, Clone)]
pub struct WatchSettings {
    /// Honour concealed-clipboard flags and the excluded-app list.
    pub skip_sensitive: bool,
    /// Process names never synced from, e.g. `1Password`, `KeePassXC`.
    /// Matched case-insensitively against the file stem of the owning process.
    pub excluded_apps: Vec<String>,
    /// The local master switch. While paused nothing is announced.
    pub paused: bool,
}

impl Default for WatchSettings {
    fn default() -> Self {
        Self {
            skip_sensitive: true,
            excluded_apps: Vec::new(),
            paused: false,
        }
    }
}

/// Hashes of clips this device wrote, so they are never announced back.
#[derive(Debug, Default)]
pub struct EchoGuard {
    recent: Mutex<VecDeque<(String, Instant)>>,
}

impl EchoGuard {
    pub fn remember(&self, hash: &str) {
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        recent.push_back((hash.to_string(), Instant::now()));
        prune(&mut recent);
    }

    pub fn contains(&self, hash: &str) -> bool {
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        prune(&mut recent);
        recent.iter().any(|(h, _)| h == hash)
    }
}

fn prune(recent: &mut VecDeque<(String, Instant)>) {
    let now = Instant::now();
    while let Some((_, at)) = recent.front() {
        if now.duration_since(*at) > ECHO_TTL {
            recent.pop_front();
        } else {
            break;
        }
    }
}

pub fn hash_of(content: &[u8]) -> String {
    crate::identity::hex_lower(blake3::hash(content).as_bytes())
}

/// Links are called out separately in the UI, with their own filter chip and an
/// "Open" button, so the kind is decided once here.
pub fn kind_of(text: &str) -> ClipKind {
    let trimmed = text.trim();
    let looks_like_url = (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && !trimmed.contains(char::is_whitespace)
        && trimmed.len() > 10;

    if looks_like_url {
        ClipKind::Link
    } else {
        ClipKind::Text
    }
}

/// One line, trimmed, short enough for a history row.
pub fn preview_of(text: &str) -> String {
    const MAX: usize = 120;
    let collapsed: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match collapsed.char_indices().nth(MAX) {
        Some((cut, _)) => format!("{}…", &collapsed[..cut]),
        None => collapsed,
    }
}

/// The text on the clipboard, if it is something to sync.
///
/// Nothing while a file selection is on it: Finder and Nautilus put the file's
/// *name* there as text alongside it, and syncing a copied video as the string
/// "movie.mp4" would be wrong. An image with no text is not read at all.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn sample(board: &mut arboard::Clipboard) -> Option<String> {
    if holds_files(board) {
        return None;
    }
    match board.get_text() {
        Ok(text) if !text.is_empty() && text.len() <= MAX_TEXT => Some(text),
        // No text, or text too large to be a clipboard snippet.
        _ => None,
    }
}

/// Whether the clipboard holds a file selection (`CF_HDROP`). An availability
/// check only: this runs on every poll, and opening the clipboard three times
/// a second is rude to every other application on the machine.
#[cfg(windows)]
fn holds_files(_board: &mut arboard::Clipboard) -> bool {
    use clipboard_win::formats::FileList;
    clipboard_win::is_format_avail(u32::from(&FileList))
}

/// File URLs on macOS, `text/uri-list` on Linux — both through arboard.
#[cfg(all(not(windows), any(target_os = "macos", target_os = "linux")))]
fn holds_files(board: &mut arboard::Clipboard) -> bool {
    board.get().file_list().is_ok_and(|paths| !paths.is_empty())
}

/// Local copies arrive here. Separate from [`ClipboardHandle`] because reading
/// a channel needs `&mut` while the rest of the app only ever writes — keeping
/// them apart means the handle can be shared freely.
pub type LocalClips = tokio::sync::mpsc::UnboundedReceiver<LocalClip>;

/// Write access to the clipboard thread: cheap to clone, safe to share.
///
/// What it carries to that thread is text from a peer, on its way to the
/// clipboard.
#[derive(Clone)]
pub struct ClipboardHandle {
    apply: std::sync::mpsc::Sender<String>,
    settings: Arc<Mutex<WatchSettings>>,
    echo: Arc<EchoGuard>,
    /// Phones only: the far ends of the two channels a watcher thread would own
    /// on desktop. See the mobile [`watch`].
    #[cfg(any(target_os = "android", target_os = "ios"))]
    writes: Arc<Mutex<Option<std::sync::mpsc::Receiver<String>>>>,
    #[cfg(any(target_os = "android", target_os = "ios"))]
    local: tokio::sync::mpsc::UnboundedSender<LocalClip>,
}

impl ClipboardHandle {
    /// Put text from a peer onto the clipboard.
    ///
    /// Registers the hash with the echo guard *before* the write, so the watcher
    /// cannot sample it in between and treat it as a local copy.
    pub fn apply(&self, text: String) -> Result<()> {
        self.echo.remember(&hash_of(text.as_bytes()));
        self.apply
            .send(text)
            .context("the clipboard thread is gone")
    }

    pub fn update_settings(&self, f: impl FnOnce(&mut WatchSettings)) {
        let mut settings = self.settings.lock().unwrap_or_else(|e| e.into_inner());
        f(&mut settings);
    }

    pub fn settings(&self) -> WatchSettings {
        self.settings
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn echo_guard(&self) -> Arc<EchoGuard> {
        self.echo.clone()
    }

    /// The text peers sent, for the app to put on the phone's clipboard. Once:
    /// there is one reader.
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn take_writes(&self) -> Option<std::sync::mpsc::Receiver<String>> {
        self.writes.lock().unwrap_or_else(|e| e.into_inner()).take()
    }

    /// Text the app read off the phone's clipboard — "Send my clipboard" —
    /// announced exactly as the desktop watcher would announce a copy.
    ///
    /// `concealed`: the copying app marked it sensitive (Android 13's
    /// `EXTRA_IS_SENSITIVE`). Skipped like a concealed desktop copy, unless the
    /// user turned "Skip passwords & sensitive copies" off.
    ///
    /// Returns false when there is nothing to send: empty, too long, or what a
    /// peer just put there (sending it back would be an echo).
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn copied_here(&self, text: String, concealed: bool) -> bool {
        if text.is_empty() || text.len() > MAX_TEXT {
            return false;
        }
        let hash = hash_of(text.as_bytes());
        if self.echo.contains(&hash) {
            return false;
        }
        let sensitive = concealed && self.settings().skip_sensitive;
        self.local
            .send(LocalClip::of(text, hash, sensitive))
            .is_ok()
    }
}

/// Phones: no watcher thread. iOS and Android let an app read the clipboard
/// only while it is in front, and only through the platform's own API — which
/// the app reaches through a Tauri plugin, not this crate. So the app drains
/// [`ClipboardHandle::take_writes`] onto the clipboard and hands copies in
/// through [`ClipboardHandle::copied_here`]; everything after that is the same
/// path the desktop watcher feeds.
#[cfg(any(target_os = "android", target_os = "ios"))]
pub fn watch(settings: WatchSettings) -> Result<(ClipboardHandle, LocalClips)> {
    let (local_tx, local_rx) = tokio::sync::mpsc::unbounded_channel();
    let (apply_tx, apply_rx) = std::sync::mpsc::channel::<String>();
    let handle = ClipboardHandle {
        apply: apply_tx,
        settings: Arc::new(Mutex::new(settings)),
        echo: Arc::new(EchoGuard::default()),
        writes: Arc::new(Mutex::new(Some(apply_rx))),
        local: local_tx,
    };
    Ok((handle, local_rx))
}

/// Held for every use of the system clipboard. macOS has one pasteboard object
/// per process and does not let threads use it at the same time, or the process
/// crashes. Watchers overlap for a moment when a device leaves one group and
/// joins another.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
static BOARD: Mutex<()> = Mutex::new(());

/// Start watching the clipboard on a dedicated thread.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
pub fn watch(settings: WatchSettings) -> Result<(ClipboardHandle, LocalClips)> {
    let (local_tx, local_rx) = tokio::sync::mpsc::unbounded_channel();
    let (apply_tx, apply_rx) = std::sync::mpsc::channel::<String>();

    let settings = Arc::new(Mutex::new(settings));
    let echo = Arc::new(EchoGuard::default());

    // Built on the watcher thread: on X11 the handle owns a live connection and
    // must not be created here and moved there.
    let thread_settings = settings.clone();
    let thread_echo = echo.clone();

    std::thread::Builder::new()
        .name("copycat-clipboard".into())
        .spawn(move || {
            let in_use = || BOARD.lock().unwrap_or_else(|e| e.into_inner());
            let first_use = in_use();
            let mut board = match arboard::Clipboard::new() {
                Ok(b) => b,
                Err(e) => {
                    log::error!("clipboard unavailable: {e}");
                    return;
                }
            };

            // Seeded with whatever is already on the clipboard, so starting
            // Copycat does not announce something copied before it ran. This
            // must use the same sampler as the loop below, or what it skips
            // would be announced as a fresh copy on every launch.
            let mut last_hash = sample(&mut board).map(|text| hash_of(text.as_bytes()));
            drop(first_use);
            log::info!(
                "clipboard watcher started (clipboard currently {})",
                match &last_hash {
                    Some(_) => "holds text",
                    None => "holds no text Copycat syncs",
                }
            );

            loop {
                // Applies first: a received clip must be on the clipboard before
                // the sample below, or it reads as a local copy.
                let using = in_use();
                while let Ok(text) = apply_rx.try_recv() {
                    last_hash = Some(hash_of(text.as_bytes()));
                    if let Err(e) = board.set_text(text) {
                        log::warn!("could not write the clipboard: {e}");
                    }
                }

                if local_tx.is_closed() {
                    return;
                }

                let settings = thread_settings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .clone();

                let Some(text) = sample(&mut board) else {
                    drop(using);
                    std::thread::sleep(POLL_INTERVAL);
                    continue;
                };

                let hash = hash_of(text.as_bytes());
                let unchanged = last_hash.as_deref() == Some(hash.as_str());

                if !unchanged {
                    log::debug!("clipboard changed to {}", &hash[..12]);
                }

                if !unchanged && !thread_echo.contains(&hash) && !settings.paused {
                    let sensitive =
                        settings.skip_sensitive && is_sensitive(&settings.excluded_apps);
                    if local_tx
                        .send(LocalClip::of(text, hash.clone(), sensitive))
                        .is_err()
                    {
                        return;
                    }
                }
                last_hash = Some(hash);

                drop(using);
                std::thread::sleep(POLL_INTERVAL);
            }
        })
        .context("spawning the clipboard thread")?;

    Ok((
        ClipboardHandle {
            apply: apply_tx,
            settings,
            echo,
        },
        local_rx,
    ))
}

/// Whether the current clipboard contents must not be synced.
///
/// Two independent signals, either of which is enough:
///
/// * the concealed-clipboard flag, which password managers set
/// * the owning process being on the excluded list
#[cfg(windows)]
fn is_sensitive(excluded_apps: &[String]) -> bool {
    concealed_flag_set() || owner_is_excluded(excluded_apps)
}

/// `ExcludeClipboardContentFromMonitorProcessing` — the documented Windows
/// signal for "do not record this". Its mere presence is the flag; it carries no
/// value. 1Password, Bitwarden and KeePassXC all set it.
///
/// Limitation: `CanIncludeInClipboardHistory` and `CanUploadToCloudClipboard`
/// carry a DWORD where 0 also means "no". Reading those would catch a few more
/// apps; presence alone would risk treating an explicit 1 as a refusal, so they
/// are left alone until something actually needs them.
#[cfg(windows)]
fn concealed_flag_set() -> bool {
    match clipboard_win::register_format("ExcludeClipboardContentFromMonitorProcessing") {
        Some(format) => clipboard_win::is_format_avail(format.get()),
        None => false,
    }
}

#[cfg(windows)]
fn owner_is_excluded(excluded_apps: &[String]) -> bool {
    if excluded_apps.is_empty() {
        return false;
    }
    match clipboard_owner_process() {
        Some(name) => excluded_apps
            .iter()
            .any(|app| app.eq_ignore_ascii_case(&name)),
        None => false,
    }
}

/// File stem of the process that owns the clipboard, e.g. `1Password`.
#[cfg(windows)]
fn clipboard_owner_process() -> Option<String> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HWND};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

    let owner = clipboard_win::get_owner()?;

    let mut pid: u32 = 0;
    // SAFETY: `owner` is a live window handle from the clipboard, and `pid` is a
    // valid out-pointer for the duration of the call.
    unsafe { GetWindowThreadProcessId(owner.as_ptr() as HWND, &mut pid) };
    if pid == 0 {
        return None;
    }

    // SAFETY: querying by pid with the most limited access right that works.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        return None;
    }

    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` and `len` describe the same buffer; the call writes at most
    // `len` UTF-16 units and updates `len` to what it wrote.
    let ok = unsafe { QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len) };
    // SAFETY: `handle` came from OpenProcess above and is closed exactly once.
    unsafe { CloseHandle(handle) };

    if ok == 0 {
        return None;
    }

    let path = std::ffi::OsString::from_wide(&buf[..len as usize]);
    std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
}

/// The macOS equivalents of the two Windows signals.
///
/// * the nspasteboard.org markers: `ConcealedType` (a password — 1Password,
///   Bitwarden, KeePassXC) and `TransientType` ("do not record this")
/// * the frontmost application being on the excluded list. A pasteboard has no
///   owner, but the copy happened within one poll, so the app in front made it.
#[cfg(target_os = "macos")]
fn is_sensitive(excluded_apps: &[String]) -> bool {
    use objc2_app_kit::{NSPasteboard, NSWorkspace};

    objc2::rc::autoreleasepool(|_| {
        let marked = NSPasteboard::generalPasteboard()
            .types()
            .is_some_and(|types| {
                types.iter().any(|t| {
                    let t = t.to_string();
                    t == "org.nspasteboard.ConcealedType" || t == "org.nspasteboard.TransientType"
                })
            });
        if marked || excluded_apps.is_empty() {
            return marked;
        }

        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return false;
        };
        // The display name and the executable's name can differ, so either
        // spelling in the settings list matches.
        let names = [
            app.localizedName().map(|n| n.to_string()),
            app.executableURL()
                .and_then(|url| url.lastPathComponent())
                .map(|n| n.to_string()),
        ];
        names.iter().flatten().any(|name| {
            excluded_apps
                .iter()
                .any(|app| app.eq_ignore_ascii_case(name))
        })
    })
}

/// KeePassXC's marker: it offers an `x-kde-passwordManagerHint` target with a
/// copied password, the KDE convention that clipboard managers honour. Linux
/// has no other.
///
/// Asked over X11, which under Wayland means XWayland — the same route arboard
/// reads the clipboard by. Runs only when the clipboard changed, so a fresh
/// connection per call costs nothing that matters.
///
/// Limitation: the excluded-apps list does nothing here. An X11 selection owner is
/// usually a hidden window with no `_NET_WM_PID`, so there is no reliable app
/// to match; the hint above is what KeePassXC users actually need.
#[cfg(target_os = "linux")]
fn is_sensitive(_excluded_apps: &[String]) -> bool {
    clipboard_offers("x-kde-passwordManagerHint").unwrap_or(false)
}

/// Whether the clipboard owner offers `target`, by asking it for `TARGETS`.
/// `None` when there is no X server or no owner, or it does not answer.
#[cfg(target_os = "linux")]
fn clipboard_offers(target: &str) -> Option<bool> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass};
    use x11rb::protocol::Event;

    let (conn, screen) = x11rb::connect(None).ok()?;
    let atom = |name: &str, only_if_exists| {
        conn.intern_atom(only_if_exists, name.as_bytes())
            .ok()?
            .reply()
            .ok()
            .map(|r| r.atom)
    };
    // Never interned by anyone means no client can be offering it.
    let wanted = atom(target, true)?;
    if wanted == x11rb::NONE {
        return Some(false);
    }
    let clipboard = atom("CLIPBOARD", false)?;
    let targets = atom("TARGETS", false)?;
    let property = atom("COPYCAT_TARGETS", false)?;

    // A selection is delivered to a window, so make an invisible one. It goes
    // away with the connection.
    let window = conn.generate_id().ok()?;
    let root = conn.setup().roots.get(screen)?.root;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_ONLY,
        x11rb::COPY_FROM_PARENT,
        &CreateWindowAux::new(),
    )
    .ok()?;
    conn.convert_selection(window, clipboard, targets, property, x11rb::CURRENT_TIME)
        .ok()?;
    conn.flush().ok()?;

    // A hung owner must not stall the clipboard thread.
    let deadline = Instant::now() + Duration::from_millis(200);
    loop {
        match conn.poll_for_event().ok()? {
            Some(Event::SelectionNotify(e)) if e.requestor == window => {
                if e.property == x11rb::NONE {
                    return None;
                }
                break;
            }
            Some(_) => {}
            None if Instant::now() > deadline => return None,
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }

    let reply = conn
        .get_property(false, window, property, AtomEnum::ATOM, 0, 1024)
        .ok()?
        .reply()
        .ok()?;
    let offered = reply.value32()?.any(|a| a == wanted);
    Some(offered)
}

/// Timestamp helper shared by the sync loop and the store.
pub fn now_millis() -> Millis {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as Millis)
        .unwrap_or(0)
}
