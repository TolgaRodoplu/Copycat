<script lang="ts">
  // Routes between the three states the desktop app can be in: not yet in a
  // group (onboarding), running, and running with a decision to make.
  import { onMount } from 'svelte'
  import { getCurrentWindow } from '@tauri-apps/api/window'
  import { listen } from '@tauri-apps/api/event'
  import MainWindow from './lib/MainWindow.svelte'
  import PhoneHome from './lib/PhoneHome.svelte'
  import Onboarding from './lib/Onboarding.svelte'
  import MenuSetup from './lib/MenuSetup.svelte'
  import ApproveDialog from './lib/ApproveDialog.svelte'
  import MeetCard from './lib/MeetCard.svelte'
  import LeaveDialog from './lib/LeaveDialog.svelte'
  import UpdateCard from './lib/UpdateCard.svelte'
  import DeviceDetail from './lib/DeviceDetail.svelte'
  import Settings from './lib/Settings.svelte'
  import TrayPopover from './lib/TrayPopover.svelte'
  import { copycat, isPhone } from './lib/copycat.svelte'
  import { t } from './lib/i18n'

  // One bundle serves both windows; the label decides which screen renders.
  // Simpler than a second HTML entry point, and the store works the same in
  // either window since both talk to the same Rust node.
  const isPopover = getCurrentWindow().label === 'tray'
  if (isPopover) document.body.classList.add('popover')

  let openDevice = $state<string | null>(null)
  let showSettings = $state(false)

  onMount(() => {
    copycat.init().then(() => {
      if (!isPopover) copycat.watchForUpdates()
    })
    // The popover's Settings button opens this window's settings sheet.
    const stop = listen('copycat://open-settings', () => (showSettings = true))
    return () => {
      stop.then((unlisten) => unlisten())
    }
  })

  // Only one dialog at a time, oldest first: two devices joining at once should
  // queue rather than stack, and the user answers them in arrival order.
  const request = $derived(copycat.pending[0])
  const device = $derived(
    openDevice ? copycat.app?.devices.find((d) => d.id === openDevice) : undefined,
  )
</script>

{#if isPopover}
  <!-- The popover shares the store but none of the main window's chrome. -->
  <TrayPopover />
{:else if !copycat.boot}
  <div class="window panel splash">
    <span class="meta">{copycat.error ?? t.starting}</span>
  </div>
{:else if !copycat.boot.running || copycat.joining}
  <Onboarding />
{:else if copycat.menuSetup}
  <!-- Android only. First time straight after joining; later from Settings. -->
  <MenuSetup first={copycat.menuSetup === 'first'} />
{:else}
  {#if isPhone}
    <PhoneHome onopendevice={(id) => (openDevice = id)} />
  {:else}
    <MainWindow
      onchangecode={() => (copycat.confirmLeave = true)}
      onopendevice={(id) => (openDevice = id)}
      onopensettings={() => (showSettings = true)}
    />
  {/if}

  {#if showSettings}
    <Settings onclose={() => (showSettings = false)} />
  {/if}

  <!-- Past onboarding, a wait is a member meeting a member it missed. -->
  {#if copycat.outgoing[0] && !request}
    <MeetCard request={copycat.outgoing[0]} />
  {:else if !request}
    <UpdateCard />
  {/if}

  {#if copycat.confirmLeave}
    <LeaveDialog />
  {/if}

  {#if request}
    <ApproveDialog
      {request}
      onapprove={() => copycat.approve(request)}
      ondeny={() => copycat.deny(request)}
    />
  {/if}

  {#if device}
    <DeviceDetail
      {device}
      onclose={() => (openDevice = null)}
      onrename={(name) => copycat.renameDevice(device.id, name)}
      onremove={() => {
        copycat.removeDevice(device.id)
        openDevice = null
      }}
      ontoggle={(on) => copycat.setDeviceSync(device.id, on)}
    />
  {/if}

  <!-- Transient feedback and problems, over everything. -->
  {#if copycat.notice}
    <div class="toast card">{copycat.notice}</div>
  {/if}
  {#if copycat.error}
    <div class="toast card error" role="alert">
      {copycat.error}
      <button class="link" onclick={() => (copycat.error = null)}>{t.dismiss}</button>
    </div>
  {/if}
{/if}

<style>
  .splash {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
  }

  .toast {
    position: fixed;
    left: 50%;
    bottom: 18px;
    transform: translateX(-50%);
    padding: 10px 16px;
    border-radius: var(--r-pill);
    font-size: 13px;
    font-weight: 600;
    display: flex;
    align-items: center;
    gap: 12px;
    max-width: calc(100vw - 48px);
    z-index: 20;
  }
  .toast.error {
    color: var(--danger);
    bottom: 60px;
  }
</style>
