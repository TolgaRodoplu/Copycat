<script lang="ts">
  // 44x26 track, 18px knob with a 3px inset, 18px of travel, 0.2s on transform
  // and background.
  let {
    checked = false,
    label,
    onchange,
  }: { checked?: boolean; label: string; onchange: (value: boolean) => void } = $props()
</script>

<button
  role="switch"
  aria-checked={checked}
  aria-label={label}
  class="track"
  class:on={checked}
  onclick={() => onchange(!checked)}
>
  <span class="knob"></span>
</button>

<style>
  .track {
    width: 44px;
    height: 26px;
    border-radius: 13px;
    flex: none;
    position: relative;
    background: var(--well-bg);
    border: var(--well-border);
    box-shadow: var(--well-shadow);
    transition: background 0.2s;
  }
  .track.on {
    background: var(--accent);
    box-shadow: var(--track-on-shadow);
  }
  .knob {
    position: absolute;
    top: 3px;
    left: 3px;
    width: 18px;
    height: 18px;
    border-radius: 9px;
    background: var(--knob);
    box-shadow: var(--btn-shadow);
    transform: translateX(0);
    transition: transform 0.2s;
  }
  .track.on .knob {
    transform: translateX(18px);
  }
</style>
