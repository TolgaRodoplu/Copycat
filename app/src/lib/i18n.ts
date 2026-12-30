// The UI's words, in English and Turkish.
//
// The language follows the device and is decided once, when the app loads:
// there is no picker. A device set to Turkish gets Turkish, everything else
// gets English. Changing the system language takes effect on the next launch.
//
// `tr` is typed as `Strings`, so a key missing from it fails `npm run check`.
// Text between `**` is bold; see Rich.svelte.
//
// Turkish attaches suffixes to names, and their form depends on the name's
// last vowel. Device names are whatever the user typed, so the Turkish never
// suffixes one: it puts a name before a separate word ("… cihazından",
// "… ile") or after a colon ("Kaynak: …").

export type Lang = 'en' | 'tr'

/// The device's language. The webview reports the system's: WebView2 on
/// Windows, Android's WebView, WKWebView on Apple, and WebKitGTK from `LANG`.
export const lang: Lang = /^tr\b/i.test(navigator.language ?? '') ? 'tr' : 'en'

// Turkish casing needs it: CSS uppercase turns "i" into "İ" only under tr.
document.documentElement.lang = lang

const plural = (n: number, one: string, many: string) => (n === 1 ? one : many)

const en = {
  starting: 'Starting…',
  back: 'Back',
  dismiss: 'Dismiss',
  done: 'Done',
  cancel: 'Cancel',
  close: 'Close',
  continue: 'Continue',
  settings: 'Settings',
  devices: 'Devices',
  recent: 'Recent',
  copy: 'Copy',
  copied: 'Copied',
  open: 'Open',
  paused: 'Paused',
  thisDevice: 'this device',
  thisDeviceTitle: 'This device',
  thisPhone: 'this phone',
  // A clip whose device has since been removed from this one.
  removedDevice: 'a removed device',
  approve: 'Approve',
  deny: 'Deny',
  pauseAll: 'Pause all syncing',
  sendFromAnyApp: 'Send from any app',
  step: (n: number, of: number) => `Step ${n} of ${of}`,

  // Toasts
  deviceApproved: 'Device approved',
  deviceDenied: 'Device not added',
  requestExpired: 'Nobody answered the join request',
  confirmOnOther: (name: string) => `Now confirm the words on ${name}`,
  receivedFrom: (name: string | null) => `Received from ${name ?? 'a device'}`,
  sentTo: (n: number) => `Sent to ${n} ${plural(n, 'device', 'devices')}`,
  notSynced: (reason: string) => `Not synced — ${reason}`,
  historyCleared: 'History cleared',
  historyClearedElsewhere: 'History cleared by another device',
  nothingNewOnClipboard: 'Nothing new on your clipboard',
  couldNotSend: 'Copycat could not send that',
  nothingNewToSend: 'Nothing new to send',
  noDeviceInReach: 'No device in reach, kept in history',

  /// The core's `ClipSkipped` reasons, by their exact English text
  /// (core/src/sync.rs). One reworded there falls back to the English.
  skipReasons: {} as Record<string, string>,

  // Clip kinds, as the mono tags on history rows
  tags: { text: 'TEXT', link: 'LINK', rich: 'RICH' },

  // Relative times
  secondsAgo: (n: number) => `${n}s ago`,
  minutesAgo: (n: number) => `${n}m ago`,
  hoursAgo: (n: number) => `${n}h ago`,
  daysAgo: (n: number) => `${n}d ago`,
  decimal: '.',

  // Device status lines
  syncOff: 'Sync off',
  offlineSeen: (age: string) => `Offline · last seen ${age}`,
  onlineSynced: (age: string) => `Online · synced ${age}`,
  syncedWith: (n: number) => `Synced with ${n} ${plural(n, 'device', 'devices')}`,

  // Approve dialog
  wantsToJoin: (name: string) => `${name} wants to join`,
  usedYourCode: 'used your group code',
  // A member meeting a member it missed: both are in, they just never met.
  alreadyInGroup: (name: string) => `${name} is already in your group`,
  approvedElsewhere: 'approved on another device',
  wordsMatchOn: (name: string) => `Make sure these words match on the ${name}`,

  // Device detail
  deviceName: 'Device name',
  addressUnknown: 'address unknown',
  rename: 'Rename',
  status: 'Status',
  lastSeen: 'Last seen',
  key: 'Key',
  syncWithThisDevice: 'Sync with this device',
  syncWith: (name: string) => `Sync with ${name}`,
  removeConfirm: (name: string) =>
    `Remove ${name}? It will have to be approved again to rejoin.`,
  keep: 'Keep',
  remove: 'Remove',
  removeDevice: 'Remove device',
  openDevice: (name: string) => `Open ${name}`,

  // History row
  hiddenNotSynced: 'Hidden · not synced',

  // Main window
  filterAll: 'All',
  filterText: 'Text',
  filterLinks: 'Links',
  retention: { day1: 'Kept 1 day', days7: 'Kept 7 days', days30: 'Kept 30 days', forever: 'Kept forever' },
  localNetwork: 'local network',
  groupCode: 'Group code',
  change: 'Change',
  pauseAllSub: 'Stop sending and receiving here',
  online: (n: number) => `${n} online`,
  aloneInGroup: 'Enter this code on your other devices to add them.',
  searchHistory: 'Search history',
  encryptedLocal: 'Encrypted · local network only',
  latestFrom: (origin: string, age: string) => `Latest · from ${origin} · ${age}`,
  history: 'History',
  noMatch: (search: string) => `Nothing in history matches "${search}".`,
  emptyHistory: "Copy something on any device. It'll show up here.",

  // Onboarding
  welcomeTitle: 'Your clipboard, on every device',
  welcomeLead:
    'Copy on one device, paste on another. Copycat works over your local network — clips never leave it.',
  createGroup: 'Create a new group',
  joinGroup: 'Join an existing group',
  enterCode: 'Enter your group code',
  enterCodeLead: 'Use the same 4 digits as your other devices. Find it in Copycat on any of them.',
  delete: 'Delete',
  waitingApproval: 'Waiting for approval',
  approveOn: (name: string) => `Approve this device on ${name}.`,
  checkWords: 'Check the words',
  sameWordsOn: (name: string) => `Does ${name} show the same words?`,
  approveOnAny: 'Approve this device on any device in your group.',
  sameWordsOnAny: 'Look at any device in your group. Does it show the same words?',
  notAnswered: 'Nobody answered',
  notAnsweredLead: 'The request ran out. Open Copycat on a device in your group and ask again.',
  notAccepted: 'Not added to the group',
  notAcceptedLead: 'A refused device can ask again after 10 minutes.',
  askAgain: 'Ask again',
  wordsMatch: 'They match',
  wordsDiffer: 'They don’t',
  lookingForOthers: 'Looking for your other devices',
  lookingForOthersLead:
    'They need Copycat open and the same code. Both devices must be on the same network.',
  leaveTitle: 'Leave this group?',
  leaveLead:
    'This device stops syncing, and your other devices remove it. The history on this device stays.',
  leave: 'Leave group',
  changeGroup: 'Change group',
  changeGroupLead: 'Leave this group to join another or create a new one.',
  differentCode: 'Use a different code',

  // Phone home
  lookingForDevices: 'Looking for your devices…',
  fromOrigin: (origin: string, age: string) => `from ${origin} · ${age}`,
  copiedPasteAnywhere: 'Copied, paste anywhere',
  tapToCopy: 'Tap to copy',
  nothingYet: 'Nothing yet. Copy something on another device.',
  sendMyClipboard: 'Send my clipboard',
  noDevicesYet: (code: string) => `No devices yet. Enter code ${code} on another device.`,
  tabClips: 'Clips',

  // Menu setup (Android)
  menuLead:
    "Select text anywhere and tap **Copycat** in the menu that appears. It goes to your other devices without leaving the app you're in.",
  menuSwitchOn: 'Switch on **Copycat**. Samsung hides it until you do.',
  openSwitch: 'Open the switch',
  menuHoldThenTap: 'Press and hold the text below, then tap **Copycat**.',
  menuHold: 'Press and hold the text below to select it.',
  menuManageApps: 'Tap **⋮**, then **Manage apps**.',
  menuSelectAgain: 'Select the text again and tap **Copycat**.',
  menuTap: "Tap **Copycat**. If it isn't there, tap **⋮** first.",
  menuSample: 'Select this text to try it',
  itWorks: 'It works',
  inYourMenu: 'Copycat is in your menu. Nothing was sent.',
  waitingForTap: 'Waiting for you to tap Copycat',
  appsWithoutMenu: 'Apps without this menu',
  appsWithoutMenuLead:
    "Some apps, like WhatsApp, show their own menu instead. Copy as usual, then swipe down and tap Copycat's notification, or its **Send clipboard** tile in Quick Settings.",
  addTile: 'Add the tile',
  skipForNow: 'Skip for now',
  findInSettings: 'You can find this again in Settings.',

  // Settings
  retentionShort: { day1: '1 day', days7: '7 days', days30: '30 days', forever: 'Forever' },
  privacyAndSync: 'Privacy & sync',
  e2e: 'End-to-end encrypted',
  e2eLead: 'Clips never leave your network. Each device has its own key; approved devices are pinned.',
  keepHistoryFor: 'Keep history for',
  clearThisDevice: 'Clear this device',
  clearAllDevices: 'Clear on all devices',
  clearAllConfirm: 'Clear history on every device in this group? This cannot be undone.',
  clearEverywhere: 'Clear everywhere',
  skipSensitive: 'Skip passwords & sensitive copies',
  skipSensitiveLabel: 'Skip passwords and sensitive copies',
  honorsConcealed: 'Honors “concealed” clipboard flags from password managers.',
  neverSyncFrom: 'Never sync from these apps:',
  stopExcluding: (name: string) => `Stop excluding ${name}`,
  processName: 'Process name',
  processNameLabel: 'Application process name',
  addApp: '+ Add app',
  processNote: 'Matched against the process that owns the clipboard — e.g. 1Password, Bitwarden, KeePassXC.',
  sendFromAnyAppLead: "Select text and tap **Copycat** in the menu, or copy and tap Copycat's notification.",
  showMeHow: 'Show me how',
  updates: 'Check for updates',
  updatesLead:
    'Once a day, Copycat asks GitHub for the latest version. That is its only contact with the internet: GitHub sees your IP address, but nothing about your devices or clips.',
  versionIs: (version: string) => `Version ${version}`,

  // Update notices
  updateReady: (version: string) => `Copycat ${version} is available`,
  updateInstallLead: 'Copycat closes for a moment and opens again. Your group and history stay.',
  updateLinkLead: 'Download it and install it over this version. Your group and history stay.',
  updateNow: 'Update',
  updating: 'Updating…',
  openDownload: 'Open download page',
  later: 'Later',
  updateHere: 'Update Copycat on this device',
  updateHereLead: (name: string) => `${name} has a newer version, and the two can't connect.`,
  updateThere: (name: string) => `Update Copycat on ${name}`,
  updateThereLead: "It has an older version, and the two can't connect.",

  // Tray popover
  pausedHere: 'Paused on this device',
  noDevicesOnline: 'No devices online',
  pause: 'Pause',
  fromOriginTitle: (origin: string, age: string) => `From ${origin} · ${age}`,
  clickToCopy: 'Click to copy',
  nothingCopied: 'Nothing copied yet',
  copySomething: 'Copy something on any device',
  chipTitle: (name: string, syncing: boolean) => `${name} — ${syncing ? 'syncing' : 'sync off'}`,
  openCopycat: 'Open Copycat',
}

