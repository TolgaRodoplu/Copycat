<script lang="ts">
  // grid 44px | 1fr | auto, gap 14, padding 8 6, bottom divider.
  // Thumb 44px radius 11, holding the kind as a mono 9px tag.
  import CopyButton from './CopyButton.svelte'
  import { tag, age, type Clip } from './copycat.svelte'
  import { t } from './i18n'

  let {
    clip,
    deviceName,
    oncopy,
  }: { clip: Clip; deviceName: string; oncopy: () => void } = $props()

  function size(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`
    return `${(bytes / 1024 / 1024).toFixed(1).replace('.', t.decimal)} MB`
  }
</script>

<div class="row" class:hidden-clip={clip.sensitive}>
  <span class="thumb well mono">{tag(clip.kind)}</span>

  {#if clip.sensitive}
    <!-- Content was never stored and never left this device, so there is
         nothing to copy and no copy action is offered. -->
    <span class="preview faint">•••••••••• {t.hiddenNotSynced}</span>
  {:else}
    <span class="text">
      <span class="preview ellipsis">{clip.preview}</span>
      <span class="meta ellipsis">{deviceName} · {size(clip.size)} · {age(clip.ts)}</span>
    </span>

    <CopyButton small onclick={oncopy} />
  {/if}
</div>

<style>
  .row {
    display: grid;
    grid-template-columns: 44px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    padding: 8px 6px;
    border-bottom: 1px solid var(--divider);
  }
  .thumb {
    width: 44px;
    height: 44px;
    border-radius: 11px;
    display: grid;
    place-items: center;
    font-size: 9px;
    font-weight: 600;
    color: var(--muted);
    flex: none;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 3px;
  }
  .preview {
    font-size: 14px;
    font-weight: 600;
  }
  .faint {
    color: var(--faint);
    font-weight: 500;
  }
</style>
