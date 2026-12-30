<script lang="ts">
  // Privacy & sync settings. 760 wide, a two-column card grid with gap 18.
  import Toggle from './Toggle.svelte'
  import { copycat, isPhone, android, type Retention } from './copycat.svelte'
  import { t } from './i18n'
  import Rich from './Rich.svelte'

  let { onclose }: { onclose: () => void } = $props()

  const app = $derived(copycat.app)

  const retentions = (['day1', 'days7', 'days30', 'forever'] as Retention[]).map((id) => ({
    id,
    label: t.retentionShort[id],
  }))

  let adding = $state(false)
  let newApp = $state('')
  let confirmClearAll = $state(false)

  function addApp() {
    const name = newApp.trim()
    if (!name) return
    const apps = app?.excludedApps ?? []
    // Case-insensitive, because the process name's capitalisation varies and a
    // duplicate entry would be invisible in the chip row.
    if (!apps.some((a) => a.toLowerCase() === name.toLowerCase())) {
      copycat.setExcludedApps([...apps, name])
    }
    newApp = ''
    adding = false
  }

  function removeApp(name: string) {
    copycat.setExcludedApps((app?.excludedApps ?? []).filter((a) => a !== name))
  }

  function onkeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape') return
    if (adding) adding = false
    else if (confirmClearAll) confirmClearAll = false
    else onclose()
  }
</script>

<svelte:window {onkeydown} />

