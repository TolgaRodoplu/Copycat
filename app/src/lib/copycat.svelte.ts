// The single source of truth for the UI.
//
// Two inputs: `state()` for a full snapshot, and one event channel that pushes
// changes as they happen. Events update what they can cheaply and otherwise ask
// for a fresh snapshot — a clip arriving changes history, device rows and
// counts at once, and refetching is simpler than patching each by hand.

import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { t } from './i18n'

export type Platform = 'windows' | 'macOs' | 'linux' | 'ios' | 'android'
export type ClipKind = 'text' | 'link' | 'rich'
export type Filter = 'all' | 'text' | 'links'
export type Retention = 'day1' | 'days7' | 'days30' | 'forever'

export type Device = {
  id: string
  name: string
  platform: Platform
  ip: string | null
  publicKey: string
  syncOn: boolean
  online: boolean
  lastSeen: number
}

export type Clip = {
  id: string
  kind: ClipKind
  mime: string
  size: number
  hash: string
  from: string | null
  ts: number
  preview: string
  sensitive: boolean
}

export type AppState = {
  thisDevice: Device
  devices: Device[]
  pausedAll: boolean
  pendingRequests: PendingRequest[]
  outgoingRequests: OutgoingRequest[]
  history: Clip[]
  filter: Filter
  retention: Retention
  skipSensitive: boolean
  excludedApps: string[]
  iosSendOnOpen: boolean
  groupCode: string | null
  incompatible: Incompatible[]
}

/// A device in the group whose version cannot connect to this one.
export type Incompatible = { deviceId: string; name: string; newer: boolean }

export type Bootstrap = {
  running: boolean
  groupCode: string | null
  deviceName: string
  deviceId: string | null
  keyFingerprint: string | null
  /// Running, but not let into the group yet.
  waiting: boolean
  version: string
  /// Whether this copy looks for new releases itself, and what it can do then.
  updates: 'install' | 'link' | null
}

/// A device asking to join, awaiting a human.
///
/// `deviceId` is present on the event but not in the state snapshot, which
/// identifies the request by key — so it is optional and the key is what the
/// dialog is keyed on.
export type PendingRequest = {
  publicKey: string
  deviceId?: string
  name: string
  platform: Platform
  /// `addr` from the event, `ip` from the snapshot; same value.
  addr?: string
  ip?: string
  fingerprint: string
  requestedAt?: number
  /// Already in the group, meeting this device for the first time.
  member?: boolean
}

/// Our own request to another device. The user confirms its words here too:
/// the other side saying yes does not prove who it is.
export type OutgoingRequest = {
  publicKey: string
  deviceId: string
  name: string
  fingerprint: string
  /// Confirmed here; the other device has yet to answer.
  confirmed: boolean
  /// Asking to join, so every device in the group shows these words.
  joining: boolean
}

/// How a request ended. `answered`: approved in the group, and the new
/// device's user has yet to confirm.
export type JoinOutcome = 'approved' | 'answered' | 'denied' | 'expired' | 'withdrawn'

type SyncEvent =
  | { type: 'peerOnline'; deviceId: string; name: string; platform: Platform; addr: string }
  | { type: 'peerOffline'; deviceId: string }
  | { type: 'awaitingApproval'; publicKey: string; deviceId: string; name: string; platform: Platform; fingerprint: string; joining: boolean }
  | ({ type: 'pairingRequested' } & PendingRequest)
  | { type: 'pairingResolved'; deviceId: string; outcome: JoinOutcome }
  | { type: 'devicesChanged' }
  | { type: 'clipReceived'; clip: Clip }
  | { type: 'clipSent'; hash: string; peers: number }
  | { type: 'clipSkipped'; reason: string }
  | { type: 'historyCleared'; by: string | null }
  | { type: 'left' }
  | { type: 'problem'; message: string }

/// Injected by MainActivity on Android; absent everywhere else.
interface AndroidBridge {
  takeShared(): string | null
  syncReady(): void
  syncStopped(): void
  fromStore(): boolean
  done(message: string): void
  isSamsung(): boolean
  openMenuSettings(): boolean
  canAddTile(): boolean
  addTile(): void
  clipConcealed(): boolean
  menuSetupSeen(): boolean
  markMenuSetupSeen(): void
  startMenuTest(): void
  menuTested(): boolean
  stopMenuTest(): void
}

export const android = (window as { CopycatAndroid?: AndroidBridge }).CopycatAndroid

/// Phones get the phone home screen in place of the two-column window. The user agent is
/// known before the node starts, which the platform in the state is not.
export const isPhone = /Android|iPhone|iPad/i.test(navigator.userAgent)

