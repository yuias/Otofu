<script lang="ts">
  import { Dialog } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { ScoreInfo } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import Keys from './Keys.svelte';

  let {
    open = $bindable(false),
    info,
    oninfo,
  }: {
    open?: boolean;
    /// The title block the dialog opens with. The caller reads it fresh each
    /// time, so an edit cancelled once never lingers into the next opening.
    info: ScoreInfo;
    oninfo: (info: ScoreInfo) => void;
  } = $props();

  type Field = 'title' | 'subtitle' | 'composer' | 'arranger' | 'lyricist' | 'copyright';

  const FIELDS: [Field, () => string][] = [
    ['title', m.info_title],
    ['subtitle', m.info_subtitle],
    ['composer', m.info_composer],
    ['arranger', m.info_arranger],
    ['lyricist', m.info_lyricist],
    ['copyright', m.info_copyright],
  ];

  function toWanted(info: ScoreInfo): Record<Field, string> {
    return {
      title: info.title ?? '',
      subtitle: info.subtitle ?? '',
      composer: info.composer ?? '',
      arranger: info.arranger ?? '',
      lyricist: info.lyricist ?? '',
      copyright: info.copyright ?? '',
    };
  }

  let wanted = $state<Record<Field, string>>({
    title: '',
    subtitle: '',
    composer: '',
    arranger: '',
    lyricist: '',
    copyright: '',
  });

  // Read again every time the dialog opens rather than once at mount: the
  // score may have changed — through undo, say — since it last closed.
  $effect(() => {
    if (open) wanted = toWanted(info);
  });

  function blank(text: string): string | null {
    const trimmed = text.trim();
    return trimmed === '' ? null : trimmed;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    const next: ScoreInfo = {
      id: info.id,
      title: blank(wanted.title),
      subtitle: blank(wanted.subtitle),
      composer: blank(wanted.composer),
      arranger: blank(wanted.arranger),
      lyricist: blank(wanted.lyricist),
      copyright: blank(wanted.copyright),
    };
    open = false;
    // Nothing to undo where nothing changed, so nothing is sent — the same
    // rule any other no-op gesture in this app follows.
    const changed =
      next.title !== (info.title ?? null) ||
      next.subtitle !== (info.subtitle ?? null) ||
      next.composer !== (info.composer ?? null) ||
      next.arranger !== (info.arranger ?? null) ||
      next.lyricist !== (info.lyricist ?? null) ||
      next.copyright !== (info.copyright ?? null);
    if (changed) oninfo(next);
  }

  // Enter's implicit submission fires on the very keydown that confirms an
  // IME candidate too; without this guard, finishing a composed word in
  // Chrome would close the dialog before the word was fully typed.
  function guardComposing(event: KeyboardEvent) {
    if (event.key === 'Enter' && event.isComposing) event.preventDefault();
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Portal>
    <Dialog.Overlay class="scrim" />
    <Dialog.Content class="sheet-dialog" onCloseAutoFocus={focusPage}>
      <form onsubmit={submit}>
        <Dialog.Title class="title">{m.info_title_heading()}</Dialog.Title>

        <div class="fields">
          {#each FIELDS as [field, label] (field)}
            <label class="field">
              <span class="label">{label()}</span>
              <input type="text" bind:value={wanted[field]} onkeydown={guardComposing} />
            </label>
          {/each}
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.info_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
            {m.info_ok()}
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

  @media (max-width: 480px) {
    .fields {
      grid-template-columns: minmax(0, 1fr);
    }
  }
</style>
