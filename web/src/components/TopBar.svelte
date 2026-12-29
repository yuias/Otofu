<script lang="ts" module>
  /// What the zoom can follow instead of a number.
  export type Fit = 'width' | 'page';
</script>

<script lang="ts">
  import { DropdownMenu, Menubar } from 'bits-ui';
  import { m } from '../paraglide/messages.js';
  import { keysFor } from '../lib/shortcuts';
  import { focusPage } from '../lib/focus';
  import { PAPERS, type Paper } from '../lib/paper';
  import { NAMES, type NamesChoice } from '../lib/names';
  import { QUARTER_FORMS, type QuarterForm } from '../lib/quarter-form';
  import type { FormatInfo } from '../lib/commands';
  import Icon, { type IconName } from './Icon.svelte';
  import Tip from './Tip.svelte';

  let {
    opened,
    ready,
    undoable,
    redoable,
    formats,
    index,
    pages,
    percent,
    fit,
    onnew,
    onopen,
    onimport,
    onexport,
    onexportmxl,
    onexportpdf,
    onsave,
    oninfo,
    onlayout,
    oninstruments,
    onprint,
    onundo,
    onredo,
    selectable,
    onselectall,
    onimportmidi,
    onquantisation,
    keyboardOffered,
    keyboardOn,
    onkeyboard,
    onpage,
    onzoom,
    onzoomto,
    views,
    viewKey,
    onview,
    paper,
    onpaper,
    names,
    onnames,
    quarterForm,
    onquarterform,
  }: {
    /// The document's file name, or nothing before one is open.
    opened: string | null;
    ready: boolean;
    undoable: boolean;
    redoable: boolean;
    /// The formats this build reads. A menu for one that is absent is not
    /// shown.
    formats: FormatInfo[];
    index: number;
    pages: number;
    /// The zoom against the page's printed size.
    percent: number;
    fit: Fit | null;
    onnew: () => void;
    onopen: () => void;
    onimport: () => void;
    /// Downloads the open document as MusicXML.
    onexport: () => void;
    onexportmxl: () => void;
    /// Downloads the open document as a PDF.
    onexportpdf: () => void;
    onsave: () => void;
    oninfo: () => void;
    /// Opens the Page Layout dialog on the settings of the view shown.
    onlayout: () => void;
    /// Opens or closes the panel of instruments.
    oninstruments: () => void;
    /// Prints the view shown through the browser.
    onprint: () => void;
    onundo: () => void;
    onredo: () => void;
    /// Whether bars can be selected: not while entering.
    selectable: boolean;
    onselectall: () => void;
    /// Opens a file picker limited to MIDI, always showing the Import MIDI
    /// File Options dialog even when "Don't show this during File Open" is
    /// on — the one path back to that checkbox once it is ticked.
    onimportmidi: () => void;
    /// Opens the Quantization Settings dialog, shared with MIDI import's own
    /// Quant Settings button — Finale's MIDI/Audio menu, named "MIDI" here
    /// since there is no audio menu to share it with.
    onquantisation: () => void;
    /// Whether this browser has Web MIDI. The item is absent where it has not.
    keyboardOffered: boolean;
    keyboardOn: boolean;
    onkeyboard: () => void;
    onpage: (index: number) => void;
    /// Steps the zoom in or out.
    onzoom: (direction: -1 | 1) => void;
    /// Sets the zoom to a fit, or to a percentage of the printed size.
    onzoomto: (to: Fit | number) => void;
    /// The full score and each part, as the picker offers them. A key is
    /// `'score'` or the part's id.
    views: { key: string; label: string }[];
    viewKey: string;
    onview: (key: string) => void;
    /// The colour the page is shown on.
    paper: Paper;
    onpaper: (paper: Paper) => void;
    /// The language the names of instruments are put into a score in.
    names: NamesChoice;
    onnames: (names: NamesChoice) => void;
    /// The signs quarter tones get in a score that does not say.
    quarterForm: QuarterForm;
    onquarterform: (form: QuarterForm) => void;
  } = $props();

  const PAPER_NAMES: Record<Paper, () => string> = {
    neutral: m.paper_neutral,
    warm: m.paper_warm,
    white: m.paper_white,
  };

  const readsMusicXml = $derived(formats.some((format) => format.reads.includes('musicxml')));
  const writesMusicXml = $derived(formats.some((format) => format.writes.includes('musicxml')));
  const hasMidi = $derived(formats.some((format) => format.id === 'midi'));

  const PERCENTS = [50, 75, 100, 150, 200];
  const chosen = $derived(fit ?? (PERCENTS.includes(percent) ? `${percent}` : ''));
