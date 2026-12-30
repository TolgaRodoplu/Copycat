<script lang="ts">
  // The Copycat mark, filled with
  // the accent. Sits beside the wordmark; decorative, so hidden from readers.
  let { size }: { size: number } = $props()
</script>

<svg viewBox="6 -1 100 100" width={size} height={size} aria-hidden="true">
  <path
    d="M30 90C23 90 20 86 20 79L20 60C20 53 23 49 28 46C24 44 22 40 22 35L22 22L24 8L32 17Q39 15 46 17L54 8L56 22L56 35C56 40 54 44 50 46C54 50 58 55 58 62L58 80C66 80 74 76 78 68C81 61 80 53 76 47C72 41 72 33 78 30C82 28 87 28 90 30C91 32 90 34 88 34C84 34 81 36 81 40C81 43 83 45 85 48C90 56 90 66 86 74C81 84 70 90 58 90Z"
    fill="currentColor"
  />
</svg>

<style>
  svg {
    flex: none;
    color: var(--accent);
  }
</style>
