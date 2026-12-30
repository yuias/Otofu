# Architecture

The engine is a set of library crates with no user-interface dependency. The
command line, the browser editor and the desktop app are front ends over it.

## Dependency direction

Dependencies point from the front ends towards `otofu-model`, never the other
way:

- The engraver (`otofu-engrave`) knows nothing about output formats; it
  produces a draw list (`otofu-drawlist`).
- A backend (`otofu-render-pdf`, `otofu-render-svg`) knows nothing about music.
- File formats are reached through `otofu-formats`; only the editors' MIDI import
  dialog also calls `otofu-midi` itself. See [formats.md](formats.md).
- `otofu-text` is what the command line says about a score: the text form
  `show` prints and `new --from` reads, the checks `lint` makes of its music and
  the names it gives to bars, parts and staves. It also carries a script out on
  a score, through `otofu-session`, so that such an edit follows the rules the
  editors do. It has no user-interface code, and no engine crate depends on it.
- Playback is split in two. `otofu-playback` works out the order, timing and
  notes of a performance from the model alone, so it builds for the browser.
  `otofu-audio` hands a performance to the `nod` audio engine and is not an
  engine crate: no engine crate depends on it or on `nod`. See
  [playback.md](playback.md).
- Entry from a MIDI keyboard is split the same way. `otofu-session` holds the
  caret and decides what a key enters, for every front end. `otofu-midi-input`
  finds the keyboards through `nod`'s MIDI interface and hands over their keys;
  its `system` function is the one place that picks the platform's backend. The
  browser's keys come from `web/src/lib/midi-input.ts`, over Web MIDI. See
  [midi-input.md](midi-input.md).

## Instruments and parts

The table of instruments is in `otofu-model`
(`crates/otofu-model/src/instrument.rs`): a row for each instrument with its
names in English, Japanese and Italian, family, clefs, transposition, General
MIDI program, comfortable range and MusicXML sound name, and beside it the
ensembles of a new score and the orders parts are placed in. A further language
of names is one more column. `instrument/names.rs` reads which instrument a
part's name says and answers the searches. A part states its instrument only
where a source or the user did; else its name tells.

A change of instrument inside the piece is kept on the measures that start it,
not in a list on the part, so it goes with the bars through every edit (see
[document-versions.md](document-versions.md#changes-of-instrument)).
`Part::instrument` and `Part::transpose` are what the part starts with; code that
reads a pitch asks for the transposition of its bar. An edit can move a note to a
bar of another instrument, and `otofu-session`'s `src/switches.rs` writes it anew
there after an editor's command, so that no command needs to know of changes.
Playback gives each further sound of a part a channel of its own
([playback.md](playback.md#what-is-played)).

Changes to the parts of a score, those of instrument inside the piece included,
are in `otofu-session`: `src/parts.rs` plans a change on a copy of the score and makes of the two scores one command, and
`src/parts/rules.rs` places, brackets and numbers the parts. The editors and the
text form go through the same code, but a script states its own brackets and
numbers.

## The browser build

`otofu-wasm` compiles the engine to WebAssembly and is driven from JavaScript
through a thin layer: JSON in, a call, JSON out.

- The front end fetches the font files and passes the bytes in at startup.
  Nothing in the engine is asynchronous and nothing calls back into
  JavaScript.
- The engine holds the document being edited (`otofu-session`); the front end
  holds no score state, only view state such as the selection.
- A command returns the numbers of the pages that changed, and the front end
  redraws only those.
- A click is sent as a point on a page and answered with the item in the score
  it landed on.

The bindings are generated into `web/src/wasm` by `scripts/build-wasm.sh` and
are not committed.

## Files the desktop app saves

Another program, such as the command line, may write a `.otofu` file while the
desktop app has it open. The app does not watch the file, reload it or merge
it. It keeps the bytes it last read or wrote, and Save compares the file with
them: where they differ, it asks whether to replace the file, save under another
name or cancel. This holds for the save offered on closing too. The contents are
compared, not the modification time and size, which can stay the same across a
change. A file that is gone is written, and Save As asks only what the system's
save panel asks.

Nothing is locked, so what another program writes between the comparison and the
app's own write is lost. So is what it writes while the question is open, if the
answer is to replace the file.