const RELEASES = 'TolgaRodoplu/Copycat/releases/latest'
const DAY = 24 * 60 * 60 * 1000

/// "0.10.0" is newer than "0.9.1", which comparing text gets wrong.
function isNewer(candidate: string, current: string): boolean {
  const [a, b] = [candidate, current].map((v) => v.split('.').map((n) => parseInt(n, 10) || 0))
  for (let i = 0; i < 3; i++) if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0)
  return false
}

class Copycat {
  boot = $state<Bootstrap | null>(null)
  app = $state<AppState | null>(null)
  filter = $state<Filter>('all')

  /// Devices asking to join. Each becomes an approve/deny dialog.
  pending = $state<PendingRequest[]>([])
  /// Our own requests, one per device asked: a new device asks every member it
  /// finds, and the user confirms the one they approve it on.
  outgoing = $state<OutgoingRequest[]>([])
  /// Joined an existing group and not yet approved into it: the node is
  /// running, but onboarding stays up to show the approval card.
  joining = $state(false)
  /// Android: the "send from any app" step is on screen. Once, after joining
  /// (or on the first launch of a build that has it), then again only when
  /// Settings asks for it.
  menuSetup = $state<'first' | 'again' | null>(
    android && !android.menuSetupSeen() ? 'first' : null,
  )
  /// The "leave this group?" dialog is open.
  confirmLeave = $state(false)
  /// Onboarding ran in this session, so the menu step is its step 3 of 3.
  onboarded = $state(false)

  /// Asked to join and was not let in. Asking again is up to the user.
  notJoined = $state<'expired' | 'denied' | null>(null)

  /// The version of a newer release, once one is found.
  update = $state<string | null>(null)
  updating = $state(false)
  /// Kept in the page, not the node: it matters before there is a group too.
  checkUpdates = $state(localStorage.getItem('checkUpdates') !== 'off')
  /// Update notices the user closed, until the next start.
  dismissed = $state<string[]>([])

  /// Short-lived notices: copy confirmations, skipped clips, errors.
  notice = $state<string | null>(null)
  error = $state<string | null>(null)

  async init() {
    // Listen before the first fetch, so an event during startup is not lost.
    await listen<SyncEvent>('copycat://event', (e) => this.#handle(e.payload))
    await this.refreshBoot()
    if (this.boot?.running) await this.refresh()
    // Android brings the app forward with text from another app's selection
    // menu or Share sheet: on a cold start that is now, otherwise on resume.
    document.addEventListener('visibilitychange', () => {
      if (!document.hidden) this.sendShared()
    })
    this.sendShared()
  }

  async refreshBoot() {
    try {
      this.boot = await invoke<Bootstrap>('bootstrap')
      // Also after a restart: a device not let in yet goes on waiting.
      this.joining = this.boot.waiting
      if (this.boot.running) android?.syncReady()
      else android?.syncStopped()
    } catch (e) {
      this.error = String(e)
    }
  }

  /// How this copy gets new versions; null when that is not its business.
  get updateMode() {
    return android?.fromStore() ? null : (this.boot?.updates ?? null)
  }

  /// Now and once a day. Called for the main window only, so that the tray
  /// popover does not ask a second time.
  watchForUpdates() {
    this.lookForUpdate()
    setInterval(() => this.lookForUpdate(), DAY)
  }

  setCheckUpdates(on: boolean) {
    this.checkUpdates = on
    localStorage.setItem('checkUpdates', on ? 'on' : 'off')
    if (on) this.lookForUpdate()
    else this.update = null
  }

  async lookForUpdate() {
    if (!this.checkUpdates || !this.updateMode) return
    try {
      this.update = android
        ? await this.#latestOnGitHub()
        : await invoke<string | null>('check_update')
    } catch (e) {
      // No internet is normal for an app that needs none. Tomorrow, then.
      console.info('could not check for updates:', e)
    }
  }

  async #latestOnGitHub(): Promise<string | null> {
    const response = await fetch(`https://api.github.com/repos/${RELEASES}`)
    if (!response.ok) return null
    const { tag_name } = (await response.json()) as { tag_name?: string }
    const version = /^v(\d+\.\d+\.\d+)$/.exec(tag_name ?? '')?.[1]
    return version && isNewer(version, this.boot?.version ?? '') ? version : null
  }

  async installUpdate() {
    if (this.updateMode === 'link') return this.openLink(`https://github.com/${RELEASES}`)
    this.updating = true
    await this.run('install_update')
    // Still here: it failed, and the error is on screen.
    this.updating = false
  }

