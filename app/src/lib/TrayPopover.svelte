<script lang="ts">
  // Tray / menu-bar popover. 340 wide, radius 22, padding 18,
  // gap 16. Everything here is one click: the latest card copies, a recent row
  // copies, a device chip toggles that device.
  import { invoke } from '@tauri-apps/api/core'
  import { emitTo } from '@tauri-apps/api/event'
  import Toggle from './Toggle.svelte'
  import { copycat, tag, age, badge, type Clip } from './copycat.svelte'
  import Mark from './Mark.svelte'
  import { t } from './i18n'

  const app = $derived(copycat.app)
  const online = $derived(app?.devices.filter((d) => d.online) ?? [])

  const status = $derived(
    app?.pausedAll
      ? t.pausedHere
      : online.length
        ? t.syncedWith(online.length)
        : t.noDevicesOnline,
  )

  const visible = $derived((app?.history ?? []).filter((c) => !c.sensitive))
  const latest = $derived(visible[0])
  // Three rows.
  const recent = $derived(visible.slice(1, 4))

  function origin(clip: Clip): string {
    if (!clip.from) return t.thisDevice
    return copycat.deviceName(clip.from)
  }

  /** Copy, confirm, then get out of the way — the popover's whole purpose. */
  async function copyAndClose(clipId: string) {
    await copycat.copyClip(clipId)
    setTimeout(() => invoke('hide_popover').catch(() => {}), 600)
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') invoke('hide_popover').catch(() => {})
  }
</script>

<svelte:window {onkeydown} />

<div class="popover panel">
  <header>
    <div class="head-text">
      <div class="wordmark"><Mark size={18} />Copycat</div>
      <div class="status">
        <span class="dot" class:ok={!app?.pausedAll && online.length > 0}></span>
        <span class="meta">{status}</span>
      </div>
    </div>
    <div class="pause">
      <span class="pause-label">{t.pause}</span>
      <Toggle
        checked={app?.pausedAll ?? false}
        label={t.pauseAll}
        onchange={(on) => copycat.setPaused(on)}
      />
    </div>
  </header>

  {#if latest}
    <!-- "Clicking anywhere on the card copies." -->
    <button class="latest card" onclick={() => copyAndClose(latest.id)}>
      <span class="meta">{t.fromOriginTitle(origin(latest), age(latest.ts))}</span>
      <span class="latest-content ellipsis">{latest.preview}</span>
      <span class="hint">{t.clickToCopy}</span>
    </button>
  {:else}
    <div class="latest card empty">
      <span class="meta">{t.nothingCopied}</span>
      <span class="hint-muted">{t.copySomething}</span>
    </div>
  {/if}

  {#if recent.length}
    <section class="recent">
      <div class="eyebrow">{t.recent}</div>
      {#each recent as clip (clip.id)}
        <button class="recent-row" onclick={() => copyAndClose(clip.id)}>
          <span class="type mono">{tag(clip.kind)}</span>
          <span class="preview ellipsis">{clip.preview}</span>
          <span class="meta">{age(clip.ts)}</span>
        </button>
      {/each}
    </section>
  {/if}

  {#if app?.devices.length}
    <div class="device-chips">
      {#each app.devices as device (device.id)}
        <!-- "Clicking a chip toggles that device." -->
        <button
          class="device-chip well"
          onclick={() => copycat.setDeviceSync(device.id, !device.syncOn)}
          aria-pressed={device.syncOn}
          title={t.chipTitle(device.name, device.syncOn)}
        >
          <span
            class="dot"
            class:ok={device.online && device.syncOn && !app.pausedAll}
          ></span>
          <span class="chip-name ellipsis">{device.name}</span>
          <span class="chip-plat mono">{badge(device.platform)}</span>
        </button>
      {/each}
    </div>
  {/if}

  <footer>
    <button
      class="btn"
      onclick={async () => {
        await emitTo('main', 'copycat://open-settings', {})
        await invoke('show_main')
      }}
    >
      {t.settings}
    </button>
    <button class="btn btn-accent" onclick={() => invoke('show_main')}>{t.openCopycat}</button>
  </footer>
</div>

<style>
  .popover {
    /* The window is transparent and undecorated, so the radius is ours. */
    border-radius: 22px;
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    height: 100vh;
    overflow: hidden;
  }

  header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }
  .head-text {
    min-width: 0;
  }
  .wordmark {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 15px;
    font-weight: 800;
    letter-spacing: -0.01em;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-top: 3px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background: var(--faint);
    flex: none;
  }
  .dot.ok {
    background: var(--ok);
  }
  .pause {
    display: flex;
    align-items: center;
    gap: 8px;
    flex: none;
  }
  .pause-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }

  .latest {
    border-radius: var(--r-card);
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    text-align: left;
    width: 100%;
  }
  .latest-content {
    font-size: 15px;
    font-weight: 700;
  }
  .hint {
    font-size: 12px;
    font-weight: 600;
    color: var(--accent-text);
  }
  .hint-muted {
    font-size: 12px;
    color: var(--faint);
  }
  .latest.empty {
    cursor: default;
  }

  .recent {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-height: 0;
  }
  .recent-row {
    display: grid;
    grid-template-columns: 36px minmax(0, 1fr) auto;
    gap: 8px;
    align-items: center;
    padding: 7px 2px;
    text-align: left;
    border-radius: 8px;
  }
  .recent-row:hover {
    background: var(--card-bg);
    box-shadow: var(--btn-shadow);
  }
  .type {
    font-size: 9px;
    font-weight: 600;
    color: var(--muted);
  }
  .preview {
    font-size: 13px;
    font-weight: 600;
  }

  .device-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .device-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    max-width: 100%;
    padding: 6px 10px;
    border-radius: var(--r-pill);
    font-size: 12px;
    font-weight: 600;
  }
  .chip-name {
    max-width: 110px;
  }
  .chip-plat {
    font-size: 9px;
    color: var(--faint);
  }

  footer {
    margin-top: auto;
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
</style>
