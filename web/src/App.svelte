<script lang="ts">
  import PageView from './components/PageView.svelte';
  import { open, type Otofu } from './lib/engine';
  import { key, type FontSpec, type Hit, type Page } from './lib/drawlist';
  import {
    accidentalFor,
    after,
    fraction,
    isNote,
    named,
    spelled,
    stepsFor,
    valueFor,
    HEADS,
    STEMS,
    type Changed,
    type Command,
    type Insertion,
    type NoteValue,
    type Reading,
    type Spot,
  } from './lib/commands';

  let engine: Otofu | null = $state(null);
  let fonts: FontSpec[] = $state([]);
  let family = $state('serif');
  let capHeight = $state(0.7);
  let page: Page | null = $state(null);
  let index = $state(0);
  let pages = $state(0);
  let zoom = $state(4);
  // A selection is view state, so it lives here rather than in the engine.
  let selected: Set<string> = $state(new Set());
  // What the selection is, which the engine is asked rather than worked out
  // from the role: a click on an accidental and a click on the notehead both
  // name the note, and only the engine knows that.
  let reading: Reading | null = $state(null);
  let note: number | null = $state(null);
  // The chord an edit that takes one is sent to: a note names the chord it is
  // one of, and a click on a stem or a beam names the chord itself.
  let chord: number | null = $state(null);
  let role = $state('');
  let undoable = $state(false);
  let redoable = $state(false);
  // What a click puts in, or nothing where a click selects instead. Entering
  // notes is a mode because the two gestures are the same gesture: a click on
  // an empty space cannot both select what is not there and leave the score
  // alone.
  let entering: NoteValue | '' = $state('');
  // The values worth entering, which is not every value the model knows.
  const ENTERABLE: NoteValue[] = ['Whole', 'Half', 'Quarter', 'Eighth', 'Sixteenth'];
  let status = $state('Open a document written by `otofu save`.');

  async function pick(event: Event) {
    const file = (event.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    status = `Opening ${file.name}…`;
    try {
      const opened = await open(await file.text());
      engine = opened.engine;
      family = opened.family;
      capHeight = opened.capHeight;
      fonts = JSON.parse(engine.fonts());
      pages = engine.pageCount();
      clearSelection();
      show(0);
      status = `${file.name}, ${pages} page${pages === 1 ? '' : 's'}`;
    } catch (error) {
      engine = null;
      page = null;
      status = `${error}`;
    }
  }

  function show(wanted: number) {
    if (!engine || wanted < 0 || wanted >= pages) return;
    const drawn = engine.draw(wanted);
    if (!drawn) return;
    index = wanted;
    page = JSON.parse(drawn);
  }

  // A click goes to the engine rather than to whatever the DOM has on top: a
  // slur drawn over a note would otherwise answer for the note. The boxes the
  // engine keeps are ink, so the padding is added here, where the zoom is
  // known: three screen pixels, whatever the page is drawn at.
  function pickAt(x: number, y: number) {
    if (!engine) return;
    if (entering) {
      place(x, y, entering);
      return;
    }
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) {
      clearSelection();
      status = 'nothing there';
      return;
    }
    const hit: Hit = JSON.parse(answer);
    const source = key(hit.source);
    // Every piece of ink drawn for that one thing carries the same source, so
    // one class colours all of them and nothing is drawn again.
    selected = source ? new Set([source]) : new Set();
    // The engine answers nothing for a kind it has no reading for, so this
    // asks what was selected and what may be edited in one call.
    const what = engine.read(hit.source.id);
    reading = what ? JSON.parse(what) : null;
    note = reading && isNote(reading) ? hit.source.id : null;
    chord = reading ? (isNote(reading) ? reading.Note.chord : hit.source.id) : null;
    role = hit.role;
    describe();
  }

  function clearSelection() {
    selected = new Set();
    reading = null;
    note = null;
    chord = null;
    role = '';
  }

  /// What the status line says about the selection: what was clicked on, and
  /// what the engine says it is.
  function describe() {
    if (!reading) {
      status = role;
      return;
    }
    const what = isNote(reading)
      ? spelled(reading.Note.placement)
      : `${named(reading.Chord.duration)}, stem ${reading.Chord.stem.toLowerCase()}`;
    status = `${role} — ${what}`;
  }

  /// Puts a note where the click fell.
  ///
  /// Nothing is hit-tested: in this mode the click is about where the point is
  /// rather than about what is drawn there, which is the other half of what a
  /// click means and the reason the engine answers both separately.
  function place(x: number, y: number, value: NoteValue) {
    if (!engine) return;
    const found = engine.spot(index, x, y);
    if (!found) {
      status = 'nothing there';
      return;
    }
    const spot: Spot = JSON.parse(found);
    const written = engine.pitchAt(JSON.stringify(spot));
    const going = engine.insertion(JSON.stringify(spot));
    if (!written || !going) {
      status = 'nothing there';
      return;
    }
    const at: Insertion = JSON.parse(going);
    // The engine mints the ids when the event goes in and an edit answers only
    // which pages differ, so there is nothing to select afterwards.
    clearSelection();
    status = `${value.toLowerCase()} at ${fraction(at.onset)}`;
    edit([
      {
        InsertEvent: {
          voice: at.voice,
          after: at.after,
          event: {
            Chord: {
              duration: { Written: { value } },
              notes: [{ placement: { Pitched: JSON.parse(written) } }],
            },
          },
        },
      },
    ]);
  }

  /// Sends a batch and draws again only what it says differs.
  function edit(commands: Command[]) {
    if (!engine) return;
    try {
      settle(JSON.parse(engine.apply(JSON.stringify(commands))));
    } catch (error) {
      status = `${error}`;
    }
  }

  function settle(changed: Changed) {
    pages = changed.pages;
    if (index >= pages) {
      index = pages - 1;
    }
    if (changed.redraw.includes(index)) {
      show(index);
    }
    undoable = engine?.canUndo() ?? false;
    redoable = engine?.canRedo() ?? false;
    // The id survives an edit and an undo alike, so the selection stands; what
    // it now reads as does not, and an undone step has to say so.
    const again = note ?? chord;
    if (engine && again !== null) {
      const what = engine.read(again);
      reading = what ? JSON.parse(what) : null;
      describe();
    }
  }

  function undo() {
    const changed = engine?.undo();
    if (changed) settle(JSON.parse(changed));
  }

  function redo() {
    const changed = engine?.redo();
    if (changed) settle(JSON.parse(changed));
  }

  function typed(event: KeyboardEvent) {
    if (!engine) return;
    // The window hears every key, including the ones meant for the controls in
    // the header: an arrow over the entry menu would otherwise change the
    // option and move a note at once.
    if ((event.target as HTMLElement | null)?.closest('input, select, textarea')) return;

    const undoing = (event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'z';
    if (undoing) {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
      return;
    }

    if (chord !== null) {
      const value = valueFor(event.key);
      if (value !== undefined) {
        event.preventDefault();
        edit([{ SetDuration: { event: chord, duration: { Written: { value } } } }]);
        return;
      }
      if (event.key === 't') {
        event.preventDefault();
        turn(chord);
        return;
      }
    }

    if (note === null) return;
    const steps = stepsFor(event.key);
    if (steps !== 0) {
      event.preventDefault();
      move(note, steps);
      return;
    }
    if (event.key === 'h' && reading && isNote(reading)) {
      event.preventDefault();
      edit([{ SetNotehead: { note, head: after(HEADS, reading.Note.head) } }]);
      return;
    }
    const accidental = accidentalFor(event.key);
    if (accidental === undefined) return;
    event.preventDefault();
    edit([{ SetAccidental: { note, accidental } }]);
  }

  /// Takes a chord's stem round to the next direction. Which one it is on now
  /// is the engine's to say, since a note selection reads the note.
  function turn(chord: number) {
    const what = engine?.read(chord);
    if (!what) return;
    const held: Reading = JSON.parse(what);
    if (isNote(held)) return;
    edit([{ SetStem: { chord, stem: after(STEMS, held.Chord.stem) } }]);
  }

  /// Moves a note by lines and spaces. Where it lands is the engine's to
  /// spell, since the key in force may have been set several measures back.
  function move(note: number, steps: number) {
    const placement = engine?.stepped(note, steps);
    if (!placement) return;
    // What is printed beside a note does not follow it: a written sharp on a
    // note now a step higher spells something nobody asked for. Both go in one
    // batch, so one undo puts the note back where it was and unprinted.
    edit([
      { SetPlacement: { note, placement: JSON.parse(placement) } },
      { SetAccidental: { note, accidental: null } },
    ]);
  }
</script>

<svelte:window onkeydown={typed} />

<header>
  <input type="file" accept=".otofu,.json" onchange={pick} />
  {#if pages > 1}
    <button onclick={() => show(index - 1)} disabled={index === 0}>‹</button>
    <span>{index + 1} / {pages}</span>
    <button onclick={() => show(index + 1)} disabled={index + 1 === pages}>›</button>
  {/if}
  <label>
    zoom
    <input type="range" min="1" max="12" step="0.5" bind:value={zoom} />
  </label>
  <label>
    enter
    <select bind:value={entering} onchange={clearSelection}>
      <option value="">off</option>
      {#each ENTERABLE as value (value)}
        <option {value}>{value.toLowerCase()}</option>
      {/each}
    </select>
  </label>
  <button onclick={undo} disabled={!undoable}>undo</button>
  <button onclick={redo} disabled={!redoable}>redo</button>
  <span class="status">{status}</span>
  {#if entering}
    <span class="hint">a click puts a {entering.toLowerCase()} note in</span>
  {:else if note !== null}
    <span class="hint">
      ↑ ↓ move it; s, f, n an accidental; h a notehead; t a stem; 1 2 4 8 a
      duration
    </span>
  {:else if chord !== null}
    <span class="hint">t turns the stem; 1 2 4 8 set the duration</span>
  {/if}
</header>

<main>
  {#if page}
    <PageView {page} {fonts} {family} {capHeight} {selected} {zoom} onpick={pickAt} />
  {/if}
</main>

<style>
  header {
    display: flex;
    gap: 0.75rem;
    align-items: center;
    padding: 0.6rem 1rem;
    border-bottom: 1px solid #ddd;
    position: sticky;
    top: 0;
    background: #fff;
  }

  .status {
    color: #666;
  }

  .hint {
    color: #999;
    margin-left: auto;
  }

  main {
    display: flex;
    justify-content: center;
    padding: 1.5rem;
  }
</style>