  /// The name to show for the device a clip came from. History keeps only
  /// the id, so a device removed since then has no name left to show.
  deviceName(deviceId: string): string {
    return this.app?.devices.find((d) => d.id === deviceId)?.name ?? t.removedDevice
  }

  async refresh() {
    try {
      this.app = await invoke<AppState>('state', { filter: this.filter })
      // The snapshot is authoritative: a window reload loses the event history,
      // but the node still has requests outstanding and must still be answered.
      this.pending = this.app.pendingRequests
      this.outgoing = this.app.outgoingRequests
      this.error = null
    } catch (e) {
      this.error = String(e)
    }
  }

  async setFilter(filter: Filter) {
    this.filter = filter
    await this.refresh()
  }

  #handle(event: SyncEvent) {
    switch (event.type) {
      case 'peerOnline':
      case 'peerOffline':
      case 'devicesChanged':
        this.refresh()
        break

      case 'awaitingApproval':
        this.notJoined = null
        this.outgoing = [
          ...this.outgoing.filter((o) => o.publicKey !== event.publicKey),
          {
            publicKey: event.publicKey,
            deviceId: event.deviceId,
            name: event.name,
            fingerprint: event.fingerprint,
            confirmed: false,
            joining: event.joining,
          },
        ]
        break

      case 'pairingRequested':
        // Keyed on the public key, not the name or address: a retry from the
        // same device must replace its dialog, never stack a second one.
        this.pending = [
          ...this.pending.filter((p) => p.publicKey !== event.publicKey),
          { ...event },
        ]
        break

      case 'pairingResolved': {
        const ours = this.outgoing.find((o) => o.deviceId === event.deviceId)
        const asked = this.joining || ours?.joining
        this.pending = this.pending.filter((p) => p.deviceId !== event.deviceId)
        this.outgoing = this.outgoing.filter((o) => o.deviceId !== event.deviceId)
        if (event.outcome === 'approved') {
          this.joining = false
          this.notJoined = null
          this.flash(t.deviceApproved)
        } else if (asked) {
          // Shown as a card with a way to ask again, not as a passing toast. A
          // device that merely vanished is being asked again already.
          if (event.outcome === 'expired' || event.outcome === 'denied')
            this.notJoined = event.outcome
        } else if (event.outcome === 'expired') {
          this.flash(t.requestExpired)
        } else if (event.outcome !== 'answered') {
          this.flash(t.deviceDenied)
        }
        this.refresh()
        break
      }

      case 'clipReceived':
        this.flash(t.receivedFrom(event.clip.from ? this.deviceName(event.clip.from) : null))
        this.refresh()
        break

      case 'clipSent':
        if (event.peers > 0) this.flash(t.sentTo(event.peers))
        this.refresh()
        break

      case 'clipSkipped':
        this.flash(t.notSynced(t.skipReasons[event.reason] ?? event.reason))
        this.refresh()
        break

      case 'historyCleared':
        this.flash(event.by ? t.historyClearedElsewhere : t.historyCleared)
        this.refresh()
        break

      case 'left':
        this.pending = []
        this.outgoing = []
        this.notJoined = null
        this.app = null
        this.refreshBoot()
        break

      case 'problem':
        this.error = event.message
        break
    }
  }

  #noticeTimer: ReturnType<typeof setTimeout> | undefined
  flash(message: string) {
    this.notice = message
    clearTimeout(this.#noticeTimer)
    this.#noticeTimer = setTimeout(() => (this.notice = null), 2500)
  }

  // ---- commands ----

  async run<T>(command: string, args?: Record<string, unknown>): Promise<T | undefined> {
    try {
      const result = await invoke<T>(command, args)
      this.error = null
      return result
    } catch (e) {
      this.error = String(e)
      return undefined
    }
  }

  suggestCode = () => this.run<string>('suggest_code')

  /// `existing`: joining a group other devices already use, so stay on the
  /// onboarding screen until one of them approves this device.
  async joinGroup(code: string, existing = false) {
    // Set before the node reports running: for one render in between, the
    // app would show home and unmount onboarding, losing its step.
    this.joining = existing
    this.onboarded = true
    await this.run('join_group', { code, joining: existing })
    await this.refreshBoot()
    if (this.boot?.running) await this.refresh()
    else this.joining = false
  }

  /// Leave the group, for a wrong code or another group. The `left` event
  /// then brings back the first screen.
  leaveGroup = () => this.run('leave_group')

  /// Both answer either kind of request: one made to us, or one of ours. The
  /// refresh takes an answered dialog down and marks an answered card.
  async approve(request: PendingRequest | OutgoingRequest) {
    const incoming = this.pending.some((p) => p.publicKey === request.publicKey)
    await this.run('approve', { publicKey: request.publicKey })
    if (this.error) return
    if (incoming) this.flash(t.confirmOnOther(request.name))
    await this.refresh()
  }

  async deny(request: PendingRequest | OutgoingRequest) {
    await this.run('deny', { publicKey: request.publicKey })
    if (!this.error) await this.refresh()
  }

  async askAgain() {
    this.notJoined = null
    await this.run('ask_again')
  }

  async setPaused(paused: boolean) {
    await this.run('set_paused', { paused })
    await this.refresh()
  }

  async setDeviceSync(deviceId: string, on: boolean) {
    await this.run('set_device_sync', { deviceId, on })
    await this.refresh()
  }

  async renameDevice(deviceId: string, name: string) {
    await this.run('rename_device', { deviceId, name })
    await this.refresh()
  }

  async removeDevice(deviceId: string) {
    await this.run('remove_device', { deviceId })
    await this.refresh()
  }

  /// Phones only: read the clipboard (allowed while Copycat is in front) and
  /// send it. The result arrives as a `clipSent` event like any copy.
  async sendClipboard() {
    const concealed = android?.clipConcealed() ?? false
    const sent = await this.run<boolean>('send_clipboard', { concealed })
    if (sent === false) this.flash(t.nothingNewOnClipboard)
  }

  /// Android: send text handed over by another app, then hand the screen back
  /// to it. A cold start is still discovering peers, and a clip reaches only
  /// those already connected, so wait briefly for one to come online.
  async sendShared() {
    if (!android || !this.boot?.running) return
    const text = android.takeShared()
    if (text == null) return

    const online = () => this.app?.devices.filter((d) => d.online && d.syncOn).length ?? 0
    // Limitation: waits 5 s for a peer; a slower cold start keeps the clip in history only.
    for (let i = 0; i < 20 && online() === 0; i++) {
      await new Promise((resolve) => setTimeout(resolve, 250))
    }
    const sent = await this.run<boolean>('send_clipboard', { text })
    android.done(
      sent === undefined
        ? t.couldNotSend
        : sent === false
          ? t.nothingNewToSend
          : online() > 0
            ? t.sentTo(online())
            : t.noDeviceInReach,
    )
  }

  async copyClip(clipId: string) {
    await this.run('copy_clip', { clipId })
    this.flash(t.copied)
  }

  /// Hand a link to the OS browser. The Rust side rejects any non-http(s)
  /// scheme, because this URL came off a clipboard a peer may control.
  async openLink(url: string) {
    await this.run('open_link', { url })
  }

  async setRetention(retention: Retention) {
    await this.run('set_retention', { retention })
    await this.refresh()
  }

  async setSkipSensitive(skip: boolean) {
    await this.run('set_skip_sensitive', { skip })
    await this.refresh()
  }

  async clearHistory() {
    await this.run('clear_history')
    await this.refresh()
  }

  async clearHistoryEverywhere() {
    await this.run('clear_history_everywhere')
    await this.refresh()
  }

  async setExcludedApps(apps: string[]) {
    await this.run('set_excluded_apps', { apps })
    await this.refresh()
  }
}

export const copycat = new Copycat()

/// Badge text, matching the design's WIN / MAC / LNX / iOS / AND.
export function badge(platform: Platform): string {
  return { windows: 'WIN', macOs: 'MAC', linux: 'LNX', ios: 'iOS', android: 'AND' }[platform]
}

export function tag(kind: ClipKind): string {
  return t.tags[kind]
}

/// "12s ago", "3m ago" (Turkish "12 sn önce") — the relative times the history rows use.
export function age(ts: number): string {
  const seconds = Math.max(0, Math.floor((Date.now() - ts) / 1000))
  if (seconds < 60) return t.secondsAgo(seconds)
  const minutes = Math.floor(seconds / 60)
  if (minutes < 60) return t.minutesAgo(minutes)
  const hours = Math.floor(minutes / 60)
  if (hours < 24) return t.hoursAgo(hours)
  return t.daysAgo(Math.floor(hours / 24))
}

/// The status line under each device name.
export function deviceStatus(device: Device, pausedAll: boolean): string {
  if (pausedAll) return t.paused
  if (!device.syncOn) return t.syncOff
  if (!device.online) return t.offlineSeen(age(device.lastSeen))
  return t.onlineSynced(age(device.lastSeen))
}
