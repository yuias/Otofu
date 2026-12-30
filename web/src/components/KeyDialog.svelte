<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { readKey } from '../lib/engine';
  import { focusPage } from '../lib/focus';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    signs,
    onapply,
  }: {
    open?: boolean;
    /// The signs of the key as the dialog opens, nothing where it has none that
    /// can be typed.
    signs: string;
    /// Takes the `Key` as JSON.
    onapply: (key: string) => void;
  } = $props();

  let text = $state('');
  // The engine reads the signs, so that they are read here as everywhere. Only
  // asked while open, which is after the engine has loaded.
  const key = $derived(open ? readKey(text) : undefined);

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (open) text = signs;
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    // Taken before closing, after which nothing is read.
    const read = key;
    if (!read) return;
    open = false;
    onapply(read);
  }

  // The Enter that confirms an input method's candidate would submit too.
  function guardComposing(event: KeyboardEvent) {
    if (event.key === 'Enter' && (event.isComposing || event.keyCode === 229)) event.preventDefault();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <!-- The Escape that gives up an input method's candidate keeps the dialog. -->
    <Dialog.Content
      class="sheet-dialog"
      onCloseAutoFocus={focusPage}
      onEscapeKeydown={(event) => {
        if (event.isComposing) event.preventDefault();
      }}
    >
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.custom_key_title()}</Dialog.Title>

        <div class="section">
          <!-- Selected, so that typing replaces the signs. -->
          <input
            type="text"
            aria-label={m.custom_key_title()}
            placeholder="Bb F#"
            autocomplete="off"
            bind:value={text}
            onkeydown={guardComposing}
            onfocus={(event) => event.currentTarget.select()}
          />
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.time_cancel()}</Dialog.Close>
          <!-- Off while the text cannot be read, which also keeps Enter from
               submitting. -->
          <button type="submit" class="button primary" disabled={!key}>
            {m.time_ok()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog. */
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .section {
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .primary:disabled {
    opacity: 0.45;
    cursor: default;
  }

  input[type='text'] {
    width: 100%;
    min-width: 0;
    height: 32px;
    box-sizing: border-box;
    padding: 0 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    background: var(--field);
    color: var(--text);
    font: inherit;
    font-size: var(--text-lg);
    font-weight: 500;
    font-variant-numeric: tabular-nums;
  }
</style>
