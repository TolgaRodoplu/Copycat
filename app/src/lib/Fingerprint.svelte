<script lang="ts">
  // The three words both devices must show, in a well. The whole security
  // model rests on a human comparing these, so they are large and monospace.
  let { words, size = 18 }: { words: string; size?: number } = $props()
</script>

<div class="fingerprint well mono" style="--size:{size}px">{words}</div>

<style>
  .fingerprint {
    border-radius: var(--r-control);
    padding: 12px 14px;
    text-align: center;
    font-size: var(--size);
    font-weight: 500;
    letter-spacing: 0.02em;
  }
</style>
