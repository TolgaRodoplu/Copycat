<script lang="ts">
  // Leaving is undone only by being approved again, so ask first.
  import { copycat } from './copycat.svelte'
  import { t } from './i18n'

  let dialog = $state<HTMLDivElement | null>(null)
  let busy = $state(false)

  $effect(() => dialog?.focus())

  function close() {
    if (!busy) copycat.confirmLeave = false
  }

  // Takes a few seconds when a device is out of reach and cannot be told.
  async function leave() {
    busy = true
    await copycat.leaveGroup()
    copycat.confirmLeave = false
  }
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && close()} />

<div class="scrim">
  <div
    class="dialog panel"
    role="dialog"
    aria-modal="true"
    aria-labelledby="leave-title"
    tabindex="-1"
    bind:this={dialog}
  >
    <h2 id="leave-title">{t.leaveTitle}</h2>
    <p class="lead">{t.leaveLead}</p>
    <div class="actions">
      <button class="btn" onclick={close} disabled={busy}>{t.cancel}</button>
      <button class="btn btn-danger" onclick={leave} disabled={busy}>{t.leave}</button>
    </div>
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
    gap: 12px;
  }
  h2 {
    font-size: 18px;
    font-weight: 800;
    margin: 0;
    letter-spacing: -0.01em;
  }
  .lead {
    font-size: 14px;
    line-height: 1.5;
    color: var(--muted);
    margin: 0;
  }
  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    margin-top: 4px;
  }
  .btn {
    height: 44px;
  }
</style>
