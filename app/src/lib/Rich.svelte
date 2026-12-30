<script lang="ts">
  // A translated string with bold parts, marked `**like this**` (i18n.ts).
  // Rendered as text nodes, never as HTML.
  let { text }: { text: string } = $props()

  // Odd pieces sat between a pair of markers.
  const parts = $derived(text.split('**'))
</script>

{#each parts as part, i}{#if i % 2}<b>{part}</b>{:else}{part}{/if}{/each}
