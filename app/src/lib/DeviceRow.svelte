<script lang="ts">
  // padding 8 4, gap 12: 36px badge with status dot, name (14/600, ellipsis),
  // status line (12 muted), toggle.
  import PlatformBadge from './PlatformBadge.svelte'
  import Toggle from './Toggle.svelte'
  import { deviceStatus, type Device } from './copycat.svelte'
  import { t } from './i18n'

  let {
    device,
    pausedAll,
    ontoggle,
    onopen,
  }: {
    device: Device
    pausedAll: boolean
    ontoggle: (on: boolean) => void
    onopen?: () => void
  } = $props()

  // "Otherwise: Online · synced {age}" with a green dot; grey in every other
  // state, including sync-off and paused.
  const live = $derived(device.online && device.syncOn && !pausedAll)
</script>

<div class="row">
  <button class="hit" onclick={() => onopen?.()} aria-label={t.openDevice(device.name)}>
    <PlatformBadge platform={device.platform} size={36} dot={live ? 'ok' : 'faint'} />
    <span class="text">
      <span class="name ellipsis">{device.name}</span>
      <span class="meta ellipsis">{deviceStatus(device, pausedAll)}</span>
    </span>
  </button>
  <Toggle
    checked={device.syncOn}
    label={t.syncWith(device.name)}
    onchange={ontoggle}
  />
</div>

<style>
  .row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 4px;
  }
  .hit {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 12px;
    text-align: left;
  }
  .text {
    display: flex;
    flex-direction: column;
    min-width: 0;
    gap: 2px;
  }
  .name {
    font-size: 14px;
    font-weight: 600;
  }
</style>
