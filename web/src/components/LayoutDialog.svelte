<script lang="ts">
  import { Dialog, Select, ToggleGroup } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import type { EngraveOptions } from '../lib/commands';
  import { focusPage } from '../lib/focus';
  import Icon from './Icon.svelte';
  import Keys from './Keys.svelte';
  import { PAPERS } from './NewScoreDialog.svelte';

  let {
    open = $bindable(false),
    settings,
    label,
    onapply,
  }: {
    open?: boolean;
    /// The settings the dialog opens with. The caller reads them fresh each
    /// time, so an edit cancelled once never lingers into the next opening.
    settings: EngraveOptions | null;
    /// The view the settings belong to: the full score or the part's name.
    label: string;
    onapply: (settings: EngraveOptions) => void;
  } = $props();

  const CUSTOM = 'custom';
  const SIDES = ['top', 'right', 'bottom', 'left'] as const;
  const SIDE_NAMES = { top: m.layout_top, right: m.layout_right, bottom: m.layout_bottom, left: m.layout_left };

  /// Two decimals with trailing zeros dropped.
  function shown(number: number): string {
    return `${Math.round(number * 100) / 100}`;
  }

  function paperOf(width: number, height: number): string {
    const found = Object.entries(PAPERS).find(
      ([, [a, b]]) =>
        (Math.abs(width - a) <= 0.5 && Math.abs(height - b) <= 0.5) ||
        (Math.abs(width - b) <= 0.5 && Math.abs(height - a) <= 0.5),
    );
    return found?.[0] ?? CUSTOM;
  }

  const BLANK = { top: '', right: '', bottom: '', left: '', staff: '' };
  let paper = $state('A4');
  let landscape = $state(false);
  /// Held as typed, so a half-typed number is not rewritten.
  let texts = $state({ ...BLANK });
  /// What the dialog opened with, to tell a field left alone from one changed.
  let opened = $state({ paper: 'A4', landscape: false, texts: { ...BLANK } });

  // Read again every time the dialog opens, so the view shown is what is edited.
  $effect(() => {
    if (!open || !settings) return;
    const { size, margins } = settings.page;
    const started = {
      paper: paperOf(size.width_mm, size.height_mm),
      landscape: size.width_mm > size.height_mm,
      texts: {
        top: shown(margins.top),
        right: shown(margins.right),
        bottom: shown(margins.bottom),
        left: shown(margins.left),
        staff: shown(settings.staff.space_mm),
      },
    };
    opened = started;
    paper = started.paper;
    landscape = started.landscape;
    texts = { ...started.texts };
  });

  // The page's own size is listed first when it is none of the papers.
  const papers = $derived.by(() => {
    const named = Object.keys(PAPERS).map((name) => [name, name]);
    if (opened.paper !== CUSTOM || !settings) return named;
    const { width_mm, height_mm } = settings.page.size;
    const custom = m.layout_paper_custom({ width: shown(width_mm), height: shown(height_mm) });
    return [[CUSTOM, custom], ...named];
  });

  /// A field left alone keeps its exact value; a changed one that is not a
  /// decimal number keeps it too. `Number` alone would also take `0x10`, which
  /// the desktop app does not.
  function typed(name: keyof typeof texts, previous: number, least: number, most: number): number {
    if (texts[name] === opened.texts[name] || texts[name].trim() === '') return previous;
    const text = texts[name].trim();
    if (!/^[+-]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(text)) return previous;
    const number = Number(text);
    return Number.isFinite(number) ? Math.min(most, Math.max(least, number)) : previous;
  }

  function submit(event: SubmitEvent) {
    event.preventDefault();
    if (!settings) return;
    const { size, margins } = settings.page;
    const next = {
      top: typed('top', margins.top, 0, 50),
      right: typed('right', margins.right, 0, 50),
      bottom: typed('bottom', margins.bottom, 0, 50),
      left: typed('left', margins.left, 0, 50),
    };
    let turned = size;
    if (paper !== opened.paper || landscape !== opened.landscape) {
      const [short, long] =
        paper === CUSTOM
          ? [Math.min(size.width_mm, size.height_mm), Math.max(size.width_mm, size.height_mm)]
          : PAPERS[paper];
      turned = landscape ? { width_mm: long, height_mm: short } : { width_mm: short, height_mm: long };
    }
    const sideChanged = next.left !== margins.left || next.right !== margins.right;
    open = false;
    onapply({
      ...settings,
      page: {
        ...settings.page,
        size: turned,
        margins: next,
        // A mirrored left margin would no longer match the one just typed.
        even_left: sideChanged ? null : settings.page.even_left,
      },
      staff: { ...settings.staff, space_mm: typed('staff', settings.staff.space_mm, 0.5, 4) },
    });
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
        <div class="heading">
          <Dialog.Title class="title">{m.layout_title()}</Dialog.Title>
          <Dialog.Description class="description">{label}</Dialog.Description>
        </div>

        <div class="fields">
          <div class="field wide">
            <span class="label" id="layout-paper">{m.layout_paper()}</span>
            <div class="inline">
              <Select.Root type="single" bind:value={paper}>
                <Select.Trigger class="select" aria-labelledby="layout-paper">
                  {papers.find(([value]) => value === paper)?.[1]}<Icon name="down" size={16} />
                </Select.Trigger>
                <Select.Portal>
                  <Select.Content class="menu listbox" sideOffset={6}>
                    <Select.Viewport>
                      {#each papers as [value, name] (value)}
                        <Select.Item {value} label={name} class="menu-item">{name}</Select.Item>
                      {/each}
                    </Select.Viewport>
                  </Select.Content>
                </Select.Portal>
              </Select.Root>
              <ToggleGroup.Root
                type="single"
                class="orientation"
                value={landscape ? 'landscape' : 'portrait'}
                onValueChange={(chosen: string) => {
                  if (chosen) landscape = chosen === 'landscape';
                }}
              >
                <ToggleGroup.Item value="portrait" class="turn" aria-label={m.layout_portrait()}>
                  <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                    <rect x="6" y="3.5" width="8" height="13" rx="1" />
                  </svg>
                </ToggleGroup.Item>
                <ToggleGroup.Item value="landscape" class="turn" aria-label={m.layout_landscape()}>
                  <svg width="16" height="16" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.5" aria-hidden="true">
                    <rect x="3.5" y="6" width="13" height="8" rx="1" />
                  </svg>
                </ToggleGroup.Item>
              </ToggleGroup.Root>
            </div>
          </div>

          <div class="field wide" role="group" aria-labelledby="layout-margins">
            <span class="label" id="layout-margins">{m.layout_margins()}</span>
            <div class="sides">
              {#each SIDES as side (side)}
                <label class="side">
                  <span class="label">{SIDE_NAMES[side]()}</span>
                  <input type="text" inputmode="decimal" bind:value={texts[side]} onkeydown={guardComposing} />
                </label>
              {/each}
            </div>
          </div>

          <label class="field">
            <span class="label">{m.layout_staff()}</span>
            <input type="text" inputmode="decimal" bind:value={texts.staff} onkeydown={guardComposing} />
          </label>
        </div>

        <div class="actions">
          <Dialog.Close type="button" class="button quiet">{m.layout_cancel()}</Dialog.Close>
          <button type="submit" class="button primary">
            {m.layout_ok()}
            <Keys keys={['↵']} />
          </button>
        </div>
      </form>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<style>
  /* .scrim, .sheet-dialog and the .actions/.button rules live in app.css,
     shared with every sheet dialog; the title, description, select, listbox
     and orientation rules come from NewScoreDialog. */
  form {
    display: flex;
    flex-direction: column;
    gap: var(--space-6);
  }

  .heading {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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

  .wide {
    grid-column: 1 / -1;
  }

  .label {
    font-size: 11px;
    color: var(--muted);
  }

  .inline {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }

  .sides {
    display: grid;
    grid-template-columns: repeat(4, minmax(0, 1fr));
    gap: var(--space-3);
  }

  .side {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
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

  @media (max-width: 480px) {
    .fields {
      grid-template-columns: minmax(0, 1fr);
    }

    .sides {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }
</style>