<div class="scrim">
  <div
    class="sheet panel"
    role="dialog"
    aria-modal="true"
    aria-labelledby="settings-title"
    tabindex="-1"
  >
    <header>
      <h1 id="settings-title">{t.privacyAndSync}</h1>
      <button class="btn" onclick={onclose}>{t.done}</button>
    </header>

    <div class="grid">
      <!-- 1 · End-to-end encrypted -->
      <section class="card">
        <div class="head">
          <span class="dot ok"></span>
          <h2>{t.e2e}</h2>
        </div>
        <p>{t.e2eLead}</p>
        <div class="key well mono">
          {copycat.boot?.keyFingerprint ?? '····'}
        </div>
      </section>

      <!-- 2 · Keep history for -->
      <section class="card">
        <h2>{t.keepHistoryFor}</h2>
        <div class="segments well" role="group" aria-label={t.keepHistoryFor}>
          {#each retentions as option}
            <button
              class="segment"
              class:active={app?.retention === option.id}
              aria-pressed={app?.retention === option.id}
              onclick={() => copycat.setRetention(option.id)}
            >
              {option.label}
            </button>
          {/each}
        </div>
        <div class="row-actions">
          <button class="btn btn-small" onclick={() => copycat.clearHistory()}>
            {t.clearThisDevice}
          </button>
          <button
            class="btn btn-small btn-danger"
            onclick={() => (confirmClearAll = true)}
            disabled={confirmClearAll}
          >
            {t.clearAllDevices}
          </button>
        </div>
        {#if confirmClearAll}
          <!-- Irreversible and reaches other people's machines, so it asks. -->
          <div class="confirm well">
            <p class="confirm-text">
              {t.clearAllConfirm}
            </p>
            <div class="row-actions">
              <button class="btn btn-small" onclick={() => (confirmClearAll = false)}>
                {t.cancel}
              </button>
              <button
                class="btn btn-small btn-danger"
                onclick={() => {
                  copycat.clearHistoryEverywhere()
                  confirmClearAll = false
                }}
              >
                {t.clearEverywhere}
              </button>
            </div>
          </div>
        {/if}
      </section>

      <!-- 3 · Skip passwords & sensitive copies -->
      <section class="card">
        <div class="head spread">
          <h2>{t.skipSensitive}</h2>
          <Toggle
            checked={app?.skipSensitive ?? true}
            label={t.skipSensitiveLabel}
            onchange={(on) => copycat.setSkipSensitive(on)}
          />
        </div>
        <p>
          {t.honorsConcealed}
          {#if !isPhone}{t.neverSyncFrom}{/if}
        </p>
        <!-- Desktop only: a phone has no clipboard watcher, so nothing knows
             which app copied, and the list would match nothing. -->
        {#if !isPhone}
        <div class="chips">
          {#each app?.excludedApps ?? [] as name (name)}
            <span class="app-chip well">
              {name}
              <button
                class="remove"
                onclick={() => removeApp(name)}
                aria-label={t.stopExcluding(name)}>×</button
              >
            </span>
          {/each}

          {#if adding}
            <!-- svelte-ignore a11y_autofocus -->
            <input
              class="add-input well"
              bind:value={newApp}
              autofocus
              placeholder={t.processName}
              aria-label={t.processNameLabel}
              onblur={addApp}
              onkeydown={(e) => e.key === 'Enter' && addApp()}
            />
          {:else}
            <button class="app-chip add" onclick={() => (adding = true)}>{t.addApp}</button>
          {/if}
        </div>
        <p class="note">{t.processNote}</p>
        {/if}
      </section>

      {#if copycat.updateMode}
        <section class="card">
          <div class="head spread">
            <h2>{t.updates}</h2>
            <Toggle
              checked={copycat.checkUpdates}
              label={t.updates}
              onchange={(on) => copycat.setCheckUpdates(on)}
            />
          </div>
          <p>{t.updatesLead}</p>
          <p class="note">{t.versionIs(copycat.boot?.version ?? '')}</p>
        </section>
      {/if}

      <section class="card">
        <h2>{t.changeGroup}</h2>
        <p>{t.changeGroupLead}</p>
        <div class="row-actions">
          <button
            class="btn btn-small"
            onclick={() => {
              copycat.confirmLeave = true
              onclose()
            }}
          >
            {t.leave}
          </button>
        </div>
      </section>

      {#if android}
        <!-- 4 · Android: the selection-menu step again (MenuSetup). -->
        <section class="card">
          <h2>{t.sendFromAnyApp}</h2>
          <p><Rich text={t.sendFromAnyAppLead} /></p>
          <div class="row-actions">
            <button
              class="btn btn-small"
              onclick={() => {
                copycat.menuSetup = 'again'
                onclose()
              }}
            >
              {t.showMeHow}
            </button>
          </div>
        </section>
      {/if}
    </div>
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    display: grid;
    /* A column the width of the screen, not of the 760px sheet, so the sheet's
       max-width has something to shrink to on a phone. `safe`: once the sheet
       is taller than the screen, start at its top instead of cutting it off. */
    grid-template-columns: minmax(0, 1fr);
    place-items: safe center;
    background: rgba(20, 25, 40, 0.28);
    z-index: 10;
    /* Clear of a phone's status and navigation bars, which edge-to-edge
       puts the page under; both insets are 0 on desktop. */
    padding: max(16px, env(safe-area-inset-top, 0px)) 16px
      max(16px, env(safe-area-inset-bottom, 0px));
    overflow: auto;
  }
  .sheet {
    width: 760px;
    max-width: 100%;
    border-radius: var(--r-window);
    padding: 26px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    margin-bottom: 18px;
  }
  h1 {
    font-size: 22px;
    font-weight: 800;
    letter-spacing: -0.01em;
    margin: 0;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 18px;
  }
  @media (max-width: 720px) {
    .grid {
      grid-template-columns: 1fr;
    }
  }

  .card {
    padding: 18px 20px;
    border-radius: var(--r-card);
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }
  .head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .head.spread {
    justify-content: space-between;
  }
  h2 {
    font-size: 15px;
    font-weight: 700;
    margin: 0;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    flex: none;
  }
  .dot.ok {
    background: var(--ok);
  }
  p {
    font-size: 13px;
    line-height: 1.5;
    color: var(--muted);
    margin: 0;
    text-wrap: pretty;
  }
  .note {
    font-size: 12px;
    color: var(--faint);
  }

  .key {
    border-radius: var(--r-control);
    padding: 10px 12px;
    font-size: 13px;
    font-weight: 500;
    text-align: center;
  }

  .segments {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 4px;
    padding: 4px;
    border-radius: var(--r-control);
  }
  .segment {
    height: 32px;
    border-radius: 8px;
    font-size: 12px;
    font-weight: 600;
    color: var(--muted);
  }
  .segment.active {
    background: var(--card-bg);
    border: var(--card-border);
    box-shadow: var(--btn-shadow);
    color: var(--text);
  }

  .row-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }

  .chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .app-chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 10px;
    border-radius: var(--r-pill);
    font-size: 12px;
    font-weight: 600;
  }
  .app-chip.add {
    color: var(--accent-text);
    background: none;
    border: 1px dashed var(--divider);
    box-shadow: none;
  }
  .remove {
    font-size: 14px;
    line-height: 1;
    color: var(--faint);
  }
  .add-input {
    height: 30px;
    border-radius: var(--r-pill);
    padding: 0 12px;
    font-size: 12px;
    width: 140px;
  }

  .confirm {
    border-radius: var(--r-control);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .confirm-text {
    font-size: 12px;
    color: var(--text);
  }
</style>
