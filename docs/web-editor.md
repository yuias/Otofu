# The web editor

How the browser editor (`web/`) behaves. The engine holds the document; the
front end holds view state and input, and asks the engine every question about
the music. See [architecture.md](architecture.md).

## Window

- A bar across the top: menus, undo and redo, the page, and the zoom.
- The page, with a tool palette floating at its left.
- A status line along the bottom: what is selected and which keys act on it.

A document opens fitted to the window's width, at most twice its printed size,
and follows the window until the zoom is set by hand. The zoom percentage opens
a menu of fits and fixed sizes; 100% is the printed size at the CSS reference
density.

**View › Paper colour** shows the page on a light grey (default), off-white or
white. It changes the screen only; a PDF is always written on paper white. The
browser remembers the choice.

The palette sets what a click on the page does (select or enter, the value, the
voice). It can be dragged by its dots and folded to show only the current tool
and value; the browser remembers both. Its controls do not take focus on a
pointer press, so letter keys still reach the score; Tab reaches them from the
keyboard.

The interface language is the one stored under `PARAGLIDE_LOCALE` in local
storage, else the browser's, else English.

## Files

- **File › New** asks for the instrument (piano or a single staff), key, metre,
  number of bars and paper, and makes an empty score. Rests are not
  consolidated, so every bar is shown for entry.
- **File › Open** opens a `.otofu` document.
- **File › Save a copy** downloads the document under the name it was opened
  with.

The same from a terminal:

```sh
cargo run -p otofu-cli -- new -o untitled.otofu
cargo run -p otofu-cli -- save score.musicxml -o score.otofu
```

## Drawing

Each page is drawn as SVG elements, one page at a time. Straight strokes are
drawn without antialiasing so that thin staff lines do not turn grey. After an
edit the engine returns which pages changed, and only those are fetched again.

Every element records what it draws. Selecting an item adds a class to its
existing elements; nothing is redrawn. Every shape takes its colour from
`color`, so one CSS rule colours any selected item, including notes the
document colours.

## Selection

- Click selects; shift-click adds or removes; dragging a box selects every item
  wholly inside it.
- What a click hit is asked of the engine, not read from the DOM. A click on an
  accidental and a click on its notehead both select the note.
- The selection is view state, kept in the front end as a list.

## Editing the selection

With something selected, keys move notes, set accidentals, durations, dots,
stems, and swap a note and a rest. The bindings, and the reason for each, are in
`web/shortcuts.json`; the menus, tooltips and status line read the same table.
A digit sets a duration by what it divides a whole note into (`1`, `2`, `4`,
`8`, then `6` for a sixteenth and `3` for a thirty-second); the numpad follows
Finale's layout.

A grace note selects its whole grace group; a digit sets the group's value, and
grace notes take no dot.

Each key press is sent as one batch over the whole selection, so one undo
reverses it.

Keys are matched by physical key, not by the typed character, so they work with
a Japanese input method on (which reports every letter as `Process`).

## Entering notes

The palette's **enter** tool, or `e`, switches to note entry; Escape switches
back. A digit picks the value of the next note.

A click asks the engine where on the staff it fell, and the note goes in at
that position:

- In rests, an empty bar, or after the last note of a short bar, the position
  is rounded to the grid of the entered value, and rests are rewritten on either
  side of the new note.
- On a note, the position is rounded to the nearest start of a note or rest.
- The new note replaces what it covers, so the bar keeps its length; the rest
  of a note it cuts short becomes rests. A note that would run past the end of
  the bar, or cut into a tuplet, is not entered.
- On a percussion staff, an unpitched note is entered at the clicked position.

The **voice** buttons choose the voice; the default is the bar's own voice. The
entered note is selected afterwards.

## Editing text

Double-clicking written text (title, credit, lyric, part name, staff text)
opens it for typing in place, in the font it is drawn in. The engine says
whether there is editable text at the point; measure numbers and dynamics are
not editable text.

- Enter or clicking elsewhere commits; Escape cancels.
- Emptying a title or a name removes it. An emptied lyric stays as an empty
  syllable.
- Enter commits only when no input-method composition is in progress, so
  Japanese input works in the ordinary `<input>` field.

## Text fonts

The font files are passed to the engine at startup, and the engine reports the
families they contain. The page registers each as a `FontFace` and sizes a run
by the first font's cap height. The draw list calls a text font `serif`; the
page replaces it with the reported families before it reaches the DOM, so the
browser does not pick a system font.
