<script lang="ts">
  // The monospace platform badge. 38px on the this-device card, 36px on device
  // rows (with a status dot), 48px in the approval dialog.
  import { badge, type Platform } from './copycat.svelte'

  let {
    platform,
    size = 36,
    dot,
  }: {
    platform: Platform
    size?: number
    /** Status dot colour, bottom right. Omit for no dot. */
    dot?: 'ok' | 'faint'
  } = $props()

  // Radius tracks size: 11 at 36px, 12 at 38px, 14 at 48px.
  const radius = $derived(Math.round(size * 0.3))
</script>

<span class="badge well mono" style="--size:{size}px; --radius:{radius}px">
  {badge(platform)}
  {#if dot}
    <span class="dot" class:ok={dot === 'ok'}></span>
  {/if}
</span>

<style>
  .badge {
    width: var(--size);
    height: var(--size);
    border-radius: var(--radius);
    display: grid;
    place-items: center;
    font-size: 10px;
    font-weight: 600;
    color: var(--muted);
    flex: none;
    position: relative;
  }
  .dot {
    position: absolute;
    right: -2px;
    bottom: -2px;
    width: 10px;
    height: 10px;
    border-radius: 5px;
    background: var(--faint);
    /* 2px ring in the surface colour, so the dot reads as separate from the
       badge rather than touching its edge. */
    border: 2px solid var(--dot-ring);
  }
  .dot.ok {
    background: var(--ok);
  }
</style>
