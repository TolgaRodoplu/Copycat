<script lang="ts">
  // Welcome -> Create group (random code, no
  // approval needed for the first device) or Join group (enter the code, then
  // wait to be approved).
  import AskAgain from './AskAgain.svelte'
  import CheckWords from './CheckWords.svelte'
  import { copycat } from './copycat.svelte'
  import Mark from './Mark.svelte'
  import { t } from './i18n'

  type Step = 'welcome' | 'enter'
  // Restarted before being let in: go on waiting, with the same code.
  const resumed = copycat.boot?.waiting ? (copycat.boot.groupCode ?? '') : ''
  let step = $state<Step>(resumed ? 'enter' : 'welcome')
  let entry = $state(resumed)
  let busy = $state(false)
  // A new group's first device has no one to wait for; a joiner does.
  let creating = $state(false)
  // Android adds a third step, the selection menu (MenuSetup), shown only once.
  const steps = copycat.menuSetup === 'first' ? 3 : 2

  // 3x4 grid: 1-9, an empty slot, 0, backspace.
  const keys = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '', '0', '⌫']

  function press(key: string) {
    if (key === '⌫') {
      entry = entry.slice(0, -1)
      return
    }
    if (!key || entry.length >= 4) return
    entry += key
  }

  // Four digits entered: commit, and the keypad gives way to the waiting card.
  // Once, even though this screen now stays up while the join is approved.
  $effect(() => {
    if (entry.length === 4 && !busy && !copycat.boot?.running) {
      busy = true
      copycat.joinGroup(entry, !creating).finally(() => (busy = false))
    }
  })

  async function createGroup() {
    const code = await copycat.suggestCode()
    if (!code) return
    // The first device in a group needs no approval, so this goes straight in.
    creating = true
    entry = code
  }

  // Back to the keypad. Once joined, that means leaving the group again, even
  // if nobody has let this device in: the code may simply be wrong. The entry
  // is cleared first, or the old code would be joined again on the way out.
  async function reset() {
    entry = ''
    creating = false
    if (copycat.boot?.running) await copycat.leaveGroup()
  }

  function onkeydown(event: KeyboardEvent) {
    if (/^[0-9]$/.test(event.key)) press(event.key)
    else if (event.key === 'Backspace') press('⌫')
  }
</script>

<svelte:window {onkeydown} />

<div class="window panel">
  <div class="sheet">
    {#if step === 'welcome'}
      <div class="stack">
        <div class="wordmark"><Mark size={20} />Copycat</div>
        <h1>{t.welcomeTitle}</h1>
        <p class="lead">{t.welcomeLead}</p>
        <div class="actions">
          <button class="btn btn-accent tall" onclick={() => { step = 'enter'; createGroup() }}>
            {t.createGroup}
          </button>
          <button class="btn tall" onclick={() => { creating = false; step = 'enter' }}>
            {t.joinGroup}
          </button>
        </div>
      </div>
    {:else if entry.length < 4}
      <div class="stack">
        <div class="eyebrow mono step">{t.step(2, steps)}</div>
        <h1>{t.enterCode}</h1>
        <p class="lead">{t.enterCodeLead}</p>

        <div class="slots">
          {#each [0, 1, 2, 3] as index}
            <!-- The next empty slot takes a 2px accent border, so the eye knows
                 where the next digit lands. -->
            <div class="slot well mono" class:next={index === entry.length}>
              {entry[index] ?? ''}
            </div>
          {/each}
        </div>

        <div class="keypad">
          {#each keys as key}
            {#if key}
              <button class="key card mono" onclick={() => press(key)} aria-label={key === '⌫' ? t.delete : key}>
                {key}
              </button>
            {:else}
              <span></span>
            {/if}
          {/each}
        </div>
        <button class="link" onclick={() => { entry = ''; step = 'welcome' }}>{t.back}</button>
      </div>
    {:else}
      <!-- Four digits in: the keypad is replaced by the waiting card. -->
      <div class="stack">
        <div class="eyebrow mono step">{t.step(2, steps)}</div>
        <h1>{t.enterCode}</h1>

        <div class="slots">
          {#each [0, 1, 2, 3] as index}
            <div class="slot well mono">{entry[index]}</div>
          {/each}
        </div>

        <section class="card waiting">
          {#if copycat.outgoing[0]}
            <CheckWords request={copycat.outgoing[0]} />
          {:else if copycat.notJoined}
            <AskAgain />
          {:else}
            <div class="waiting-head">
              <span class="pulse"></span>
              <span class="waiting-title">{t.lookingForOthers}</span>
            </div>
            {#each copycat.app?.incompatible.slice(0, 1) ?? [] as other}
              <p class="lead small" role="status">
                <strong>{other.newer ? t.updateHere : t.updateThere(other.name)}.</strong>
                {other.newer ? t.updateHereLead(other.name) : t.updateThereLead}
              </p>
            {:else}
              <p class="lead small">{t.lookingForOthersLead}</p>
            {/each}
          {/if}
          <button class="link" onclick={reset}>{t.differentCode}</button>
        </section>
      </div>
    {/if}

    {#if copycat.error}
      <p class="error">{copycat.error}</p>
    {/if}
  </div>
</div>

<style>
  .window {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    overflow: auto;
  }
  .sheet {
    width: 360px;
    padding: 32px 24px;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .wordmark {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 15px;
    font-weight: 800;
  }
  .step {
    font-size: 11px;
  }
  h1 {
    /* 24-26px phone titles, 800, letter-spacing -.02em */
    font-size: 26px;
    font-weight: 800;
    letter-spacing: -0.02em;
    line-height: 1.15;
    margin: 0;
  }
  .lead {
    font-size: 14px;
    line-height: 1.5;
    color: var(--muted);
    margin: 0;
    text-wrap: pretty;
  }
  .lead.small {
    font-size: 13px;
  }
  .actions {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 4px;
  }
  .tall {
    height: 54px;
    border-radius: var(--r-control-lg);
  }

  .slots {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 10px;
    margin: 4px 0;
  }
  .slot {
    height: 64px;
    border-radius: 16px;
    display: grid;
    place-items: center;
    font-size: 28px;
    font-weight: 600;
  }
  .slot.next {
    border: 2px solid var(--accent);
  }

  .keypad {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 12px;
  }
  .key {
    height: 60px;
    border-radius: var(--r-control-lg);
    font-size: 22px;
    font-weight: 500;
    display: grid;
    place-items: center;
  }

  .waiting {
    padding: 18px;
    border-radius: 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-start;
  }
  .waiting-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .pulse {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background: var(--accent);
    flex: none;
    animation: pulse 1.6s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }
  .waiting-title {
    font-size: 15px;
    font-weight: 700;
  }

  .error {
    color: var(--danger);
    font-size: 13px;
    margin: 14px 0 0;
  }
</style>
