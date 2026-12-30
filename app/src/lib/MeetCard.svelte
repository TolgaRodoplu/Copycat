<script lang="ts">
  // This device, already in the group, asked a member it had never met (one
  // of them was away when the other joined). The approve dialog is on the
  // other screen; its words are checked here too. Onboarding has its own card
  // for the first join.
  import CheckWords from './CheckWords.svelte'
  import { isPhone, type OutgoingRequest } from './copycat.svelte'

  let { request }: { request: OutgoingRequest } = $props()
</script>

<section class="meet card" class:phone={isPhone}>
  <CheckWords {request} />
</section>

<style>
  .meet {
    position: fixed;
    right: 18px;
    bottom: 18px;
    width: 360px;
    max-width: calc(100vw - 36px);
    padding: 18px;
    border-radius: 20px;
    z-index: 9;
  }
  /* Phones: above the tab bar, full width. */
  .meet.phone {
    left: 18px;
    right: 18px;
    width: auto;
    bottom: 110px;
  }
</style>
