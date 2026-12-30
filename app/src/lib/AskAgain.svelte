<script lang="ts">
  // The request to join ran out or was refused. Asking again is the user's
  // call: doing it unasked would keep putting dialogs on the other devices.
  import { copycat } from './copycat.svelte'
  import { t } from './i18n'

  const expired = $derived(copycat.notJoined === 'expired')
</script>

<div class="ask" role="status">
  <span class="title">{expired ? t.notAnswered : t.notAccepted}</span>
  <p class="lead">{expired ? t.notAnsweredLead : t.notAcceptedLead}</p>
  <button class="btn btn-accent" onclick={() => copycat.askAgain()}>{t.askAgain}</button>
</div>

<style>
  .ask {
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 10px;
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
  .btn {
    height: 44px;
  }
</style>
