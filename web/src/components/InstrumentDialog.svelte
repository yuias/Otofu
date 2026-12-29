<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { Instrument } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import InstrumentList from './InstrumentList.svelte';

  let {
    open = $bindable(false),
    current,
    onchoose,
  }: {
    open?: boolean;
    /// What plays the first of the bars, which the list opens on.
    current: Instrument | null;
    onchoose: (instrument: Instrument) => void;
  } = $props();

  // The dialog would close at the Escape that gives up a word of an input
  // method.
  function composing(event: KeyboardEvent) {
    if (event.isComposing || event.keyCode === 229) event.preventDefault();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <!-- No button: the list is the whole question. -->
    <Dialog.Content
      class="sheet-dialog instrument-change"
      onCloseAutoFocus={focusPage}
      onEscapeKeydown={composing}
    >
      <Dialog.Title class="title">{m.instrument_change()}</Dialog.Title>
      <div class="instruments">
        <InstrumentList
          menu
          forBars
          {current}
          onchoose={(instrument) => {
            open = false;
            onchoose(instrument);
          }}
        />
      </div>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim and .sheet-dialog live in app.css, shared with every sheet dialog.
     A height of its own, so that the list scrolls under a still field and a
     search does not resize the sheet. */
  :global(.sheet-dialog.instrument-change) {
    display: flex;
    flex-direction: column;
    gap: var(--space-5);
    width: min(360px, calc(100vw - 32px));
    height: min(480px, calc(100dvh - 32px));
  }

  .instruments {
    flex: 1;
    min-height: 0;
  }
</style>
