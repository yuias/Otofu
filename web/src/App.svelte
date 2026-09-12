<script lang="ts">
  import PageView from './components/PageView.svelte';
  import { open, type Otofu } from './lib/engine';
  import { key, type FontSpec, type Hit, type Page, type Source } from './lib/drawlist';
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
    type Duration,
    type Insertion,
    type NotePlacement,
    type NoteValue,
    type Reading,
    type Spot,
  } from './lib/commands';

  /// One thing the selection holds: the ink it colours, the id it was read
  /// from, what was clicked on, and what the engine says it is.
  type Picked = { key: string; id: number; role: string; reading: Reading | null };

  type Box = { left: number; top: number; right: number; bottom: number };

  let engine: Otofu | null = $state(null);
  let fonts: FontSpec[] = $state([]);
  let family = $state('serif');
  let capHeight = $state(0.7);
  let page: Page | null = $state(null);
  let index = $state(0);
  let pages = $state(0);
  let zoom = $state(4);
  let opened = $state('score.otofu');
  // A selection is view state, so it lives here rather than in the engine. It
  // is a list rather than a set of keys because what each entry is has to be
  // asked of the engine, and a set would have nowhere to keep the answers.
  let picks: Picked[] = $state([]);
  let hovered: string | undefined = $state(undefined);
  let undoable = $state(false);
  let redoable = $state(false);
  // What a click puts in, or nothing where a click selects instead. Entering
  // notes is a mode because the two gestures are the same gesture: a click on
  // an empty space cannot both select what is not there and leave the score
  // alone.
  let entering: NoteValue | '' = $state('');
  // The values worth entering, which is not every value the model knows.
  const ENTERABLE: NoteValue[] = ['Whole', 'Half', 'Quarter', 'Eighth', 'Sixteenth'];
  // Which voice a new note joins, or nothing to let the engine take the
  // measure's own — which is what a bar whose only voice is numbered two
  // wants, and what a single-voice score wants everywhere.
  let voice: number | '' = $state('');
  const VOICES = [1, 2, 3, 4];
  let status = $state('Open a document written by `otofu save`.');

  // Every piece of ink drawn for one thing carries the same source, so one
  // class colours all of them and nothing is drawn again.
  const selected = $derived(new Set(picks.map((pick) => pick.key)));
  const notes = $derived(
    picks.filter((pick) => pick.reading && isNote(pick.reading)).map((pick) => pick.id),
  );
  // One chord however many of its notes are held: two notes of a chord are one
  // stem and one duration, not two commands that undo separately.
  const chords = $derived([
    ...new Set(picks.map(chordOf).filter((id): id is number => id !== null)),
  ]);

  function chordOf(pick: Picked): number | null {
    if (!pick.reading) return null;
    return isNote(pick.reading) ? pick.reading.Note.chord : pick.id;
  }

  async function choose(event: Event) {
    const file = (event.currentTarget as HTMLInputElement).files?.[0];
    if (!file) return;
    status = `Opening ${file.name}…`;
    try {
      const started = await open(await file.text());
      engine = started.engine;
      family = started.family;
      capHeight = started.capHeight;
      opened = file.name;
      fonts = JSON.parse(engine.fonts());
      pages = engine.pageCount();
      picks = [];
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

  /// What the engine says a source is, gathered with what named it.
  function held(source: Source, role: string): Picked {
    return {
      key: key(source) ?? `${source.id}.${source.nth}`,
      id: source.id,
      role,
      reading: readingOf(source.id),
    };
  }

  function readingOf(id: number): Reading | null {
    const what = engine?.read(id);
    return what ? JSON.parse(what) : null;
  }

  // A click goes to the engine rather than to whatever the DOM has on top: a
  // slur drawn over a note would otherwise answer for the note. The boxes the
  // engine keeps are ink, so the padding is added here, where the zoom is
  // known: three screen pixels, whatever the page is drawn at.
  function pickAt(x: number, y: number, additive: boolean) {
    if (!engine) return;
    if (entering) {
      place(x, y, entering);
      return;
    }
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) {
      // A miss with shift down is a miss, not a reason to drop what is held.
      if (!additive) picks = [];
      status = 'nothing there';
      return;
    }
    const hit: Hit = JSON.parse(answer);
    const found = held(hit.source, hit.role);
    if (!additive) {
      picks = [found];
    } else if (selected.has(found.key)) {
      picks = picks.filter((pick) => pick.key !== found.key);
    } else {
      picks = [...picks, found];
    }
    describe();
  }

  /// What a sweep gathered.
  ///
  /// Every piece of ink the box holds whole is asked about, so a box over two
  /// chords answers their notes and the chords alike. That is what makes an
  /// accidental and a stem both reachable from the one gesture.
  function sweepIn(box: Box, additive: boolean) {
    if (!engine || entering) return;
    const gathered: Hit[] = JSON.parse(
      engine.within(index, box.left, box.top, box.right, box.bottom),
    );
    const gathering = additive ? [...picks] : [];
    const seen = new Set(gathering.map((pick) => pick.key));
    for (const hit of gathered) {
      const found = held(hit.source, hit.role);
      if (seen.has(found.key)) continue;
      seen.add(found.key);
      gathering.push(found);
    }
    picks = gathering;
    describe();
  }

  // A hover is a call for every pointer move, so it is held to one a frame.
  // Nothing is drawn again either way: the colour is a class on ink already
  // there.
  let pending = 0;
  function hoverAt(x: number, y: number) {
    if (!engine || pending) return;
    pending = requestAnimationFrame(() => {
      pending = 0;
      const answer = x < 0 ? null : engine?.hit(index, x, y, 3 / zoom);
      hovered = answer ? key((JSON.parse(answer) as Hit).source) : undefined;
    });
  }

  /// What the status line says about the selection.
  function describe() {
    if (picks.length === 0) {
      status = 'nothing there';
      return;
    }
    if (picks.length > 1) {
      status = `${picks.length} selected`;
      return;
    }
    const only = picks[0];
    if (!only.reading) {
      status = only.role;
      return;
    }
    const what = isNote(only.reading)
      ? spelled(only.reading.Note.placement)
      : `${named(only.reading.Chord.duration)}, stem ${only.reading.Chord.stem.toLowerCase()}`;
    status = `${only.role} — ${what}`;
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
    const written = engine.placementAt(JSON.stringify(spot));
    const going = engine.insertion(JSON.stringify(spot), voice === '' ? undefined : voice);
    if (!written || !going) {
      status = 'nothing there';
      return;
    }
    const at: Insertion = JSON.parse(going);
    const changed = edit([
      {
        InsertEvent: {
          voice: at.voice,
          after: at.after,
          event: {
            Chord: {
              duration: { Written: { value } },
              notes: [{ placement: JSON.parse(written) as NotePlacement }],
            },
          },
        },
      },
    ]);
    if (!changed) return;
    // The note that just went in is what the next gesture is about, so it is
    // selected: a run of notes can be stepped or respelled without clicking
    // each one again. Every piece of a note's ink carries the note itself,
    // and a notehead is the first of them.
    picks = changed.added
      .map((id) => ({ key: `${id}.0`, id, role: 'Notehead', reading: readingOf(id) }))
      .filter((pick) => pick.reading !== null && isNote(pick.reading));
    status = `${value.toLowerCase()} at ${fraction(at.onset)}`;
  }

  /// Sends a batch and draws again only what it says differs.
  ///
  /// A gesture over a selection is one batch, so one undo puts all of it back.
  function edit(commands: Command[]): Changed | null {
    if (!engine || commands.length === 0) return null;
    try {
      const changed: Changed = JSON.parse(engine.apply(JSON.stringify(commands)));
      settle(changed);
      return changed;
    } catch (error) {
      status = `${error}`;
      return null;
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
    // The ids survive an edit and an undo alike, so the selection stands; what
    // they now read as does not, and an undone step has to say so.
    picks = picks.map((pick) => ({ ...pick, reading: readingOf(pick.id) }));
    describe();
  }

  function undo() {
    const changed = engine?.undo();
    if (changed) settle(JSON.parse(changed));
  }

  function redo() {
    const changed = engine?.redo();
    if (changed) settle(JSON.parse(changed));
  }

  /// Hands the document to the reader as a file.
  ///
  /// Which side writes it down is where the web build and Tauri part company:
  /// a browser can only offer a download, and Tauri will write over the file
  /// it opened.
  function save() {
    if (!engine) return;
    const url = URL.createObjectURL(new Blob([engine.save()], { type: 'application/json' }));
    const link = document.createElement('a');
    link.href = url;
    link.download = opened;
    link.click();
    URL.revokeObjectURL(url);
    status = `saved as ${opened}`;
  }

  function typed(event: KeyboardEvent) {
    if (!engine) return;
    // The window hears every key, including the ones meant for the controls in
    // the header: an arrow over the entry menu would otherwise change the
    // option and move a note at once.
    if ((event.target as HTMLElement | null)?.closest('input, select, textarea')) return;

    const chorded = event.ctrlKey || event.metaKey;
    if (chorded && event.key.toLowerCase() === 'z') {
      event.preventDefault();
      if (event.shiftKey) redo();
      else undo();
      return;
    }
    if (chorded && event.key.toLowerCase() === 's') {
      event.preventDefault();
      save();
      return;
    }

    if (chords.length > 0) {
      const value = valueFor(event.key);
      if (value !== undefined) {
        event.preventDefault();
        edit(
          chords.map((chord) => ({
            SetDuration: { event: chord, duration: { Written: { value } } },
          })),
        );
        return;
      }
      if (event.key === 't') {
        event.preventDefault();
        turn();
        return;
      }
      if (event.key === '.') {
        event.preventDefault();
        dot();
        return;
      }
    }

    if (notes.length === 0) return;
    const steps = stepsFor(event.key);
    if (steps !== 0) {
      event.preventDefault();
      move(steps);
      return;
    }
    if (event.key === 'h') {
      event.preventDefault();
      shape();
      return;
    }
    const accidental = accidentalFor(event.key);
    if (accidental === undefined) return;
    event.preventDefault();
    edit(notes.map((note) => ({ SetAccidental: { note, accidental } })));
  }

  /// Moves every selected note by lines and spaces. Where each lands is the
  /// engine's to spell, since the key in force may have been set several
  /// measures back and two notes may stand under different ones.
  function move(steps: number) {
    const commands: Command[] = [];
    for (const note of notes) {
      const placement = engine?.stepped(note, steps);
      if (!placement) continue;
      // What is printed beside a note does not follow it: a written sharp on a
      // note now a step higher spells something nobody asked for. Both go in
      // one batch, so one undo puts the note back where it was and unprinted.
      commands.push({ SetPlacement: { note, placement: JSON.parse(placement) } });
      commands.push({ SetAccidental: { note, accidental: null } });
    }
    edit(commands);
  }

  /// Dots every selected chord, or takes the dot off where the first of them
  /// already has one — the same rule as the stem, for the same reason.
  ///
  /// One dot and no more. A double dot is rare enough that it belongs with the
  /// panel that will set a tuplet, and a key that cycles 0, 1, 2 makes the
  /// common case cost two presses.
  function dot() {
    const first = readingOf(chords[0]);
    if (!first || isNote(first) || !written(first.Chord.duration)) return;
    const dots = written(first.Chord.duration)?.dots ? 0 : 1;
    const commands: Command[] = [];
    for (const chord of chords) {
      const what = readingOf(chord);
      if (!what || isNote(what)) continue;
      // A whole-measure rest and a captured length have no value to dot.
      const value = written(what.Chord.duration);
      if (!value) continue;
      commands.push({ SetDuration: { event: chord, duration: { Written: { ...value, dots } } } });
    }
    edit(commands);
  }

  function written(duration: Duration) {
    return typeof duration === 'object' && 'Written' in duration ? duration.Written : null;
  }

  /// Takes every selected chord's stem round to the next direction, all to the
  /// one the first of them leaves. Cycling each from its own would scatter a
  /// selection rather than settle it.
  function turn() {
    const first = readingOf(chords[0]);
    if (!first || isNote(first)) return;
    const stem = after(STEMS, first.Chord.stem);
    edit(chords.map((chord) => ({ SetStem: { chord, stem } })));
  }

  /// The same, for the notehead every selected note takes.
  function shape() {
    const first = readingOf(notes[0]);
    if (!first || !isNote(first)) return;
    const head = after(HEADS, first.Note.head);
    edit(notes.map((note) => ({ SetNotehead: { note, head } })));
  }
</script>

<svelte:window onkeydown={typed} />

<header>
  <input type="file" accept=".otofu,.json" onchange={choose} />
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
    <select bind:value={entering} onchange={() => (picks = [])}>
      <option value="">off</option>
      {#each ENTERABLE as value (value)}
        <option {value}>{value.toLowerCase()}</option>
      {/each}
    </select>
  </label>
  {#if entering}
    <label>
      voice
      <select bind:value={voice}>
        <option value="">the bar's own</option>
        {#each VOICES as number (number)}
          <option value={number}>{number}</option>
        {/each}
      </select>
    </label>
  {/if}
  <button onclick={undo} disabled={!undoable}>undo</button>
  <button onclick={redo} disabled={!redoable}>redo</button>
  <button onclick={save} disabled={!engine}>save</button>
  <span class="status">{status}</span>
  {#if entering}
    <span class="hint">a click puts a {entering.toLowerCase()} note in</span>
  {:else if notes.length > 0}
    <span class="hint">
      ↑ ↓ move it; s, f, n an accidental; h a notehead; t a stem; 1 2 4 8 6 3 a
      duration; . a dot
    </span>
  {:else if chords.length > 0}
    <span class="hint">t turns the stem; 1 2 4 8 6 3 set the duration; . dots it</span>
  {/if}
</header>

<main>
  {#if page}
    <PageView
      {page}
      {fonts}
      {family}
      {capHeight}
      {selected}
      {hovered}
      {zoom}
      onpick={pickAt}
      onsweep={sweepIn}
      onhover={hoverAt}
    />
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
