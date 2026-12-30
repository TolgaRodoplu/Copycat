<script lang="ts">
  // Desktop main window. 980x640, two columns 310px | 1fr with a 1px divider.
  import DeviceRow from './DeviceRow.svelte'
  import HistoryRow from './HistoryRow.svelte'
  import PlatformBadge from './PlatformBadge.svelte'
  import Toggle from './Toggle.svelte'
  import Chip from './Chip.svelte'
  import CopyButton from './CopyButton.svelte'
  import { copycat, tag, age, type Clip, type Filter } from './copycat.svelte'
  import Mark from './Mark.svelte'
  import { t } from './i18n'

  let { onchangecode, onopendevice, onopensettings }: {
    onchangecode: () => void
    onopendevice: (deviceId: string) => void
    onopensettings: () => void
  } = $props()

  const filters: { id: Filter; label: string }[] = [
    { id: 'all', label: t.filterAll },
    { id: 'text', label: t.filterText },
    { id: 'links', label: t.filterLinks },
  ]

  let search = $state('')

  const app = $derived(copycat.app)
  const digits = $derived((app?.groupCode ?? '····').split(''))
  const onlineCount = $derived(app?.devices.filter((d) => d.online).length ?? 0)

  /** Name a clip's origin, resolving a device id to its name. */
  function origin(clip: Clip): string {
    if (!clip.from) return t.thisDevice
    return copycat.deviceName(clip.from)
  }

  // Search runs over the history already loaded (the newest 200), not the whole
  // database. Enough for "find that thing I just copied"; a SQL-side search is
  // the upgrade if history ever outgrows the page.
  const visible = $derived.by(() => {
    const rows = app?.history ?? []
    const needle = search.trim().toLowerCase()
    return needle ? rows.filter((c) => c.preview.toLowerCase().includes(needle)) : rows
  })

  // The newest clip worth featuring. A concealed clip has no content to show.
  const latest = $derived(visible.find((c) => !c.sensitive))
  const rest = $derived(latest ? visible.filter((c) => c.id !== latest.id) : visible)

  const retentionLabel = $derived(t.retention[app?.retention ?? 'days7'])
</script>

