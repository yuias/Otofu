<script lang="ts">
  import { Dialog, RadioGroup } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { focusPage } from '../lib/focus';
  import { bleedFrom, keepPdf, recallPdf, type PdfChoice } from '../lib/pdf';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    onexport,
  }: {
    open?: boolean;
    onexport: (choice: PdfChoice) => void;
  } = $props();

  let forScreen = $state(false);
  /// Kept as typed until Export, so a half-typed number is not rewritten.
  let bleed = $state('0');
  let cropMarks = $state(false);

  // Read again every time the dialog opens, so the last choice is there.
  $effect(() => {
    if (!open) return;
    const kept = recallPdf();
    forScreen = kept.forScreen;
    bleed = `${kept.bleedMm}`;
    cropMarks = kept.cropMarks;
  });

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const chosen: PdfChoice = { forScreen, bleedMm: bleedFrom(bleed), cropMarks };
    open = false;
    keepPdf(chosen);
    onexport(chosen);
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.pdf_title()}</Dialog.Title>

        <RadioGroup.Root
          class="option-list"
          aria-label={m.pdf_title()}
          bind:value={() => (forScreen ? 'screen' : 'print'), (chosen) => (forScreen = chosen === 'screen')}
        >
          <RadioGroup.Item value="print" class="option">
            {#snippet children({ checked })}
              <span>{m.pdf_for_print()}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </RadioGroup.Item>
          <RadioGroup.Item value="screen" class="option">
            {#snippet children({ checked })}
              <span>{m.pdf_for_screen()}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </RadioGroup.Item>
        </RadioGroup.Root>

        <div class="section">
          <span class="label">{m.pdf_bleed()}</span>
          <input type="text" inputmode="decimal" aria-label={m.pdf_bleed()} bind:value={bleed} />
        </div>

        <div class="section">
          <label class="checkbox-row">
            <input type="checkbox" bind:checked={cropMarks} />
            {m.pdf_crop_marks()}
          </label>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.pdf_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
            {m.pdf_export()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog; .option-list and .option come from
     MidiImportDialog. */
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .section {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-5) 14px;
    border-radius: var(--radius-xl);
    background: var(--well);
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  .checkbox-row {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    cursor: pointer;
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
