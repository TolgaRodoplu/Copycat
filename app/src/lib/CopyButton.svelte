<script lang="ts">
  // "The button label changes to 'Copied' (accent text) for 1.2s."
  import { t } from './i18n'

  let {
    onclick,
    small = false,
    accent = false,
    label = t.copy,
  }: { onclick: () => void; small?: boolean; accent?: boolean; label?: string } = $props()

  let copied = $state(false)
  let timer: ReturnType<typeof setTimeout>

  function click() {
    onclick()
    copied = true
    clearTimeout(timer)
    timer = setTimeout(() => (copied = false), 1200)
  }
</script>

<button
  class="btn"
  class:btn-small={small}
  class:btn-accent={accent && !copied}
  class:copied
  onclick={click}
>
  {copied ? t.copied : label}
</button>

<style>
  .copied {
    color: var(--accent-text);
  }
</style>