<div class="window panel">
  <!-- LEFT: identity, the master switch, and the device list -->
  <aside>
    <!-- The mock's three dots stand in for macOS traffic lights. On Windows the
         native title bar provides the controls, so only the wordmark remains. -->
    <div class="titlebar">
      <span class="wordmark"><Mark size={20} />Copycat</span>
      <!-- The tray popover's footer opens settings. The main
           window needs its own way in, or the screen is unreachable for anyone
           who never opens the tray. -->
      <button class="link settings-link" onclick={onopensettings}>{t.settings}</button>
    </div>

    <section class="card device-card">
      <div class="identity">
        <div class="identity-text">
          <div class="eyebrow">{t.thisDeviceTitle}</div>
          <div class="device-name ellipsis">{app?.thisDevice.name}</div>
          <div class="meta ellipsis">
            {app?.thisDevice.ip ?? t.localNetwork}
          </div>
        </div>
        {#if app}
          <PlatformBadge platform={app.thisDevice.platform} size={38} />
        {/if}
      </div>

      <div class="code">
        <div class="code-head">
          <span class="eyebrow">{t.groupCode}</span>
          <button class="link" onclick={onchangecode}>{t.change}</button>
        </div>
        <div class="digits">
          {#each digits as digit}
            <span class="digit well mono">{digit}</span>
          {/each}
        </div>
      </div>
    </section>

    <div class="pause">
      <div class="pause-text">
        <div class="pause-title">{t.pauseAll}</div>
        <div class="meta">{t.pauseAllSub}</div>
      </div>
      <Toggle
        checked={app?.pausedAll ?? false}
        label={t.pauseAll}
        onchange={(on) => copycat.setPaused(on)}
      />
    </div>

    <div class="section-head">
      <span class="eyebrow">{t.devices}</span>
      <span class="meta">{t.online(onlineCount)}</span>
    </div>

    <div class="devices scroll">
      {#if !app?.devices.length}
        <!-- "Alone in the group": show the code large with the instruction. -->
        <p class="empty meta">
          {t.aloneInGroup}
        </p>
      {:else}
        {#each app.devices as device (device.id)}
          <DeviceRow
            {device}
            pausedAll={app.pausedAll}
            ontoggle={(on) => copycat.setDeviceSync(device.id, on)}
            onopen={() => onopendevice(device.id)}
          />
        {/each}
      {/if}
    </div>
  </aside>

  <!-- RIGHT: search, the latest clip, and history -->
  <main>
    <div class="searchbar">
      <input
        class="search well"
        bind:value={search}
        placeholder={t.searchHistory}
        aria-label={t.searchHistory}
      />
      <div class="security card">
        <span class="dot"></span>
        {t.encryptedLocal}
      </div>
    </div>

    <div class="chips">
      {#each filters as f}
        <Chip active={copycat.filter === f.id} onclick={() => copycat.setFilter(f.id)}>
          {f.label}
        </Chip>
      {/each}
    </div>

    {#if latest}
      <section class="card latest">
        <div class="latest-head">
          <span class="type-tag mono">{tag(latest.kind)}</span>
          <span class="meta">{t.latestFrom(origin(latest), age(latest.ts))}</span>
        </div>
        <div class="latest-content ellipsis">{latest.preview}</div>
        <div class="latest-actions">
          {#if latest.kind === 'link'}
            <!-- Opened by the OS, not in the webview: a clipboard link is
                 untrusted content and must not run in our origin. -->
            <button class="btn" onclick={() => copycat.openLink(latest.preview)}>{t.open}</button>
          {/if}
          <CopyButton accent onclick={() => copycat.copyClip(latest.id)} />
        </div>
      </section>
    {/if}

    <div class="section-head">
      <span class="eyebrow">{t.history}</span>
      <span class="meta">{retentionLabel}</span>
    </div>

    <div class="history scroll">
      {#if !visible.length}
        <p class="empty meta">
          {search
            ? t.noMatch(search)
            : t.emptyHistory}
        </p>
      {:else}
        {#each rest as clip (clip.id)}
          <HistoryRow
            {clip}
            deviceName={origin(clip)}
            oncopy={() => copycat.copyClip(clip.id)}
          />
        {/each}
      {/if}
    </div>
  </main>
</div>

<style>
  /* The panel fills the window, opaque and the same base colour as the body,
     so the desktop never shows through. */
  .window {
    position: fixed;
    inset: 0;
    display: grid;
    grid-template-columns: 310px minmax(0, 1fr);
    overflow: hidden;
  }

  aside {
    padding: 22px;
    display: flex;
    flex-direction: column;
    gap: 18px;
    border-right: 1px solid var(--divider);
    min-height: 0;
  }

  .titlebar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    height: 20px;
  }
  .settings-link {
    flex: none;
  }
  .wordmark {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 15px;
    font-weight: 800;
    letter-spacing: -0.01em;
  }

  .device-card {
    padding: 16px;
    border-radius: var(--r-card);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .identity {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
  }
  .identity-text {
    min-width: 0;
  }
  .device-name {
    font-size: 16px;
    font-weight: 700;
    margin-top: 5px;
  }
  .identity-text .meta {
    margin-top: 2px;
  }

  .code {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .code-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }
  .digits {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 8px;
  }
  .digit {
    height: 46px;
    border-radius: var(--r-control);
    display: grid;
    place-items: center;
    font-size: 22px;
    font-weight: 600;
  }

  .pause {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 0 4px;
  }
  .pause-text {
    flex: 1;
    min-width: 0;
  }
  .pause-title {
    font-size: 14px;
    font-weight: 600;
  }
  .pause .meta {
    margin-top: 2px;
  }

  .section-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }

  .devices {
    flex: 1;
    min-height: 0;
    margin: 0 -4px;
    padding: 0 4px;
  }

  main {
    padding: 22px 26px;
    display: flex;
    flex-direction: column;
    gap: 16px;
    min-height: 0;
  }

  .searchbar {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .search {
    flex: 1;
    min-width: 0;
    height: 40px;
    border-radius: var(--r-control);
    padding: 0 14px;
    font-size: 14px;
  }
  .security {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 40px;
    padding: 0 14px;
    border-radius: var(--r-control);
    font-size: 12px;
    font-weight: 600;
    white-space: nowrap;
  }
  .security .dot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background: var(--ok);
  }

  .chips {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .latest {
    padding: 18px 20px;
    border-radius: var(--r-card);
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .latest-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .type-tag {
    background: var(--accent-soft);
    color: var(--accent-ink-soft);
    border-radius: 6px;
    padding: 3px 7px;
    font-size: 10px;
    font-weight: 600;
  }
  .latest-content {
    font-size: 20px;
    font-weight: 700;
  }
  .latest-actions {
    display: flex;
    gap: 10px;
  }
  .latest-actions :global(.btn) {
    flex: 1;
  }

  .history {
    flex: 1;
    min-height: 0;
  }

  .empty {
    padding: 14px 6px;
    margin: 0;
  }
</style>
