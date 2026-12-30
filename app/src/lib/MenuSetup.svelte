<script lang="ts">
  // Android: putting "Copycat" in the text-selection menu, the way to send from
  // other apps. The last onboarding step, and reopened from Settings. The text
  // below is the test: while this screen is up, tapping Copycat on it (or on
  // anything) is caught by ShareActivity instead of being sent.
  import { onMount } from 'svelte'
  import { copycat, android } from './copycat.svelte'
  import { t } from './i18n'
  import Rich from './Rich.svelte'

  let { first = false }: { first?: boolean } = $props()

  // One UI hides the entry until the user switches it on. Its switch has a
  // screen of its own that can be opened; if that fails, the way there
  // through the menu is spelled out instead.
  const samsung = android?.isSamsung() ?? false
  let manual = $state(false)
  // Android 13+ can offer the Quick Settings tile itself.
  const canAddTile = android?.canAddTile() ?? false
  let works = $state(false)

  function openSwitch() {
    if (!android?.openMenuSettings()) manual = true
  }

  onMount(() => {
    const bridge = android
    if (!bridge) return
    bridge.startMenuTest()
    const poll = setInterval(() => {
      if (bridge.menuTested()) {
        works = true
        bridge.markMenuSetupSeen()
        clearInterval(poll)
        navigator.vibrate?.(10)
      }
    }, 300)
    return () => {
      clearInterval(poll)
      bridge.stopMenuTest()
    }
  })

  function close() {
    android?.markMenuSetupSeen()
    copycat.menuSetup = null
  }
</script>

<div class="window panel">
  <div class="sheet">
    <div class="stack">
      {#if first && copycat.onboarded}<div class="eyebrow mono step">{t.step(3, 3)}</div>{/if}
      <h1>{t.sendFromAnyApp}</h1>
      <p class="lead"><Rich text={t.menuLead} /></p>

      <ol class="steps">
        {#if samsung && !manual}
          <li>
            <Rich text={t.menuSwitchOn} />
            <button class="btn btn-small open" onclick={openSwitch}>{t.openSwitch}</button>
          </li>
          <li><Rich text={t.menuHoldThenTap} /></li>
        {:else if samsung}
          <li>{t.menuHold}</li>
          <li><Rich text={t.menuManageApps} /></li>
          <li><Rich text={t.menuSwitchOn} /></li>
          <li><Rich text={t.menuSelectAgain} /></li>
        {:else}
          <li>{t.menuHold}</li>
          <li><Rich text={t.menuTap} /></li>
        {/if}
      </ol>

      <p class="sample well">{t.menuSample}</p>

      <section class="card status" class:done={works}>
        {#if works}
          <div class="status-head">
            <span class="dot ok"></span>
            <span class="status-title">{t.itWorks}</span>
          </div>
          <p class="lead small">{t.inYourMenu}</p>
          <button class="btn btn-accent tall" onclick={close}>{t.continue}</button>
        {:else}
          <div class="status-head">
            <span class="pulse"></span>
            <span class="status-title">{t.waitingForTap}</span>
          </div>
        {/if}
      </section>

      <!-- WhatsApp's message bubbles, many SMS apps: their own bars, with no
           room for other apps' entries. Every app can Copy, though. -->
      <section class="card other">
        <span class="status-title">{t.appsWithoutMenu}</span>
        <p class="lead small"><Rich text={t.appsWithoutMenuLead} /></p>
        {#if canAddTile}
          <button class="btn btn-small" onclick={() => android?.addTile()}>{t.addTile}</button>
        {/if}
      </section>

      {#if !works}
        <button class="link skip" onclick={close}>
          {first ? t.skipForNow : t.close}
        </button>
        {#if first}
          <p class="lead small">{t.findInSettings}</p>
        {/if}
      {/if}
    </div>
  </div>
</div>

<style>
  /* Laid out like the onboarding steps it follows. */
  .window {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    overflow: auto;
    padding: env(safe-area-inset-top, 0px) 0 env(safe-area-inset-bottom, 0px);
  }
  .sheet {
    width: 360px;
    max-width: 100vw;
    padding: 32px 24px;
  }
  .stack {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .step {
    font-size: 11px;
  }
  h1 {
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
  .steps {
    margin: 0;
    padding-left: 20px;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 14px;
    line-height: 1.45;
  }
  .open {
    display: flex;
    margin-top: 8px;
  }
  .sample {
    padding: 16px;
    border-radius: var(--r-control);
    font-size: 15px;
    user-select: text;
    -webkit-user-select: text;
  }
  .status {
    padding: 18px;
    border-radius: 20px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .status-head {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .status-title {
    font-size: 15px;
    font-weight: 700;
  }
  .pulse,
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    flex: none;
  }
  .pulse {
    background: var(--accent);
    animation: pulse 1.6s ease-in-out infinite;
  }
  @keyframes pulse {
    50% {
      opacity: 0.35;
    }
  }
  .dot.ok {
    background: var(--ok);
  }
  .tall {
    height: 54px;
    border-radius: var(--r-control-lg);
  }
  .other {
    padding: 18px;
    border-radius: 20px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 8px;
  }
  .skip {
    align-self: flex-start;
  }
</style>
