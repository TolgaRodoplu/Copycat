<script lang="ts">
  // Filter chips: padding 8 14, fully rounded, 13/600. Active uses card style
  // plus the button shadow; inactive is transparent with muted text.
  let {
    active = false,
    onclick,
    children,
  }: { active?: boolean; onclick: () => void; children: import('svelte').Snippet } = $props()
</script>

<button class="chip" class:active aria-pressed={active} {onclick}>
  {@render children()}
</button>

<style>
  .chip {
    padding: 8px 14px;
    border-radius: var(--r-pill);
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
    border: 1px solid transparent;
    transition: background 0.15s;
  }
  .chip.active {
    background: var(--card-bg);
    border: var(--card-border);
    box-shadow: var(--btn-shadow);
    color: var(--text);
  }
</style>
