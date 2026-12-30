<script lang="ts">
  // "Not mocked but required": device detail with rename (inline edit), remove
  // (confirm first; the device must ask for approval again) and a per-device
  // sync toggle.
  import PlatformBadge from './PlatformBadge.svelte'
  import Toggle from './Toggle.svelte'
  import { badge, age, deviceStatus, type Device } from './copycat.svelte'
  import { t } from './i18n'

  let dialog = $state<HTMLDivElement | null>(null)

  // Focus the dialog when it opens, so the keyboard lands somewhere useful and
  // Escape works without clicking first.
  $effect(() => dialog?.focus())

  let {
    device,
    onclose,
    onrename,
    onremove,
    ontoggle,
  }: {
    device: Device
    onclose: () => void
    onrename: (name: string) => void
    onremove: () => void
    ontoggle: (on: boolean) => void
  } = $props()

  let editing = $state(false)
  // Empty until Rename is pressed, which seeds it from the current device.
  // Initialising from `device.name` here would capture only the first device
  // the dialog ever showed.
  let draft = $state('')
  let confirming = $state(false)

  function commit() {
    const name = draft.trim()
    // An empty name would leave an unidentifiable row, so fall back silently.
    if (name && name !== device.name) onrename(name)
    editing = false
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      if (confirming) confirming = false
      else if (editing) editing = false
      else onclose()
    }
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim">
  <!-- A div, not a section: a section is non-interactive and cannot carry
       role="dialog". tabindex makes it focusable so opening the dialog moves
       focus into it rather than leaving it behind on the page. -->
  <div
    class="dialog panel"
    role="dialog"
    aria-modal="true"
    aria-labelledby="device-title"
    tabindex="-1"
    bind:this={dialog}
  >
    <header>
      <PlatformBadge platform={device.platform} size={48} dot={device.online ? 'ok' : 'faint'} />
      <div class="head-text">
        {#if editing}
          <!-- svelte-ignore a11y_autofocus -->
          <input
            class="rename well"
            bind:value={draft}
            autofocus
            onblur={commit}
            onkeydown={(e) => e.key === 'Enter' && commit()}
            aria-label={t.deviceName}
          />
        {:else}
          <h2 id="device-title" class="ellipsis">{device.name}</h2>
        {/if}
        <p class="meta">
          {badge(device.platform)} · {device.ip ?? t.addressUnknown}
        </p>
      </div>
      {#if !editing}
        <button class="link" onclick={() => { draft = device.name; editing = true }}>
          {t.rename}
        </button>
      {/if}
    </header>

    <div class="rows">
      <div class="row">
        <span class="row-label">{t.status}</span>
        <span class="meta">{deviceStatus(device, false)}</span>
      </div>
      <div class="row">
        <span class="row-label">{t.lastSeen}</span>
        <span class="meta">{age(device.lastSeen)}</span>
      </div>
      <div class="row">
        <span class="row-label">{t.key}</span>
        <!-- The pinned key. Shown so a suspicious user can compare it against
             the fingerprint on the other device's Settings screen. -->
        <span class="meta mono key">{device.publicKey.slice(0, 16)}…</span>
      </div>
      <div class="row">
        <span class="row-label">{t.syncWithThisDevice}</span>
        <Toggle checked={device.syncOn} label={t.syncWith(device.name)} onchange={ontoggle} />
      </div>
    </div>

    {#if confirming}
      <div class="confirm well">
        <p class="confirm-text">
          {t.removeConfirm(device.name)}
        </p>
        <div class="confirm-actions">
          <button class="btn btn-small" onclick={() => (confirming = false)}>{t.keep}</button>
          <button class="btn btn-small btn-danger" onclick={onremove}>{t.remove}</button>
        </div>
      </div>
    {/if}

    <footer>
      <button class="btn btn-danger" onclick={() => (confirming = true)} disabled={confirming}>
        {t.removeDevice}
      </button>
      <button class="btn btn-accent" onclick={onclose}>{t.done}</button>
    </footer>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    background: rgba(20, 25, 40, 0.28);
    z-index: 10;
  }
  .dialog {
    width: 440px;
    max-width: calc(100vw - 32px);
    border-radius: var(--r-window);
    padding: 26px;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 14px;
  }
  .head-text {
    flex: 1;
    min-width: 0;
  }
  h2 {
    font-size: 18px;
    font-weight: 800;
    margin: 0;
    letter-spacing: -0.01em;
  }
  .rename {
    width: 100%;
    height: 34px;
    border-radius: var(--r-small);
    padding: 0 10px;
    font-size: 16px;
    font-weight: 700;
  }
  .head-text .meta {
    margin: 2px 0 0;
  }

  .rows {
    display: flex;
    flex-direction: column;
  }
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 0;
    border-bottom: 1px solid var(--divider);
    min-height: 44px;
  }
  .row:last-child {
    border-bottom: none;
  }
  .row-label {
    font-size: 14px;
    font-weight: 600;
  }
  .key {
    font-size: 11px;
  }

  .confirm {
    border-radius: var(--r-control);
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .confirm-text {
    font-size: 13px;
    margin: 0;
  }
  .confirm-actions {
    display: flex;
    gap: 8px;
  }

  footer {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
  }
  footer .btn {
    height: 44px;
  }
</style>
