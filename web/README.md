# The Otofu front end

Svelte and Vite over the engine compiled to WebAssembly. The engine holds the
document; this holds view state and input, and every question about the music
is a call.

```sh
../scripts/fetch-assets.sh   # once: the fonts, which git ignores
npm install
npm run wasm                 # writes src/wasm, which git ignores
npm run dev
```

`npm run wasm` runs the repository's build script, so the bindings always come
from the crate rather than from a copy checked in beside them.

The window is a bar across the top, the page, a tool palette floating at its
left, and a status line along the foot. The bar holds the menus, undo and redo,
the page and the zoom. A document opens fitted to the window's width, at most
twice its printed size, and follows the window until the zoom is set by hand;
the percentage opens a menu of fits and fixed sizes, where 100% is the printed
size on a screen of the CSS reference density. **View › Paper colour** shows
the page on a neutral light grey (the default), an off-white or pure white;
this browser remembers the choice, and it changes the screen only, since a PDF
is written on CMYK paper white. The palette holds what a click on the page does — select
or enter, the value, the voice — and can be dragged by its dots and folded to
the tool and value in use; this browser remembers both. Its controls do not take
focus from a pointer press, so the letter keys still reach the score after a
click, and Tab reaches them from the keyboard. The status line says what is
selected and which keys act on it.

Menus, the palette, tooltips and the dialog are built on
[bits-ui](https://bits-ui.com), which supplies keyboard navigation, focus and
ARIA and none of the look. The look is `src/tokens.css`: one set of colours,
type, spacing and radii, with a dark set that follows the system. The interface
is in English and Japanese; `messages/` holds the text, Paraglide compiles it
into `src/paraglide` (which git ignores), and the language is the one stored
under `PARAGLIDE_LOCALE` in local storage, else the browser's, else English.
The first compile fetches the message-format plugin from jsDelivr and caches it
under `project.inlang/`.

**File › New** asks what the
score is for — piano or a single staff, the key, the metre, how many bars, the
paper — and makes one. Every bar of it rests until something is entered, and it
is opened without rests consolidated, since gathering them would show one long
bar with a count over it and no measures to put a note into. **File › Open**
takes a document written by `otofu save`, and
**File › Save a copy** hands the document back as a file under the name it was
opened with.

```sh
cargo run -p otofu-cli -- new -o untitled.otofu     # the same, from a terminal
cargo run -p otofu-cli -- save score.musicxml -o score.otofu
```

A page is drawn as SVG elements, one page at a time. Straight strokes are drawn
without antialiasing, since a staff line under a device pixel wide greys out
otherwise. A click is answered by the engine rather than by the DOM, which
would hand back whatever is drawn on top.

Every element carries what it draws, so once the engine says what was clicked,
colouring it is a class on the elements already there: no call, and nothing
drawn again. A selection is view state and lives here rather than in the
engine. Every shape takes its ink from `color`, whichever of fill and stroke it
uses, so one rule covers all four kinds of item — and a note the document
colours takes the selection's colour while it is selected, which is what a
highlight should do.

A click selects, shift-click adds and takes away, and a drag sweeps a box over
everything it holds whole. What a click landed on is put to the engine rather
than guessed from the role: a click on an accidental and a click on the
notehead both name the note, and only the engine knows that. The selection is a
list rather than a set of keys, because what each entry is has to be asked of
the engine too.

With something selected: the arrow keys move a note by a line or a space, `s`,
`f` and `n` set an accidental and backspace clears it, `h` cycles the notehead,
`t` the stem, and a digit sets the duration the way a musician names it, by
what the value divides a whole note into: 1, 2, 4, 8, then 6 for a sixteenth
and 3 for a thirty-second, since a keystroke is one digit and those are two.
`.` dots the chord, or takes the dot off one already dotted. A grace note names
the group of ornaments it is one of rather than the chord they hang off, since
the group is what carries the value and the stem a reader sees; a digit sets
that value, and a grace takes no dot. Every one of them goes as a single batch
over the whole selection, so ctrl-Z puts the
gesture back rather than one command of it. An edit answers with which pages now
differ, and only those are asked for again.

Keys are matched by the physical key rather than the character it types, so they
work with a Japanese input method switched on, which reports every letter as
`Process`. The bindings live in one table, `shortcuts.json`, which
`src/lib/shortcuts.ts` reads; it is kept outside `src/` so a desktop build can
read it too. The menus, the tooltips and the status line use it as well.

The palette's **enter** tool, or `e`, switches to putting notes in, and escape
switches back. While entering, a digit picks the value the next click enters. A click then asks where on the
staff the point fell rather than what is drawn there, and the note goes in at
the moment the engine says it lands on. Where the click falls in silence — a
run of rests, an empty bar, the space past the last note of a short one — that
moment is rounded to the grid the entered value sets, and the silence is written
again as rests either side of the new note; where it falls among notes it is
rounded to the nearest boundary between them, since a voice stores no onsets and
notes cannot be rewritten the way rests can. On a percussion staff, where there
is no pitch to spell, the answer is an unpitched note at the position clicked. The **voice** buttons below it say which voice the note joins,
and defaults to the bar's own so a single-voice score never has to answer. What
was just entered comes back selected, so a run of notes can be stepped or
respelled without clicking each one again.

**Double-clicking a piece of written text** — a title, a credit, a lyric, a
part name, a word over a stave — opens it for typing, in place and in the face
it is drawn in. The engine says whether there is text there at all and what it
says: a measure number and a dynamic are drawn from something other than a
string, and a source alone cannot tell a chord's lyric from its words, so the
role the click answered with goes back with it. Enter commits, escape abandons,
and clicking away commits. Emptying a title or a name clears it, which takes it
off the page; a lyric keeps an empty string, since a blank syllable is a real
thing to have typed.

Enter is also how an input method confirms a candidate, so the field commits on
it only when the browser says no composition is in progress. That is the whole
of what typing Japanese needs here: the field is an ordinary `<input>`, so the
browser runs the input method and puts its candidate window beside the caret.

Written text is set in the same faces the engine measured it with: the bytes go
in at startup, the engine reports what they turned out to be, and the page
registers each as a `FontFace` and sizes a run by the first face's cap height.
The drawing list calls a text font `serif`, which the two native backends
resolve against the faces they hold; in a browser that word would be answered
by whatever the reader's system supplies, so the page substitutes the reported
families before it reaches the DOM.
