<script lang="ts">
  // Phone home screen, plus its Devices and Settings tabs.
  // Header with the code pill, the latest clip, "Send my clipboard", recent
  // rows, and the tab bar in a well.
  import DeviceRow from './DeviceRow.svelte'
  import HistoryRow from './HistoryRow.svelte'
  import Settings from './Settings.svelte'
  import { copycat, tag, age, type Clip } from './copycat.svelte'
  import Mark from './Mark.svelte'
  import { t } from './i18n'

  let { onopendevice }: { onopendevice: (id: string) => void } = $props()

  type Tab = 'clips' | 'devices' | 'settings'
  let tab = $state<Tab>('clips')
  let copied = $state(false)


  const app = $derived(copycat.app)
  const synced = $derived(app?.devices.filter((d) => d.online && d.syncOn).length ?? 0)
  const status = $derived(
    app?.pausedAll
      ? t.paused
      : synced > 0
        ? t.syncedWith(synced)
        : t.lookingForDevices,
  )

  function origin(clip: Clip): string {
    if (!clip.from) return t.thisPhone
    return copycat.deviceName(clip.from)
  }

  // Same rule as the desktop: feature the newest clip that has content to copy.
  const latest = $derived(app?.history.find((c) => !c.sensitive))
  const rest = $derived((app?.history ?? []).filter((c) => c.id !== latest?.id))

  // "After tapping, it reads 'Copied, paste anywhere'" — until the next clip.
  $effect(() => {
    void latest?.id
    copied = false
  })

  async function copyLatest() {
    if (!latest) return
    await copycat.copyClip(latest.id)
    copied = true
    navigator.vibrate?.(10)
  }
</script>

<div class="phone">
  {#if tab === 'clips'}
    <header>
      <div>
        <h1><Mark size={28} />Copycat</h1>
        <div class="meta">{status}</div>
      </div>
      <span class="code well mono">{app?.groupCode ?? '····'}</span>
    </header>

    <main>
      {#if latest}
        <button class="latest card" onclick={copyLatest}>
          <span class="meta">
            <span class="tag mono">{tag(latest.kind)}</span>
            {t.fromOrigin(origin(latest), age(latest.ts))}
          </span>
          <span class="content">{latest.preview}</span>
          <span class="action">{copied ? t.copiedPasteAnywhere : t.tapToCopy}</span>
        </button>
      {:else}
        <div class="latest card empty">
          <span class="meta">{t.nothingYet}</span>
        </div>
      {/if}

      <button class="btn btn-accent send" onclick={() => copycat.sendClipboard()}>
        {t.sendMyClipboard}
      </button>

      {#if rest.length > 0}
        <div class="eyebrow">{t.recent}</div>
        <div class="recent">
          {#each rest as clip (clip.id)}
            <HistoryRow
              {clip}
              deviceName={origin(clip)}
              oncopy={() => copycat.copyClip(clip.id)}
            />
          {/each}
        </div>
      {/if}
    </main>
  {:else if tab === 'devices'}
    <header>
      <div>
        <h1>{t.devices}</h1>
        <div class="meta">{status}</div>
      </div>
    </header>
    <main>
      {#each app?.devices ?? [] as device (device.id)}
        <DeviceRow
          {device}
          pausedAll={app?.pausedAll ?? false}
          ontoggle={(on) => copycat.setDeviceSync(device.id, on)}
          onopen={() => onopendevice(device.id)}
        />
      {:else}
        <p class="meta">{t.noDevicesYet(app?.groupCode ?? '····')}</p>
      {/each}
    </main>
  {:else}
    <Settings onclose={() => (tab = 'clips')} />
  {/if}

  {#if copycat.notice || copycat.error}
    <div class="toast card" class:bad={!!copycat.error}>{copycat.error ?? copycat.notice}</div>
  {/if}

  <nav class="tabs well">
    {#each [['clips', t.tabClips], ['devices', t.devices], ['settings', t.settings]] as [id, label]}
      <button class:card={tab === id} class:active={tab === id} onclick={() => (tab = id as Tab)}>
        {label}
      </button>
    {/each}
  </nav>
</div>

<style>
  /* Full screen, inside the system bars: edge-to-edge puts the page under
   * them, and the insets are what keeps the header and tabs clear. Android's
   * WebView reports no bottom inset, so 24px is the floor that clears the
   * gesture bar. */
  .phone {
    position: fixed;
    inset: 0;
    display: flex;
    flex-direction: column;
    padding: calc(env(safe-area-inset-top, 0px) + 16px) 20px
      calc(max(env(safe-area-inset-bottom, 0px), 24px) + 8px);
    gap: 16px;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h1 {
    display: flex;
    align-items: center;
    gap: 9px;
    margin: 0;
    font-size: 26px;
    font-weight: 800;
    letter-spacing: -0.02em;
  }
  .code {
    font-size: 16px;
    letter-spacing: 0.18em;
    padding: 8px 12px;
    border-radius: var(--r-control);
  }
  main {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .latest {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 20px;
    border-radius: var(--r-card-lg);
    text-align: left;
  }
  .tag {
    font-size: 10px;
    margin-right: 6px;
  }
  .content {
    font-size: 20px;
    font-weight: 700;
    overflow-wrap: anywhere;
    display: -webkit-box;
    -webkit-line-clamp: 4;
    line-clamp: 4;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .action {
    color: var(--accent-text);
    font-size: 13px;
    font-weight: 600;
  }
  .send {
    height: 54px;
    border-radius: var(--r-control-lg);
    font-size: 15px;
    flex-shrink: 0;
  }
  .recent {
    display: flex;
    flex-direction: column;
  }
  .tabs {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 6px;
    padding: 6px;
    border-radius: 20px;
  }
  .tabs button {
    height: 40px;
    border-radius: 14px;
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }
  .tabs .active {
    box-shadow: var(--btn-shadow);
    color: var(--text);
  }
  .toast {
    position: fixed;
    left: 20px;
    right: 20px;
    bottom: calc(max(env(safe-area-inset-bottom, 0px), 24px) + 72px);
    padding: 12px 16px;
    border-radius: var(--r-control);
    font-size: 13px;
  }
  .toast.bad {
    color: var(--danger);
  }
</style>
