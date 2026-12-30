<script lang="ts">
  // Desktop approve-new-device dialog. 440 wide, radius 24,
  // padding 26.
  //
  // The three words are the only thing standing between a stranger on the
  // network and the user's clipboard, so they are the largest element here and
  // the instruction to compare them is not optional copy.
  import Fingerprint from './Fingerprint.svelte'
  import PlatformBadge from './PlatformBadge.svelte'
  import { badge, type PendingRequest } from './copycat.svelte'
  import { t } from './i18n'

  let dialog = $state<HTMLDivElement | null>(null)

  // Focus the dialog when it opens, so the keyboard lands somewhere useful and
  // Escape works without clicking first.
  $effect(() => dialog?.focus())

  let {
    request,
    onapprove,
    ondeny,
  }: { request: PendingRequest; onapprove: () => void; ondeny: () => void } = $props()

  // Deny on Escape: the safe choice is the one a dismissive gesture should make.
  function onkeydown(event: KeyboardEvent) {
    if (event.key === 'Escape') ondeny()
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
    aria-labelledby="approve-title"
    tabindex="-1"
    bind:this={dialog}
  >
    <PlatformBadge platform={request.platform} size={48} />

    <!-- A member asking is not new: it was let in elsewhere while this device
         was away, and the two have only never met. Still a human's call. -->
    <h2 id="approve-title">
      {request.member ? t.alreadyInGroup(request.name) : t.wantsToJoin(request.name)}
    </h2>
    <p class="meta sub">
      {badge(request.platform)} · {request.addr ?? request.ip} ·
      {request.member ? t.approvedElsewhere : t.usedYourCode}
    </p>

    <p class="instruction">{t.wordsMatchOn(request.name)}</p>
    <Fingerprint words={request.fingerprint} />

    <div class="actions">
      <button class="btn deny" onclick={ondeny}>{t.deny}</button>
      <button class="btn btn-accent deny" onclick={onapprove}>{t.approve}</button>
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
    align-items: flex-start;
  }
  h2 {
    font-size: 18px;
    font-weight: 800;
    margin: 4px 0 0;
    letter-spacing: -0.01em;
  }
  .sub {
    margin: 0;
  }
  .instruction {
    font-size: 13px;
    font-weight: 600;
    margin: 6px 0 0;
  }
  .dialog :global(.fingerprint) {
    width: 100%;
  }
  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    width: 100%;
    margin-top: 4px;
  }
  .deny {
    height: 44px;
  }
</style>
