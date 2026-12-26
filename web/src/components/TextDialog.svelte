<script lang="ts">
  import { Dialog, RadioGroup } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { StaffText, TextKind } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    held,
    onapply,
  }: {
    open?: boolean;
    /// The words and kind the dialog opens with.
    held: StaffText | null;
    onapply: (text: StaffText) => void;
  } = $props();

  const KINDS: [TextKind, () => string][] = [
    ['Expressive', m.text_expressive],
    ['Technique', m.text_technique],
    ['TempoAlteration', m.text_alteration],
    ['Dynamic', m.text_dynamic],
  ];

  let text = $state('');
  let kind: TextKind = $state('Expressive');

  // Read again every time the dialog opens, so an edit cancelled once never
  // lingers into the next opening.
  $effect(() => {
    if (!open || !held) return;
    text = held.text;
    kind = held.kind;
  });

  // Blank words are sent too: they remove words held alone.
  function submit(event: SubmitEvent) {
    event.preventDefault();
    open = false;
    onapply({ text, kind });
  }

  // The Enter that confirms an input method's candidate would submit too.
  function guardComposing(event: KeyboardEvent) {
    if (event.key === 'Enter' && event.isComposing) event.preventDefault();
  }

  // A chosen kind has the focus, and a radio button swallows Enter.
  function submitFromKind(event: KeyboardEvent & { currentTarget: HTMLFormElement }) {
    if (event.key !== 'Enter' || !(event.target as Element).matches('[role=radio]')) return;
    event.preventDefault();
    event.currentTarget.requestSubmit();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit} onkeydowncapture={submitFromKind}>
        <Dialog.Title class="title">{m.text_title()}</Dialog.Title>

        <div class="section">
          <!-- Selected, so that typing replaces the words held. -->
          <input
            type="text"
            aria-label={m.text_title()}
            bind:value={text}
            onkeydown={guardComposing}
            onfocus={(event) => event.currentTarget.select()}
          />
        </div>

        <RadioGroup.Root
          class="option-list"
          aria-label={m.text_title()}
          bind:value={() => kind, (chosen) => (kind = chosen as TextKind)}
        >
          {#each KINDS as [value, label] (value)}
            <RadioGroup.Item {value} class="option">
              {#snippet children({ checked })}
                <span>{label()}</span>
                {#if checked}<Icon name="check" size={14} />{/if}
              {/snippet}
            </RadioGroup.Item>
          {/each}
        </RadioGroup.Root>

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
     shared with every sheet dialog; .option-list and .option come from
     MidiImportDialog. */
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

  /* Four kinds in a row run out of a narrow window. */
  @media (max-width: 500px) {
    form :global(.option-list) {
      display: grid;
      grid-template-columns: 1fr 1fr;
    }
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
  }
</style>
