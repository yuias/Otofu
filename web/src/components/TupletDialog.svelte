<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { TupletNumbers } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    first,
    onapply,
  }: {
    open?: boolean;
    /// The ratio of the tuplet the dialog is opened on; null for a new one.
    first: TupletNumbers | null;
    onapply: (actual: number, normal: number) => void;
  } = $props();

  // An emptied number field reads as null.
  let actual: number | null = $state(3);
  let normal: number | null = $state(2);

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (!open) return;
    actual = first?.actual ?? 3;
    normal = first?.normal ?? 2;
  });

  // Alt+9, which opens this, repeats while it is held, and what it types on a
  // Mac would empty the field.
  function kept(event: KeyboardEvent) {
    if (event.altKey) event.preventDefault();
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const clamped = (typed: number | null) => Math.min(16, Math.max(2, Math.round(typed ?? 2)));
    open = false;
    onapply(clamped(actual), clamped(normal));
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <!-- Without `novalidate` the browser keeps a number out of range from
           being submitted, where it is to be clamped. -->
      <form onsubmit={submit} novalidate>
        <Dialog.Title class="title">{m.tuplet_title()}</Dialog.Title>

        <div class="fields">
          <label class="field">
            <span class="label">{m.tuplet_actual()}</span>
            <!-- Selected, so that a number typed on opening replaces the one there. -->
            <input
              type="number"
              min="2"
              max="16"
              bind:value={actual}
              onkeydown={kept}
              onfocus={(event) => event.currentTarget.select()}
            />
          </label>
          <label class="field">
            <span class="label">{m.tuplet_normal()}</span>
            <input type="number" min="2" max="16" bind:value={normal} onkeydown={kept} />
          </label>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.time_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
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

  /* The wells of New Score. */
  .fields {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: var(--space-4);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  input[type='number'] {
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
