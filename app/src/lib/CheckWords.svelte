<script lang="ts">
  // One of this device's own requests: the words, and whether the other screen
  // shows the same ones. The other device approving is not enough, because a
  // stranger could answer in its place; only the user can see both screens.
  import Fingerprint from './Fingerprint.svelte'
  import { copycat, type OutgoingRequest } from './copycat.svelte'
  import { t } from './i18n'

  let { request }: { request: OutgoingRequest } = $props()
</script>

<div class="check" role="status">
  <div class="head">
    <span class="pulse"></span>
    <span class="title">{request.confirmed ? t.waitingApproval : t.checkWords}</span>
  </div>
  <p class="lead">
    {#if request.joining}
      <!-- Every device in the group shows these words, and any can approve. -->
      {request.confirmed ? t.approveOnAny : t.sameWordsOnAny}
    {:else}
      {request.confirmed ? t.approveOn(request.name) : t.sameWordsOn(request.name)}
    {/if}
  </p>
  <Fingerprint words={request.fingerprint} />
  {#if !request.confirmed}
    <div class="actions">
      <button class="btn" onclick={() => copycat.deny(request)}>{t.wordsDiffer}</button>
      <button class="btn btn-accent" onclick={() => copycat.approve(request)}>
        {t.wordsMatch}
      </button>
    </div>
  {/if}
</div>

<style>
  .check {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 10px;
    align-items: flex-start;
  }
  .head {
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
  .title {
    font-size: 15px;
    font-weight: 700;
  }
  .lead {
    font-size: 14px;
    margin: 0;
  }
  .check :global(.fingerprint) {
    width: 100%;
  }
  .actions {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 10px;
    width: 100%;
  }
  .actions .btn {
    height: 44px;
  }
</style>
