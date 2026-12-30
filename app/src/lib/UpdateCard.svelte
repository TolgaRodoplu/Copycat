<script lang="ts">
  // Two reasons to update: a device in the group has a version this one cannot
  // connect to, which comes first because syncing is broken until then, or
  // there is simply a newer release.
  import { copycat, isPhone } from './copycat.svelte'
  import { t } from './i18n'

  const other = $derived(
    copycat.app?.incompatible.find((o) => !copycat.dismissed.includes(o.deviceId)),
  )
  const release = $derived(
    copycat.update && !copycat.dismissed.includes(copycat.update) ? copycat.update : null,
  )
  // Updating here helps unless the other device is the one that is behind.
  const canUpdate = $derived(!!copycat.update && !(other && !other.newer))
  const canInstall = $derived(copycat.updateMode === 'install')

  function later() {
    const key = other?.deviceId ?? release
    if (key) copycat.dismissed.push(key)
  }
</script>

{#if other || release}
  <section class="update card" class:phone={isPhone} role="status">
    {#if other}
      <span class="title">{other.newer ? t.updateHere : t.updateThere(other.name)}</span>
      <p class="lead">{other.newer ? t.updateHereLead(other.name) : t.updateThereLead}</p>
    {:else if release}
      <span class="title">{t.updateReady(release)}</span>
      <p class="lead">{canInstall ? t.updateInstallLead : t.updateLinkLead}</p>
    {/if}
    <div class="actions">
      <button class="btn" onclick={later} disabled={copycat.updating}>{t.later}</button>
      {#if canUpdate}
        <button
          class="btn btn-accent"
          onclick={() => copycat.installUpdate()}
          disabled={copycat.updating}
        >
          {copycat.updating ? t.updating : canInstall ? t.updateNow : t.openDownload}
        </button>
      {/if}
    </div>
  </section>
{/if}

<style>
  .update {
    position: fixed;
    right: 18px;
    bottom: 18px;
    width: 360px;
    max-width: calc(100vw - 36px);
    padding: 18px;
    border-radius: 20px;
    z-index: 9;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  /* Phones: above the tab bar, full width. */
  .update.phone {
    left: 18px;
    right: 18px;
    width: auto;
    bottom: 110px;
  }
  .title {
    font-size: 15px;
    font-weight: 700;
  }
  .lead {
    font-size: 13px;
    line-height: 1.5;
    color: var(--muted);
    margin: 0;
  }
  .actions {
    display: flex;
    gap: 10px;
  }
  .btn {
    flex: 1;
    height: 44px;
  }
</style>