export type Strings = typeof en

const tr: Strings = {
  starting: 'Başlatılıyor…',
  back: 'Geri',
  dismiss: 'Kapat',
  done: 'Tamam',
  cancel: 'İptal',
  close: 'Kapat',
  continue: 'Devam',
  settings: 'Ayarlar',
  devices: 'Cihazlar',
  recent: 'Son kopyalananlar',
  copy: 'Kopyala',
  copied: 'Kopyalandı',
  open: 'Aç',
  paused: 'Duraklatıldı',
  thisDevice: 'bu cihaz',
  thisDeviceTitle: 'Bu cihaz',
  thisPhone: 'bu telefon',
  removedDevice: 'kaldırılan bir cihaz',
  approve: 'Onayla',
  deny: 'Reddet',
  pauseAll: 'Tüm eşitlemeyi duraklat',
  sendFromAnyApp: 'Her uygulamadan gönderin',
  step: (n, of) => `Adım ${n}/${of}`,

  deviceApproved: 'Cihaz onaylandı',
  deviceDenied: 'Cihaz eklenmedi',
  requestExpired: 'Katılma isteğini kimse yanıtlamadı',
  confirmOnOther: (name) => `Şimdi kelimeleri ${name} üzerinde onaylayın`,
  receivedFrom: (name) => (name ? `Alındı: ${name}` : 'Bir cihazdan alındı'),
  sentTo: (n) => `${n} cihaza gönderildi`,
  notSynced: (reason) => `Eşitlenmedi: ${reason}`,
  historyCleared: 'Geçmiş temizlendi',
  historyClearedElsewhere: 'Geçmiş başka bir cihazdan temizlendi',
  nothingNewOnClipboard: 'Panonuzda yeni bir şey yok',
  couldNotSend: 'Copycat bunu gönderemedi',
  nothingNewToSend: 'Gönderilecek yeni bir şey yok',
  noDeviceInReach: 'Erişilebilir cihaz yok, geçmişte tutuldu',

  skipReasons: {
    'concealed by the source application': 'kaynak uygulama bunu gizli olarak işaretledi',
    'syncing is paused here': 'bu cihazda eşitleme duraklatıldı',
  },

  tags: { text: 'METİN', link: 'LİNK', rich: 'ZENGİN' },

  secondsAgo: (n) => `${n} sn önce`,
  minutesAgo: (n) => `${n} dk önce`,
  hoursAgo: (n) => `${n} sa önce`,
  daysAgo: (n) => `${n} gün önce`,
  decimal: ',',

  syncOff: 'Eşitleme kapalı',
  offlineSeen: (age) => `Çevrimdışı · son görülme ${age}`,
  onlineSynced: (age) => `Çevrimiçi · eşitlendi ${age}`,
  syncedWith: (n) => `${n} cihazla eşitlendi`,

  wantsToJoin: (name) => `${name} katılmak istiyor`,
  usedYourCode: 'grup kodunuzu kullandı',
  alreadyInGroup: (name) => `${name} zaten grubunuzda`,
  approvedElsewhere: 'başka bir cihazda onaylandı',
  wordsMatchOn: (name) => `Bu kelimelerin ${name} cihazında da aynı olduğundan emin olun`,

  deviceName: 'Cihaz adı',
  addressUnknown: 'adres bilinmiyor',
  rename: 'Yeniden adlandır',
  status: 'Durum',
  lastSeen: 'Son görülme',
  key: 'Anahtar',
  syncWithThisDevice: 'Bu cihazla eşitle',
  syncWith: (name) => `${name} ile eşitle`,
  removeConfirm: (name) =>
    `${name} kaldırılsın mı? Yeniden katılabilmesi için tekrar onaylanması gerekecek.`,
  keep: 'Vazgeç',
  remove: 'Kaldır',
  removeDevice: 'Cihazı kaldır',
  openDevice: (name) => `${name} cihazını aç`,

  hiddenNotSynced: 'Gizli · eşitlenmedi',

  filterAll: 'Tümü',
  filterText: 'Metin',
  filterLinks: 'Bağlantılar',
  retention: {
    day1: '1 gün saklanır',
    days7: '7 gün saklanır',
    days30: '30 gün saklanır',
    forever: 'Süresiz saklanır',
  },
  localNetwork: 'yerel ağ',
  groupCode: 'Grup kodu',
  change: 'Değiştir',
  pauseAllSub: 'Bu cihazda göndermeyi ve almayı durdur',
  online: (n) => `${n} çevrimiçi`,
  aloneInGroup: 'Diğer cihazlarınızı eklemek için bu kodu onlarda girin.',
  searchHistory: 'Geçmişte ara',
  encryptedLocal: 'Şifreli · yalnızca yerel ağ',
  latestFrom: (origin, age) => `Son kopya · kaynak: ${origin} · ${age}`,
  history: 'Geçmiş',
  noMatch: (search) => `Geçmişte "${search}" ile eşleşen bir şey yok.`,
  emptyHistory: 'Herhangi bir cihazda bir şey kopyalayın, burada görünecek.',

  welcomeTitle: 'Panonuz, tüm cihazlarınızda',
  welcomeLead:
    'Bir cihazda kopyalayın, diğerinde yapıştırın. Copycat yerel ağınız üzerinden çalışır; kopyaladıklarınız ağın dışına hiç çıkmaz.',
  createGroup: 'Yeni grup oluştur',
  joinGroup: 'Mevcut bir gruba katıl',
  enterCode: 'Grup kodunuzu girin',
  enterCodeLead:
    'Diğer cihazlarınızdaki 4 haneli kodun aynısını kullanın. Kodu herhangi birindeki Copycat ekranında bulabilirsiniz.',
  delete: 'Sil',
  waitingApproval: 'Onay bekleniyor',
  approveOn: (name) => `Bu cihazı ${name} üzerinden onaylayın.`,
  checkWords: 'Kelimeleri kontrol edin',
  sameWordsOn: (name) => `${name} cihazında da aynı kelimeler mi görünüyor?`,
  approveOnAny: 'Bu cihazı grubunuzdaki herhangi bir cihazdan onaylayın.',
  sameWordsOnAny: 'Grubunuzdaki herhangi bir cihaza bakın. Aynı kelimeler mi görünüyor?',
  notAnswered: 'Kimse yanıtlamadı',
  notAnsweredLead: 'İsteğin süresi doldu. Grubunuzdaki bir cihazda Copycat’i açıp yeniden isteyin.',
  notAccepted: 'Gruba eklenmedi',
  notAcceptedLead: 'Reddedilen bir cihaz 10 dakika sonra yeniden isteyebilir.',
  askAgain: 'Yeniden iste',
  wordsMatch: 'Aynı',
  wordsDiffer: 'Farklı',
  lookingForOthers: 'Diğer cihazlarınız aranıyor',
  lookingForOthersLead:
    'Onlarda da Copycat açık ve aynı kod girilmiş olmalı. İki cihaz da aynı ağda olmalı.',
  leaveTitle: 'Gruptan ayrılınsın mı?',
  leaveLead:
    'Bu cihaz eşitlemeyi bırakır ve diğer cihazlarınız onu listeden kaldırır. Bu cihazdaki geçmiş kalır.',
  leave: 'Gruptan ayrıl',
  changeGroup: 'Grubu değiştir',
  changeGroupLead: 'Başka bir gruba katılmak veya yeni grup oluşturmak için bu gruptan ayrılın.',
  differentCode: 'Başka bir kod kullan',

  lookingForDevices: 'Cihazlarınız aranıyor…',
  fromOrigin: (origin, age) => `kaynak: ${origin} · ${age}`,
  copiedPasteAnywhere: 'Kopyalandı, istediğiniz yere yapıştırın',
  tapToCopy: 'Kopyalamak için dokunun',
  nothingYet: 'Henüz bir şey yok. Başka bir cihazda bir şey kopyalayın.',
  sendMyClipboard: 'Panomu gönder',
  noDevicesYet: (code) => `Henüz cihaz yok. Başka bir cihazda ${code} kodunu girin.`,
  tabClips: 'Pano',

  menuLead:
    'Herhangi bir yerde metin seçin ve açılan menüde **Copycat** seçeneğine dokunun. Metin, bulunduğunuz uygulamadan çıkmadan diğer cihazlarınıza gider.',
  menuSwitchOn: '**Copycat** seçeneğini açın. Samsung, siz açana kadar onu gizler.',
  openSwitch: 'Ayarı aç',
  menuHoldThenTap: 'Aşağıdaki metne basılı tutun, ardından **Copycat** seçeneğine dokunun.',
  menuHold: 'Seçmek için aşağıdaki metne basılı tutun.',
  menuManageApps: '**⋮** simgesine, ardından **Uygulamaları yönet** seçeneğine dokunun.',
  menuSelectAgain: 'Metni yeniden seçin ve **Copycat** seçeneğine dokunun.',
  menuTap: '**Copycat** seçeneğine dokunun. Orada değilse önce **⋮** simgesine dokunun.',
  menuSample: 'Denemek için bu metni seçin',
  itWorks: 'Çalışıyor',
  inYourMenu: 'Copycat menünüzde. Hiçbir şey gönderilmedi.',
  waitingForTap: 'Copycat seçeneğine dokunmanız bekleniyor',
  appsWithoutMenu: 'Bu menüyü göstermeyen uygulamalar',
  appsWithoutMenuLead:
    "WhatsApp gibi bazı uygulamalar bunun yerine kendi menülerini gösterir. Her zamanki gibi kopyalayın, sonra ekranı aşağı kaydırıp Copycat bildirimine ya da Hızlı Ayarlar'daki **Panoyu gönder** kutucuğuna dokunun.",
  addTile: 'Kutucuğu ekle',
  skipForNow: 'Şimdilik atla',
  findInSettings: "Bunu daha sonra Ayarlar'da yeniden bulabilirsiniz.",

  retentionShort: { day1: '1 gün', days7: '7 gün', days30: '30 gün', forever: 'Süresiz' },
  privacyAndSync: 'Gizlilik ve eşitleme',
  e2e: 'Uçtan uca şifreli',
  e2eLead:
    'Kopyaladıklarınız ağınızın dışına çıkmaz. Her cihazın kendi anahtarı vardır; onaylanan cihazlar sabitlenir.',
  keepHistoryFor: 'Geçmişin saklanma süresi',
  clearThisDevice: 'Bu cihazda temizle',
  clearAllDevices: 'Tüm cihazlarda temizle',
  clearAllConfirm: 'Bu gruptaki tüm cihazlarda geçmiş temizlensin mi? Bu işlem geri alınamaz.',
  clearEverywhere: 'Her yerde temizle',
  skipSensitive: 'Parolaları ve hassas kopyaları atla',
  skipSensitiveLabel: 'Parolaları ve hassas kopyaları atla',
  honorsConcealed: 'Parola yöneticilerinin “gizli” pano işaretlerine uyar.',
  neverSyncFrom: 'Şu uygulamalardan hiçbir zaman eşitleme yapma:',
  stopExcluding: (name) => `${name} uygulamasını listeden çıkar`,
  processName: 'İşlem adı',
  processNameLabel: 'Uygulama işlem adı',
  addApp: '+ Uygulama ekle',
  processNote: 'Panoyu kullanan işlemin adıyla karşılaştırılır; ör. 1Password, Bitwarden, KeePassXC.',
  sendFromAnyAppLead:
    'Metin seçip menüde **Copycat** seçeneğine dokunun ya da kopyalayıp Copycat bildirimine dokunun.',
  showMeHow: 'Nasıl yapılır göster',
  updates: 'Güncellemeleri denetle',
  updatesLead:
    'Copycat günde bir kez GitHub’a en son sürümü sorar. İnternetle tek bağlantısı budur: GitHub IP adresinizi görür, cihazlarınız veya kopyaladıklarınız hakkında hiçbir şey görmez.',
  versionIs: (version) => `Sürüm ${version}`,

  updateReady: (version) => `Copycat ${version} hazır`,
  updateInstallLead: 'Copycat kısa süreliğine kapanıp yeniden açılır. Grubunuz ve geçmişiniz kalır.',
  updateLinkLead: 'İndirip bu sürümün üzerine kurun. Grubunuz ve geçmişiniz kalır.',
  updateNow: 'Güncelle',
  updating: 'Güncelleniyor…',
  openDownload: 'İndirme sayfasını aç',
  later: 'Sonra',
  updateHere: 'Bu cihazda Copycat’i güncelleyin',
  updateHereLead: (name) => `${name} daha yeni bir sürüm kullanıyor ve ikisi bağlanamıyor.`,
  updateThere: (name) => `${name} cihazında Copycat’i güncelleyin`,
  updateThereLead: 'Daha eski bir sürüm kullanıyor ve ikisi bağlanamıyor.',

  pausedHere: 'Bu cihazda duraklatıldı',
  noDevicesOnline: 'Çevrimiçi cihaz yok',
  pause: 'Duraklat',
  fromOriginTitle: (origin, age) => `Kaynak: ${origin} · ${age}`,
  clickToCopy: 'Kopyalamak için tıklayın',
  nothingCopied: 'Henüz bir şey kopyalanmadı',
  copySomething: 'Herhangi bir cihazda bir şey kopyalayın',
  chipTitle: (name, syncing) => `${name} — ${syncing ? 'eşitleniyor' : 'eşitleme kapalı'}`,
  openCopycat: "Copycat'i aç",
}

export const t: Strings = lang === 'tr' ? tr : en