</script>

{#snippet action(icon: IconName, label: string, disabled: boolean, run: () => void, keys: string[] = [])}
  <Tip {label} {keys}>
    {#snippet trigger(props)}
      <button {...props} class="icon" aria-label={label} {disabled} onclick={run}>
        <Icon name={icon} />
      </button>
    {/snippet}
  </Tip>
{/snippet}

{#snippet item(label: string, disabled: boolean, run: () => void, keys: string[] = [])}
  <!-- Run once the menu has closed and handed focus back, so a dialog the
       item opens is not closed again by that hand-back. -->
  <Menubar.Item class="menu-item" {disabled} onSelect={() => setTimeout(run)}>
    <span>{label}</span>
    {#if keys.length > 0}<span class="shortcut">{keys.join(' ')}</span>{/if}
  </Menubar.Item>
{/snippet}

<div class="bar">
  <div class="mark" aria-hidden="true"><Icon name="Eighth" size={16} /></div>

  <Menubar.Root class="menubar">
    <Menubar.Menu>
      <Menubar.Trigger class="menu-trigger">{m.menu_file()}</Menubar.Trigger>
      <Menubar.Portal>
        <Menubar.Content class="menu" align="start" sideOffset={6} onCloseAutoFocus={focusPage}>
          {@render item(m.menu_new(), false, onnew)}
          {@render item(m.menu_open(), false, onopen)}
          {#if readsMusicXml}
            <Menubar.Sub>
              <Menubar.SubTrigger class="menu-item">
                <span>{m.menu_import()}</span>
                <Icon name="right" size={14} />
              </Menubar.SubTrigger>
              <Menubar.SubContent class="menu">
                {@render item(m.menu_import_musicxml(), false, onimport)}
              </Menubar.SubContent>
            </Menubar.Sub>
          {/if}
          <Menubar.Sub>
            <Menubar.SubTrigger class="menu-item" disabled={!ready}>
              <span>{m.menu_export()}</span>
              <Icon name="right" size={14} />
            </Menubar.SubTrigger>
            <Menubar.SubContent class="menu">
              {#if writesMusicXml}
                {@render item(m.menu_export_musicxml(), !ready, onexport)}
                {@render item(m.menu_export_mxl(), !ready, onexportmxl)}
              {/if}
              {@render item(m.menu_export_pdf(), !ready, onexportpdf)}
            </Menubar.SubContent>
          </Menubar.Sub>
          {@render item(m.menu_save(), !ready, onsave, keysFor('save'))}
          {@render item(m.menu_instruments(), !ready, oninstruments)}
          {@render item(m.menu_file_info(), !ready, oninfo, keysFor('fileInfo'))}
          {@render item(m.menu_layout(), !ready, onlayout)}
          {@render item(m.menu_print(), !ready, onprint, keysFor('print'))}
        </Menubar.Content>
      </Menubar.Portal>
    </Menubar.Menu>
    <Menubar.Menu>
      <Menubar.Trigger class="menu-trigger">{m.menu_edit()}</Menubar.Trigger>
      <Menubar.Portal>
        <Menubar.Content class="menu" align="start" sideOffset={6} onCloseAutoFocus={focusPage}>
          {@render item(m.menu_undo(), !undoable, onundo, keysFor('undo'))}
          {@render item(m.menu_redo(), !redoable, onredo, keysFor('redo'))}
          <Menubar.Separator class="menu-separator" />
          {@render item(m.menu_select_all(), !selectable, onselectall, keysFor('selectAll'))}
        </Menubar.Content>
      </Menubar.Portal>
    </Menubar.Menu>
    {#if hasMidi || keyboardOffered}
      <Menubar.Menu>
        <Menubar.Trigger class="menu-trigger">{m.menu_midi()}</Menubar.Trigger>
        <Menubar.Portal>
          <Menubar.Content class="menu" align="start" sideOffset={6} onCloseAutoFocus={focusPage}>
            {#if hasMidi}
              {@render item(m.menu_import_midi(), false, onimportmidi)}
              {@render item(m.menu_quantisation(), false, onquantisation)}
            {/if}
            {#if hasMidi && keyboardOffered}
              <Menubar.Separator class="menu-separator" />
            {/if}
            {#if keyboardOffered}
              <!-- Run after the menu has closed, as `item` does. -->
              <Menubar.CheckboxItem
                class="menu-item"
                checked={keyboardOn}
                onCheckedChange={() => setTimeout(onkeyboard)}
              >
                {#snippet children({ checked })}
                  <span>{m.menu_midi_keyboard()}</span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </Menubar.CheckboxItem>
            {/if}
          </Menubar.Content>
        </Menubar.Portal>
      </Menubar.Menu>
    {/if}
    <Menubar.Menu>
      <Menubar.Trigger class="menu-trigger">{m.menu_view()}</Menubar.Trigger>
      <Menubar.Portal>
        <Menubar.Content class="menu" align="start" sideOffset={6} onCloseAutoFocus={focusPage}>
          <Menubar.RadioGroup
            value={paper}
            onValueChange={(chosen: string) => {
              if (chosen) onpaper(chosen as Paper);
            }}
          >
            <Menubar.GroupHeading class="menu-heading">{m.paper_colour()}</Menubar.GroupHeading>
            {#each PAPERS as each (each)}
              <Menubar.RadioItem value={each} class="menu-item">
                {#snippet children({ checked })}
                  <span class="swatch-row">
                    <span class="swatch swatch-{each}"></span>
                    {PAPER_NAMES[each]()}
                  </span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </Menubar.RadioItem>
            {/each}
          </Menubar.RadioGroup>
          <Menubar.Separator class="menu-separator" />
          <Menubar.RadioGroup
            value={names}
            onValueChange={(chosen: string) => {
              if (chosen) onnames(chosen as NamesChoice);
            }}
          >
            <Menubar.GroupHeading class="menu-heading">{m.names_language()}</Menubar.GroupHeading>
            {#each NAMES as [choice, label] (choice)}
              <Menubar.RadioItem value={choice} class="menu-item">
                {#snippet children({ checked })}
                  <span>{label()}</span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </Menubar.RadioItem>
            {/each}
          </Menubar.RadioGroup>
          <Menubar.Separator class="menu-separator" />
          <Menubar.RadioGroup
            value={quarterForm}
            onValueChange={(chosen: string) => {
              if (chosen) onquarterform(chosen as QuarterForm);
            }}
          >
            <Menubar.GroupHeading class="menu-heading">{m.prefs_quarter_form()}</Menubar.GroupHeading>
            {#each QUARTER_FORMS as [choice, label, signs] (choice)}
              <Menubar.RadioItem value={choice} class="menu-item signs-item" aria-label={label()}>
                {#snippet children({ checked })}
                  <!-- Placed by their baseline, in staff spaces: the font's own
                       line box is far taller than a sign. -->
                  <svg class="quarter-signs" viewBox="-0.2 -2.4 8 4.7" aria-hidden="true">
                    {#each signs as [sign, x] (sign)}<text {x}>{sign}</text>{/each}
                  </svg>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </Menubar.RadioItem>
            {/each}
          </Menubar.RadioGroup>
        </Menubar.Content>
      </Menubar.Portal>
    </Menubar.Menu>
  </Menubar.Root>

  <span class="opened">{opened ?? ''}</span>

  <!-- A one-part score has nothing to pick between: its part view would only
       gather every bar into one rest. Parts taken out while one is shown can
       leave that view of the only part, to be left here. -->
  {#if ready && (views.length > 2 || viewKey !== 'score')}
    <DropdownMenu.Root>
      <DropdownMenu.Trigger class="number zoom view" aria-label={m.bar_view()}>
        {views.find((each) => each.key === viewKey)?.label}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="menu" align="end" sideOffset={6} onCloseAutoFocus={focusPage}>
          <DropdownMenu.RadioGroup
            value={viewKey}
            onValueChange={(value: string) => {
              if (value) onview(value);
            }}
          >
            {#each views as each (each.key)}
              <DropdownMenu.RadioItem value={each.key} class="menu-item">
                {#snippet children({ checked })}
                  <span>{each.label}</span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </DropdownMenu.RadioItem>
            {/each}
          </DropdownMenu.RadioGroup>
          <DropdownMenu.Separator class="menu-separator" />
          <!-- Run once the menu has closed, as `item` does. -->
          <DropdownMenu.Item class="menu-item" onSelect={() => setTimeout(oninstruments)}>
            <span>{m.menu_instruments()}</span>
          </DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
    <div class="divider"></div>
  {/if}

  {@render action('undo', m.bar_undo(), !undoable, onundo, keysFor('undo'))}
  {@render action('redo', m.bar_redo(), !redoable, onredo, keysFor('redo'))}

  {#if ready}
    <div class="divider"></div>
    {@render action('left', m.bar_previous_page(), index === 0, () => onpage(index - 1))}
    <span class="number" aria-label={m.bar_page({ index: index + 1, count: pages })}>
      {index + 1} / {pages}
    </span>
    {@render action('right', m.bar_next_page(), index + 1 >= pages, () => onpage(index + 1))}
    <div class="divider"></div>
    {@render action('minus', m.bar_zoom_out(), false, () => onzoom(-1))}
    <DropdownMenu.Root>
      <DropdownMenu.Trigger class="number zoom" aria-label={m.bar_zoom()}>
        {percent}%
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content class="menu" align="end" sideOffset={6} onCloseAutoFocus={focusPage}>
          <DropdownMenu.RadioGroup
            value={chosen}
            onValueChange={(value: string) => {
              if (value === 'width' || value === 'page') onzoomto(value);
              else if (value) onzoomto(Number(value));
            }}
          >
            {#each [['width', m.zoom_fit_width()], ['page', m.zoom_fit_page()]] as [value, label] (value)}
              <DropdownMenu.RadioItem {value} class="menu-item">
                {#snippet children({ checked })}
                  <span>{label}</span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </DropdownMenu.RadioItem>
            {/each}
            <DropdownMenu.Separator class="menu-separator" />
            {#each PERCENTS as each (each)}
              <DropdownMenu.RadioItem value={`${each}`} class="menu-item">
                {#snippet children({ checked })}
                  <span>{each === 100 ? m.zoom_actual({ percent: each }) : `${each}%`}</span>
                  {#if checked}<Icon name="check" size={14} />{/if}
                {/snippet}
              </DropdownMenu.RadioItem>
            {/each}
          </DropdownMenu.RadioGroup>
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
    {@render action('plus', m.bar_zoom_in(), false, () => onzoom(1))}
  {/if}
</div>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    height: var(--bar-height);
    padding: 0 10px 0 12px;
    box-sizing: border-box;
    background: var(--surface);
    border-bottom: 1px solid var(--border);
  }

  .mark {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    margin-right: var(--space-4);
    border-radius: var(--radius-md);
    background: var(--text);
    color: var(--surface);
  }

  .bar :global(.menubar) {
    display: flex;
    gap: var(--space-1);
  }

  .bar :global(.menu-trigger) {
    height: var(--control-height);
    padding: 0 10px;
    border: none;
    border-radius: var(--radius-md);
    background: none;
    cursor: pointer;
  }

  .bar :global(.menu-trigger:hover),
  .bar :global(.menu-trigger[data-state='open']) {
    background: var(--item-hover);
  }

  .opened {
    flex-grow: 1;
    text-align: center;
    color: var(--muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .icon,
  .bar :global(.zoom) {
    display: flex;
    align-items: center;
    justify-content: center;
    height: var(--control-height);
    border: none;
    border-radius: var(--radius-md);
    background: none;
    cursor: pointer;
  }

  .icon {
    width: var(--control-height);
  }

  .bar :global(.view) {
    max-width: 220px;
    padding: 0 10px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .icon:hover:enabled,
  .bar :global(.zoom:hover),
  .bar :global(.zoom[data-state='open']) {
    background: var(--item-hover);
  }

  .icon:disabled {
    color: var(--faint);
    cursor: default;
  }

  .number,
  .bar :global(.number) {
    min-width: 48px;
    text-align: center;
    font-variant-numeric: tabular-nums;
  }

  .divider {
    width: 1px;
    height: 20px;
    margin: 0 var(--space-3);
    background: var(--border);
  }
</style>
