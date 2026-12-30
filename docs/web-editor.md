# The web editor

How the browser editor (`web/`) behaves. The engine holds the document; the
front end holds view state and input, and asks the engine every question about
the music. See [architecture.md](architecture.md).

## Window

- A bar across the top: menus, a view picker, undo and redo, the page, and the
  zoom.
- The page, with a tool palette floating at its left.
- A status line along the bottom: what is selected and which keys act on it.

A document opens fitted to the window's width, at most twice its printed size,
and follows the window until the zoom is set by hand. The zoom percentage opens
a menu of fits and fixed sizes; 100% is the printed size at the CSS reference
density.

The picker beside the file name chooses what the editor shows: the full score
or one part on its own. It appears when the score has two or more parts, and
stays while a part is shown on its own though the others have been removed.
Instruments… at its foot opens the panel of [Instruments](#instruments).
A part is a view of the score, not a copy: a note entered or changed in a part
changes the one score, so every other view follows. A part on its own gathers
its silent bars into multi-measure rests and is headed with its name, which
can be edited like any other text. It shows the tempo and rehearsal marks and
repeat signs of the whole score, wherever they are written. Text and Signs
changes them from the part too (see "Editing the selection"), and a double-click
on a metronome mark opens its dialog; Delete, and typing in place, do nothing on
a mark that another part holds. A part named only by its players' numbers ("1 2"
in a group "Horns in F") is listed and headed as "Horns in F 1 2". Switching
view is not an edit: it takes no undo step, and a document always opens on the
full score. A click on a gathered rest enters into its first bar; to edit a
later bar of it, switch to the full score. See "A part on its own" in
[page-layout.md](page-layout.md).

**View › Paper colour** shows the page on a light grey (default), off-white or
white. It changes the screen only; a PDF is always written on paper white. The
browser remembers the choice.

**View › Instrument names** chooses the language of the names put into a score;
see [The language of names](#the-language-of-names).

**View › Quarter tone signs** chooses between the Stein-Zimmermann signs (the
default) and the arrowed ones for a score that does not say which; see
[Editing the selection](#editing-the-selection). The browser remembers the
choice.

The palette sets what a click on the page does (select or enter, insert or
overwrite, the value, note, rest or grace note, the voice) and switches on
[Setting lengths](#setting-lengths), which shares a row with entering. It can be
dragged by its dots and folded to show only the current tool and value, and the
rest or grace button while it is on; the browser remembers both. Its controls do
not take focus on a pointer press, so letter keys still reach the score; Tab
reaches them from the keyboard.

The interface language is the one stored under `PARAGLIDE_LOCALE` in local
storage, else the browser's, else English.

## Files

- **File › New…** makes an empty score for an ensemble or for instruments
  chosen one by one, with a key, a metre, a number of bars and a paper; see
  [A new score](#a-new-score). Rests are not consolidated, so every bar is shown
  for entry.
- **File › Instruments…** adds, removes, moves and changes the parts of the
  score; see [Instruments](#instruments).
- **File › Open…** opens a `.otofu` document or any other file the build reads:
  MusicXML, MIDI and, with the `musx` feature, Finale. A MIDI file shows the
  options of [midi-import.md](midi-import.md) first. **File › Import** offers
  MusicXML files alone.
- **File › Save a copy** downloads the document under the name it was opened
  with.
- **File › File Info…** (⌘K / Ctrl+K) edits the title, subtitle, composer,
  arranger, lyricist and copyright line.
- **File › Page Layout…** edits the paper, its orientation, the four margins
  and the staff space (in millimetres) of the view shown. In the full score it
  edits the score's settings; in a part it edits that part's own settings,
  which are saved in the document and stop following the score's. A margin is
  limited to 0 to 50 mm and the staff space to 0.5 to 4.0 mm; text that is not a
  number leaves the field as it was. Changing the left or right margin ends
  mirrored margins for even pages. Each OK is one undo step, and an OK that
  changes nothing is not an edit.
- **File › Export › PDF…**, **File › Export › MusicXML…** and **File › Export ›
  Compressed MusicXML…** (`.mxl`) write the view
  shown: the PDF of the full score or of the part, and for MusicXML the whole
  score or the part alone, with the page settings of that view. A part is
  written with the marks of the whole score it shows. In a part the
  suggested file name is `<name> - <part>.<extension>`, with the part's name
  in the picker and each of `/ \ : * ? " < > |` and every control character in
  it replaced by `_`; in the full score it is `<name>.<extension>`.
- **File › Print…** (⌘P / Ctrl+P) prints the view shown as File › Export › PDF…
  would write it, with the PDF options last chosen there. Where the browser
  will not print the PDF from the page, it opens in a new tab.
- **Recovery:** while the document has unsaved changes, a copy is kept in the
  browser's storage, written 2 s after editing pauses, and at least every 30 s
  while editing continues. When the editor next opens with a copy no other tab
  holds, it offers to restore it. Save a copy, opening another document, or
  Discard removes it. The undo history is not kept.

The same from a terminal:

```sh
cargo run -p otofu-cli -- new -o untitled.otofu
cargo run -p otofu-cli -- save score.musicxml -o score.otofu
```

`new` makes a piano, or one plain staff with `--instrument treble` or `bass`.
Other instruments are written in a script for `new --from`; see
[text-form.md](skills/otofu-score/text-form.md).

## Instruments

**File › Instruments…** opens a panel at the right of the page, and closes it
again. Instruments… at the foot of the view picker, and in the page menu of a
part's name, does the same. The × at the head of the panel closes it too; Tab
reaches it after the rows and the buttons below them. The panel stays open while
you work on the page, and when another document is opened; a reload closes it.
In a window narrower than 720 px it lies over the page. It changes the whole
score, whichever view is shown. The desktop app has the same panel.

The panel has one row for each part, from the top: a grip, the name, the short
name, the instrument, and a button that removes the part. Under a part's row is
one for each [change of instrument](#changing-the-instrument-inside-a-piece) in the part.
Below the rows are Add, Move up and Move down. The highlighted row, which Add,
Move up and Move down go by, is the one last pressed or given the keyboard, else
that of the part selected on the page.

| To | Do this | What happens |
| --- | --- | --- |
| add a part | Add, search, then double-click or Enter | a part of rests, in the score's key and metre, goes to its place in the [order](#order) and its row is selected. The list stays open with the text selected, for the next one |
| remove it | the × at the end of its row | the part goes, without a question. What stands over the whole score, such as tempo and rehearsal marks, repeat signs and endings, stays on the top staff. The button is off on the only part |
| move it | drag the grip, press Move up or Move down, or press ↑ or ↓ with the grip focused | the part moves with its music, sound and settings, and what stands over the whole score stays at the top. A line shows where a dragged part will go, and nothing changes until it is dropped |
| change its instrument | open the list in the row, which has the same search, and click one | see [Changing the instrument](#changing-the-instrument) |
| rename it | type in the row's name or short name, then press Enter or leave the field | the printed name changes and the instrument stays, as with a double-click on the name on the page. A name that a file hides is printed once it is entered, also as it reads; the name and the short name each on their own. An emptied field takes the name off |

Each of these is one step to undo. Undo brings a removed part back with its page
settings and the sound chosen for it in the desktop app.

After a part is added, removed or moved, the status line says so, as "Flute
added". Where a bar of the staff that comes to the top has nothing for a tempo,
rehearsal mark or sign to stand on, that mark is gone, and the line says in which
measures.

The search finds an instrument by its English, Japanese or Italian name, its
short name, and other words that a part's name is read by. Latin letters match
from the start of a word and Japanese anywhere; hiragana finds katakana, and
full-width letters find half-width ones. The list is grouped by family, in the
language of the interface. The arrow keys move in it, and the likeliest
instrument is marked as you type, so `clarinet` and Enter gives the clarinet in
B♭. Treble staff and Bass staff, under Staves, add a part with no name and no
instrument.

A part's row shows the instrument the part starts with: the one it holds, else
the one its name says, else a piano for a nameless part of two staves, else "No
instrument". The order, brackets and numbers below go by that instrument too.

While the panel has the keyboard, only Undo, Redo and Save reach the score (and
in the desktop app Space, outside a text field, which plays). In a half-typed
name, Undo is the field's. Escape gives up a drag; else it closes the list that
Add opened; else it closes the panel. What was half typed into a name is
dropped. In a row's list of instruments it closes that list only.

Adding, removing, moving or changing a part, or changing the instrument of some
of its bars, and undoing or redoing that, ends note entry and [Setting
lengths](#setting-lengths). Selected bars stay on their staves, and are no
longer selected where one of those staves has gone. Where the part shown on its
own goes, the full score is shown.

### Order

A part that is added goes after the last part that ranks no later than it. The
parts already there never move by themselves. There are two orders, and within a
family both follow the order of the list:

| Order | From the top |
| --- | --- |
| Chamber music | voices, woodwinds, saxophones, brass, strings, plucked strings, keyboards and harp, electric bass, percussion |
| Full score | woodwinds, saxophones, brass, percussion, keyboards and harp, plucked strings, voices, strings |

The order is the one the parts stand in. Where they stand in both, it is that of
chamber music while the score, with the new part, has fewer than 10 parts, and
else that of a full score. Parts without an instrument are passed over. Where
the others stand in neither order, or no part has an instrument, the new part
goes below the selected row, or last, and so does a plain staff that is added.
The Wind Quintet, Brass Quintet, Jazz Band and Concert Band of
[a new score](#a-new-score) stand in neither order.

### Brackets and numbers

The file holds no setting for them. Before each change, what a score has exactly
as these rules would make it follows the rules; anything else, typed or set by
you or read from a file, is left as it is.

**Brackets.** A bracket stands over each run of two or more adjacent parts:

| The score has | Parts bracketed together |
| --- | --- |
| fewer than 10 parts | woodwinds, saxophones, brass, strings and percussion, taken as one |
| 10 parts or more | woodwinds with saxophones; brass; percussion; strings |

Voices have a bracket of their own in either case. Keyboards, the harp, plucked
strings, the drum set and parts without an instrument have none, and end a run.
Inside a bracket, a second one stands over adjacent parts of the same
instrument, where that is fewer parts than the first holds. Barlines run through
a bracket, except over voices.

While the score's brackets are exactly these, they are made anew after each
change. Otherwise they only grow and shrink: an added part joins a group when it
comes to stand between two of its parts, a moved part leaves the groups it is
moved out of and joins those it lands inside, and a group left with one part by
a part that leaves it goes.

To set brackets by hand, select bars on the staves of two or more parts and
choose from Staff Bracket in the page menu. It acts on the parts from the first
selected to the last, those hidden between them included:

- Bracket, Brace or Line puts that sign at the left of their staves, and
  choosing the ticked one takes it off. Barlines run through a new bracket or
  brace, except over voices. Brackets inside and around it stay; one that
  crosses it goes.
- Barlines Through sets whether the barlines of that group run from its first
  staff to its last. It shows where those parts are a group and no larger one
  joins their staves already.
- Reset to Automatic puts the brackets of the whole score back as above, and the
  names of groups go. It shows where that would change something.

The view of one part alone has no sign that joins it to other parts.

**Numbers.** Two or more parts of one instrument are numbered from the top, in
the name and in the short name: "Violin I" and "Violin II", "Flute 1" and "Flute
2". Violins take Roman numbers. Moving the second violin above the first swaps
their numbers, and a part that is left alone loses its number. The names of an
instrument's parts follow only while every one of them is exactly the name in
Otofu's list, in any of its three languages, with the number these rules give
and no other printed form, as a file may give one; the short names are judged
the same way, apart from the names. A part added to others that do not follow
gets the name without a number. A rename runs none of these rules: what you
typed stands, and the other parts keep their names.

**A second part.** A score of one part prints no name. When a second part comes,
the first one's name is printed, even if it was hidden. Where it has no name and
its instrument is known, it gets the name and short name of the instrument, and
where it has exactly that name and no short name, the short name.

### Changing the instrument

Choosing another instrument in a part's row keeps the music sounding as before,
apart from octaves. Where the part changes instrument
[inside the piece](#changing-the-instrument-inside-a-piece), this changes the
bars its first instrument plays, also where the part comes back to it. The other
bars keep their instruments.

- **Drums.** A part with notes cannot change between a percussion staff and a
  pitched one, as from a flute to a drum set. The status line says "A part with
  notes cannot change to or from drums. Add a new instrument instead". A part
  without notes can change, and loses its changes of instrument. On a percussion
  staff it loses its key signatures too, and on a pitched one it gets the
  score's again. To give only some bars to drums, see
  [Drums for some bars](#drums-for-some-bars).
- **Staves.** The part gets the new instrument's staves. From a flute to a piano,
  the music stays on the upper staff and the lower one rests. From a piano to a
  flute, the upper staff becomes the flute, and a lower staff with notes or
  marks becomes a part of its own below, with its clef and no name or
  instrument; choose those in its row. A lower staff with only rests goes. A
  slur or other line that joins two staves that part is removed, and the status
  line says "Lines between the staves were removed". A note drawn on the other
  staff goes back to its own.
- **Transposition.** Notes, chord names and keys are written anew for the new
  instrument.
- **Octaves.** All the notes of those bars, grace notes included, move by the
  number of octaves, up to four, that leaves the fewest outside the new
  instrument's comfortable range: of equal choices the smallest move, and down
  rather than up. The status line says how many and which way, as "Tuba: moved
  2 octaves down to fit its range". Nothing moves for Percussion, Drum Set or
  Synthesizer, or where the part already played the instrument chosen.
- **Clef.** The new instrument's clef stands at the start, and later clef
  changes in those bars go. Where the old and the new instrument start in the
  same clef and the part opens in it, the clefs stay as written. So they do
  where it opens in a C clef and the new instrument starts in the bass clef, as
  for a cello part that opens in the tenor clef and goes to a bassoon.
- **Name.** A name that is empty or that reads as the old instrument ("Flutes"
  too) is replaced, with the short name, and both are printed even where a file
  hid them. Any other name stays, with its short name, printed or hidden as it
  was.
- **Sound.** A sound chosen for the part in the desktop app is dropped, and its
  volume stays. Undo brings the sound back.

Treble staff or Bass staff chosen in a row gives the part that staff and takes
its instrument away, and with it a name that was the instrument's.

### Changing the instrument inside a piece

To give some bars to another instrument, as when a flute player takes the
piccolo, select them and choose **Change Instrument…** in the page menu. The
dialog has the list of the panel with its search, and marks the instrument that
plays the first selected bar. A click or Enter chooses and Escape closes. The
bars stay selected, and the change is one step to undo. The desktop app does the
same.

The part of the top selected staff changes, on all its staves:

| Selected | Bars that change |
| --- | --- |
| several bars | those alone; the bar after them plays what it did |
| one bar | from it to the part's next change of instrument, or else to the end of the score |

A gathered rest counts as all the bars it stands for. Bars that already play the
instrument chosen are left as they are.

Where the change starts at the first bar of the score, the new instrument
becomes the part's own, and its names follow as in
[Changing the instrument](#changing-the-instrument), except that a part with no
name and no instrument stays unnamed. A change over every bar is that change of
the whole part, and the changes inside it go. So one selected first bar of a part
with no change changes the whole part.

The changed bars are written for the new instrument, and their music sounds as
before, apart from octaves:

- **Notes, chord names and keys** are written for the new instrument.
- **Octaves.** Where the new instrument cannot play the notes comfortably, the
  notes it takes over move together by whole octaves, by the rule for a whole
  part. The status line names the instrument, as "Piccolo: moved 1 octave up to
  fit its range".
- **Clef.** Each staff takes the new instrument's clef, clef changes inside the
  bars go, and the bar after them states the clef it had. Where the staff is
  already read in that clef and the instruments there start in it, the clefs stay
  as written. A staff the new instrument has no clef for keeps its own.
- **Ties** between two instruments are taken off, since nobody plays one note on
  both, and the second note gets the sign it then needs. Slurs and other lines
  stay.
- **Rests.** A multi-measure rest is split at the change.

The short name beside later systems follows too (see "Part and group names" in
[page-layout.md](page-layout.md)), written in
[the language of names](#the-language-of-names). A double-click on it edits the
name of that change alone. An emptied one prints nothing, and there is then
nothing to double-click: undo, or take the change off and make it again. The
desktop app plays each instrument with its
[own sound](playback.md#what-is-played).

Otofu writes no words such as "To Picc."; type them with
[Text…](#editing-the-selection).

In the [panel of instruments](#instruments), each change has a row under its
part: "From measure 17", the instrument and ×. Each choice and each × is one
step to undo. A row reads "No instrument" where a file's change names none and
the part's name does not tell which it is.

- Another instrument chosen in the row takes the bars from there to the part's
  next change.
- × takes the change off: the instrument before it goes on up to the next change,
  and the music there is written for it. Change Instrument… does the same where
  you select the change's bars and choose the instrument that plays the bar
  before them. Either way, octaves that the change moved are not moved back:
  notes move only where the instrument that takes over cannot play them. Undo
  gives the old octaves back.

Neither list has Treble staff or Bass staff, which are only choices of a new
staff. A change starts at a barline, and the part keeps its number of staves.

#### Drums for some bars

Percussion and Drum Set can be chosen for bars like any other instrument, and a
drum part's bars can be given to a pitched one. A timpani player who takes the
drum set for eight bars is one example. Drums and pitched notes cannot be read
as each other, so this takes bars without notes: where a bar that would turn has
a note, nothing changes and the status line says "Measures with notes cannot
change to or from drums". So does the × of a change whose bars would turn with
notes in them. Empty the bars first. Notes in bars that do not turn are no
obstacle: with every bar selected, a flute part whose only notes are in bars of
drums can become a drum part. Another instrument chosen in the part's own row
needs a part with no notes at all to go to or from drums.

- The bars read a percussion clef on every staff of the part and are in an open
  key that is not printed. The bar after them states its clef and key, also
  where that key has no sharps or flats, and a key change of the score that fell
  among them is stated there. Naturals are printed there only where the key last
  printed calls for them.
- Notes entered in them are drum notes, by click or by MIDI keyboard, and sound
  on the drum channel.
- A clef or key chosen over them and pitched bars changes the pitched bars
  alone.
- No edit moves a note from a bar of drums to one that is not, or back. One
  that would, such as a note entered in insert mode or a longer value in
  [Setting lengths](#setting-lengths) that is cut at that barline, is refused
  with the same message, and so is a paste that would put a note in a bar of the
  other kind.
- Another instrument chosen in the part's own row leaves the bars of drums as
  they are where it is pitched.

The key of the score is read in each bar from a part that is pitched there.
Where none is, a key change among the bars of drums is not kept while they are
drums: they come back in the key that was in force before them, and the bar
after them keeps its key. Undo gives the change back.

Afterwards a change stays with its bar:

- A note that an edit moves into a bar of another instrument, as a note entered
  in insert mode or a longer value in [Setting lengths](#setting-lengths) can, is
  written anew to sound exactly as before, with the accidentals it needs. It is
  not moved by octaves into the instrument's range. One that the same edit brings
  under an octave line, or out from under it, keeps its place on the page and so
  sounds that many octaves higher or lower. Pasted bars keep their sound too
  (see Copy and Paste under [Editing the selection](#editing-the-selection)).
- No tie is made over a change, and one that an edit brings there is taken off,
  so a note cut at that barline is struck again. A tie that a file has over a
  change stays.
- Inserted bars play what the bar before them does, and Delete Measures leaves
  every other bar with its instrument. Where the first bars go and a change then
  leads, its instrument becomes the part's own, and the part's names stay; a
  sound chosen for the part in the desktop app is dropped.

### A new score

The dialog of File › New… lists these ensembles, with Piano chosen at first:
Piano, Voice and Piano, Flute and Piano, String Quartet, Piano Trio, Wind
Quintet, Brass Quintet, Choir (SATB), Choir and Piano, Pop Band, Jazz Band,
Concert Band and Orchestra. Below them are Treble staff, Bass staff and Choose
instruments…. The parts the score is to have are listed beside the choices, and
they come with their names, brackets and numbers. The list of choices is as tall
as the window allows, up to all of them; where they do not all fit, it scrolls,
and its foot is faded to show it.

Choose instruments… starts from what was chosen before it and adds the search of
the panel: a double-click or Enter adds an instrument at its place in the
[order](#order), or last. In the list of parts, the × or Delete removes one, and
Move up and Move down reorder them. Create is off while the list is empty.

The dialog also asks for Key, Time, Measures, Paper with its orientation, and
Instrument names. It opens as it was left, except for Instrument names, which
shows the setting. A language chosen there is that of the new score, and becomes
the setting once the score is made.

The C button after the two numbers of Time starts the score in common time at
4/4, or, shown as ¢, in cut time at 2/2. It is off for any other time, and keeps
its choice until the numbers are 4/4 or 2/2 again.

### The language of names

**View › Instrument names** is Same as the interface (the default), English,
日本語 or Italiano, and the browser remembers it. In the desktop app it is in
Settings (the application menu on macOS, Edit › Preferences… on Windows). It
is the language of the names put into a score. The lists of instruments and
ensembles stay in the language of the interface.

Adding or changing a part in a score that already has names from Otofu's list
follows them: first the names of the other parts of its instrument, so that a
second cello beside "Violoncello" is a "Violoncello" too, then all the names of
the score, then the setting. A name that languages share, such as "Oboe", counts
for each, and leaves the choice between them to what comes after. Where the
names of one step share no language, that step is passed over. Short names tell
nothing, and the file does not record a language.

A name that is not printed counts too: parts added to a score of one piano named
"Piano" get English names, whatever the setting is. The desktop app makes the
score it starts with again when the setting changes, as long as nothing has been
done to it. Japanese names go with the same short names as English ones.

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
- A staff line runs the width of its system, so hovering or clicking one names
  the bar under the pointer instead: the bar's own segment of the lines takes
  the hover colour, and a click (when selecting, not entering) selects that one
  bar of that staff. Shift-click on a staff line extends the selection to the
  bar clicked, over staves, systems and pages alike; a double-click takes the
  bar on every staff, and extending that keeps every staff. A gathered rest
  counts as all the bars it stands for. Bars and notes are not selected
  together: either replaces the other, Shift or not. The engine answers the bar
  (`bar_at`), what a range holds (`bars_held`) and the boxes to draw
  (`bars_in`), the last two again after every edit.
- Left and Right move the selection to the previous or next note or rest of the
  voice, stopping on every grace note before the note it leads to. With Ctrl
  (Cmd on macOS) they move by a bar, onto its first note or rest, Left in the
  first bar going to that bar's own, and Up and Down walk a chord, a grace
  chord included, then cross to the staff above or below.
- The selection is view state, kept in the front end as a list. Undo and redo
  drop from it what they removed. While entering, if nothing of it is left, the
  last entry that still stands is selected instead.

## Editing the selection

With something selected, keys change the pitch of notes, set accidentals,
durations, dots, stems, and swap a note and a rest. The bindings, and the reason
for each, are in `web/shortcuts.json`; the menus, tooltips and status line read
the same table. As in Finale, Up and Down change the pitch of the selected notes
by a step, and with Shift by an octave. Selected bars are moved between systems
by the plain arrows, so their notes take Alt+Up and Alt+Down (Option on macOS)
for a step.
A digit sets a duration by what it divides a whole note into (`1`, `2`, `4`,
`8`, then `6` for a sixteenth and `3` for a thirty-second); the numpad follows
Finale's layout. It goes to the selected chords and grace notes, and, where
neither is selected, to the selected rests; a whole-bar rest has no value to
change.

The sharp, flat and natural keys change the pitch as well as the sign: each held
note takes that alteration on its own line or space and prints the sign. Where
every held note already prints it, the key takes it off and the note reads again
as an earlier sign in the bar or else the key signature says. Tied notes change
as one, and only the first prints a sign. Other notes keep their pitch, and gain
or lose a sign where that changes whether one is needed. An unpitched note takes
the sign alone. With only ornaments selected, the same keys put that sign over
each ornament, or take it off where all have it, and the notes are left as they
are; the context menu then offers Sharp, Flat and Natural too.

Alt with the sharp's or the flat's key (Option on macOS) gives a quarter tone up
or down, and with Shift three quarters. They work as the sharp key does: pitch
and sign change together, the same key takes them off, and they go over a
selected ornament. The context menu's Quarter Tones, after Natural, offers each
sign by name: the four Stein-Zimmermann ones, and a natural, sharp or flat with
an arrow up or down. Each key is shown beside the sign it gives in this score.

A key names an amount, and the sign is the one of the form the score prints
already, Stein-Zimmermann or arrowed. Where it prints neither or both, View ›
Quarter tone signs decides (in the desktop app, Settings › Quarter tone signs).
The same holds where Otofu writes such a sign by itself, after a barline or a
transposition, except that an arrow stays an arrow. The setting belongs to the
editor and not to the score: changing it leaves the signs there are, takes no
undo step and leaves nothing to save.

`H`, or Hide in the context menu, hides the selected chords and rests: they are
left out of print and PDF but keep their time and room. A selected note stands
for its whole chord. On the screen they stay, in light grey, so that they can be
clicked, and `H` shows them again. Where only some of the selected ones are
hidden, it hides the others too. A later note that relied on a hidden note's sign
prints its own.

With rests selected and no note, Up and Down move them by a line or space, and
with Shift by an octave. The arrows move no rest of selected bars, and none while
entering. Dragging a selected rest moves the selected rests and no notes;
dragging one that is not selected moves it alone. Shift+R, or Default Rest
Position in the context menu, puts a rest back where Otofu has it. A gathered
rest does not move.

No edit leaves a note to be read as another pitch. Where one deletes, moves or
writes over the note whose sign a later one relied on, or changes which of two
is read first, as a longer value, a tuplet or an octave line can, the later
note prints its own in the same undo step. The voices of a staff are read
together, and the grace notes at a moment before every chord there. Only what
the edit made necessary is added: a note that already lacked a sign an imported
file left out stays so, though a pasted copy of it is a new note and gets one. A
printed sign stays where it is no longer needed, and hidden notes and drums get
none.

`t` ties the selected notes and `s` slurs them; the same key again takes the
curve off, and where only some are there it adds the rest. `t` makes no tie
over a [change of instrument](#changing-the-instrument-inside-a-piece). With
two or more chords of a voice selected, each selected note is tied to the same
note in the next chord where that is selected too, and one slur runs from the
first chord to the last. A note selected alone is tied or slurred to the next
one, over a barline too, or to the one before where nothing after it can take
the curve, so `t` while entering ties the note just entered back. Each voice of
each staff is handled by itself, and rests and grace notes take no curve. A
tied note prints no sign; after a tie over a barline, the next note struck on
that line or space prints its own. Delete takes off a selected tie or slur.

A tie stays only while it joins two chords that follow each other directly, on
one pitch: an edit that brings a rest or another note between them, turns their
order or gives one of them another pitch takes it off, and the note it led to
gets its sign back. A tie that a file writes otherwise stays as it is.

With only slurs and ties selected, `L`, the key that turns stems, turns them to
the side opposite the first one's, and Shift+L leaves their sides to Otofu
again; the context menu offers the two as Flip and Automatic Side. With a note
or chord selected too, the keys turn the stems instead.

`<` and `>` (Shift with the comma and period keys, whatever the layout prints on
them) draw a crescendo and a diminuendo over the selected notes; the same key
again takes the hairpin off. It ends where the last selected note starts, and one
over a single note lasts as long as that note. Each part gets one hairpin, on the
top staff selected, and it replaces those it overlaps in its voice. With only the
hairpin selected, the other key turns it round, the same key takes it off, and so
does Delete.

The context menu's Lines has Crescendo and Diminuendo, and draws the other lines
over the selected notes; choosing one that is ticked takes it off. 8va, 8vb,
15ma and 15mb put an octave line on each selected staff, from the first selected
note to the last and on over ties. The notes stay where they stand on the page
and their pitches move, so under an 8va they sound an octave higher than before;
choosing another of the four turns the line. Trill with Line puts `tr` and a
wavy line over the selected notes of each voice, and takes both off again. Pedal
Signs and Pedal Line put a pedal under the lowest staff of each selected part,
from the first selected note or rest to the end of the last, and each turns a
pedal already there into its own form. Glissando and Wavy Glissando draw a line
from each selected note to the note in its place, counted from the top, in the
next chord of the voice, and none where a rest comes next; each turns the other
into its own form. A new line replaces those of its kind that it overlaps.
Rests alone take a hairpin, a pedal, or one of the four lines below, and grace
notes alone take none. With only an octave line, a pedal or a glissando
selected, Lines turns it into another of its kind or takes it off.

Dashed Slur draws a slur in dashes over the selected notes, and makes a plain
slur there dashed; `s` or Slur makes a dashed one plain again. With slurs alone
selected it dashes them, or makes them plain where all are dashed.

Line, Dashed Line, Bracket and Dashed Bracket draw a line above the top selected
staff of each part, over the selected notes and rests of its lowest selected
voice; the brackets have hooks at their ends. After words entered with Text…
(`rit.`, `con sord.`) where the selection starts, the line begins right of them,
on their side of the staff, without a hook there; words entered later where a
line starts go before it in the same way. A tempo change such as `rit.` is
entered on the top staff of the score, so for `rit. - - -` select the notes on
that staff. With the ticked one chosen again the line goes and the words stay;
another of the four turns it, over the same notes or with the line alone
selected. To make it longer or shorter, select the new notes and choose it
again. With only such lines selected, `L` or Flip in the context menu moves
them, with their words, to the other side of the staff.

Delete takes off a selected octave line, trill line, glissando, pedal, or one of
the four lines too; a pedal goes whole from any part of it, and a line goes from
any of its ink while its words stay. Taking off an octave line moves no note on
the page: the notes that were under it change pitch instead, and sound as they
are written.

An octave line or trill line stays when a note it ends on is deleted, written
over or made a rest, or its bar is pasted over or removed: it runs over the
notes that are left, and a note entered or pasted between them joins it. It goes
when none of its notes is left. A trill line that loses its first note takes its
`tr` to the new one, unless that has an ornament already. A slur does the same
with the notes of its voice, but goes once one note or chord is all it has left,
since a curve needs two. A slur between two staves still goes with either end.

An edit that slides notes, or an end of an octave line, so that other notes come
under the line or out from under it moves none of them on the page: their
pitches change, in the same undo step. So do the pitches of pasted notes, which
stand as they did in the bars they were copied from, and a clicked note stands
where it was clicked. Where this would part two tied notes, the line goes on
over the tie.
[Setting lengths](#setting-lengths) differs for the voice being set, which keeps
its pitches.

Where an edit brings two octave lines over the same notes, one stays as it is and
the other is cut back to the notes it covers outside it: those before it or after
it, or where the first lies inside the other, the longer of the two parts, the
earlier where they are equal. A line with no notes left goes. The one that stays
is the pasted one, and otherwise the one that starts later; one that has to go on
over a tie comes before both. Two lines that a file had overlapping are left as
they are.

The ends of a hairpin, slur, octave line, trill line or pedal can be dragged,
while selecting and while entering alike. A slur or trill line goes to the chords
of its voice, an octave line to the chords of its staff, and a hairpin or pedal
to the notes and rests, or with its later end to a barline. No end passes the
next line of its kind, slurs excepted, or leaves its staff or its page. A line
shows where the end will stop; releasing there moves it, in one undo step, and
selects the line, and Escape gives the drag up. A press on a line away from its
ends selects or sweeps as usual, and one that a notehead also takes, as it can
at a small zoom, drags the note.

The context menu's Dynamic puts a dynamic on the first selected note of each
part, again on the top staff, in place of one already there; None takes the
dynamics off everything selected. With only a dynamic selected, it changes that
one. Other… at the end of it takes a dynamic the menu does not list, typed out
(see Text… below). Articulation and Fermata put their mark on every selected chord, and a
fermata on rests too, or take it off where all have it. Staccato and
staccatissimo, accent and marcato, up-bow and down-bow, and breath mark and
caesura, both under Articulation, replace each other.

More Articulations, under it, works the same way and holds the other marks of
Finale's articulation library: harmonic, snap pizzicato and fingernails;
stopped or left-hand pizzicato (the plus), half-stopped and open; double and
triple tongue; stress and unstress. A chord holds one of the plus, half-stopped
and open, one of the two tonguings, and one of stress and unstress; harmonic,
snap pizzicato and fingernails stand with any mark. Spiccato, soft accent, thumb
position and open string have no item: a file or a script gives them, and they
are selected and deleted like any mark. A staccato or staccatissimo takes the
place of a spiccato, and an accent or marcato that of a soft accent.

Its last group puts a curve beside the note: a scoop into it, or a doit or a
fall out of it, each the short one. The item is ticked where every selected
chord has that curve in any length, and then takes it off. Where only some have
it, the others get the short one and those keep their length. A chord holds one
curve into the note and one out of it, so Scoop takes the place of a plop, and
Doit and Fall that of each other. Plop, and the medium and long doit and fall,
have no item: a file or a script gives them.

Ornaments and Tremolos works the same way: a trill, short trill, mordent or turn
over each selected chord, an arpeggio before it, or a tremolo of one to three
strokes on its stem. A chord holds one of each of the three, so another choice
replaces the one there, and a new kind of ornament keeps the sign over it. The
four arpeggios are offered where a selected chord has two notes or more, and go
on those chords alone. A chord of a two-note tremolo takes no tremolo of its
own.

After those, the submenu has a two-note tremolo of one to three strokes, offered
for two selected chords that follow each other in one voice and bar with the
same value, dots included. Each is then written with the value of both together,
so two quarter notes become two half notes, and sounds as long as before.
Choosing the ticked item takes the tremolo off and gives the notes their first
values back; another one changes the strokes. One chord of a tremolo is enough
for either. A longer selection is paired from its start, and offered only where
every chord finds its partner. It is not offered for rests, grace notes,
tuplets, tied notes, or values shorter than an eighth.

The context menu's Text and Signs puts a rehearsal mark or a repeat sign on a
bar: the bar of the first note or rest selected, or the first of the selected
bars. It goes on the top staff drawn there, whichever staff the selection is
on. A part view is different, as described below. The three rehearsal items put
the next letter or number, or the bar's measure number, at the start of the
bar. Letters and numbers that follow in order move on to make room, as they
move back when one is taken off. A measure number is written once and does not
follow later changes to the bars. Segno and Coda stand at the start of the bar;
To Coda, Fine and the D.C. and D.S. items are words that end at its barline.
What the bar already has is ticked, and choosing it again takes it off, while
choosing another kind of rehearsal mark replaces the one there. With only a
rehearsal mark, a segno, a coda or the words of a repeat selected, the items of
its kind act where it stands.

Text… in the same submenu asks for words and one of four kinds. Expressive
words ("dolce") are italic and stand below the staff, or above a staff with
lyrics. Technique words ("pizz.") are upright, above the staff. Both go once in
each part, on the first selected note of its top selected staff, or on the first
rest where no note is selected there. A Tempo Alteration ("rit.") is italic,
above, and goes once, on the top staff drawn there. A Dynamic ("più f",
"sffz", "p sub.") goes where one chosen from the Dynamic menu would, in place
of one already there; the words that are dynamics by themselves are set in
dynamic letters and the rest in italics. With staff words or a dynamic selected
on their own, the dialog opens with them and changes them, another kind turns
them into that kind, and leaving it empty takes them off; otherwise it opens
empty and adds what is typed. A double-click on a dynamic opens it this way,
but not while entering, and Dynamic › Other… opens the dialog on the Dynamic
kind. OK is one step to undo, and Cancel or blank words with nothing to take
off leave no step.

Tempo Mark… asks for words ("Allegro"), a note value, a rate and whether the
rate stands in parentheses, and puts bold words, a metronome mark, or both side
by side over the top staff drawn there, at the first note or rest selected. The
rate is free text, such as "c. 120", and without one there is no metronome
mark. The note value starts from the metre, a dotted quarter in 6/8. Where a
tempo already stands, the dialog opens with it and changes it, and emptying
either half takes that half off. OK is one step to undo, and Cancel or an
unchanged tempo leaves none. A double-click on a metronome mark opens the same
dialog, but not while entering.

In a part view, rehearsal marks, repeat signs, tempo marks and Tempo
Alterations go on the top staff of the score that has anything in the bar, so
they stand over the full score and show in the part. Expressive and Technique
words stay on the part's staff. The menu ticks, and the dialogs open with, what
that top staff holds or the part itself holds, as an imported part may. Where
both hold one, choosing a rehearsal mark or a repeat sign again takes off both,
and the Tempo Mark dialog changes the part's own metronome mark, which is the
one drawn there, else the top staff's tempo, else the part's own tempo words. A
mark that only some other part holds is changed in the full score. With a mark
repeated from another part selected on its own, the items of its kind act where
it is drawn, and Text… changes a repeated Tempo Alteration.

`x` opens Text… and Shift+X the Tempo Mark dialog, while selecting and while
entering, wherever the menu offers them. The press that opens a dialog types
nothing into it, however long the key is held.

A click selects staff text, a metronome mark, a rehearsal mark, a segno or a
coda as it does a dynamic, and Delete takes it off. What it stood on is then
selected, so a second Delete removes that. Words beside a metronome mark are a
mark of their own: taking one off leaves the other, and a metronome mark that
loses its words stays at its note. A rehearsal mark is taken
off every staff that holds it in its bar, and the letters or numbers that
followed it in order move back.

A click on a syllable, its hyphen or its line selects it, and Delete takes it
off; the other syllables stay where they are. A hyphen remains across the gap
only where there was one on both sides: "Twin-kle-y" without "kle" is
"Twin-y", and "Twin-kle star" without "kle" is "Twin star". The note is then
selected, so a second Delete removes that. The hyphens are put right in the same
way when a syllable goes with its note, because the note is deleted, made a rest
or written over. Removing or pasting bars leaves the hyphens at the edges as
they were.

A click on any part of a chord name selects it, and Delete takes it off. The
note or rest it hung on is then selected.

A click on a grace note's head selects that note, and one on its stem or flag
the whole grace note or chord. A digit sets its value; grace notes take no dot.

`G` with Alt (Option on macOS) turns the selected notes or chords into grace
notes of the note after them, which must follow in the same bar or the next;
several in a row become one run. Each gives up its time as if deleted, and loses
what Delete would take with it, such as ties and lyrics. A quarter or longer
becomes an eighth, and a shorter value stays. A grace note that ends up alone and
has a flag is slashed; the notes of a run are beamed without strokes. With only
grace notes selected, the same key turns them back into notes before the note
they led to, which moves the later music as insert does.

While entering, the key works on the note just entered. With a note after it,
that note becomes the grace and the rest of the music is as it was before the
entry. With none, the note waits, still at full size, the caret at its start,
and the next note entered there takes it as its grace note. The key again, a
rest, an arrow, a note entered elsewhere or in another voice, or leaving entry
mode leaves it a note. An undo that takes the main note out again leaves the
note waiting and selected, one note of a run at a time, and a redo brings the
main note back with its grace.

The context menu has Grace Note under Ornaments and Tremolos for notes. With
only grace notes selected it stands at the top level, ticked, beside Slash, which
puts the stroke through the stem on or takes it off.

The `.` key puts one dot on the selected chords, or takes their dots off where
the first of them has any. The context menu's Double Dot puts two, or takes them
off where all have two; no key does. Where no chord is selected, both act on the
selected rests in the same way; beside a selected chord a rest takes no dot. A
whole-bar rest has no value to dot.

A dot or a longer value pushes what follows later, and the plain rests after
the chord or rest in its bar give up the room, apart from dotted rests that are
selected with it; a shorter value pulls what follows earlier, as Delete does,
and the length joins the first rests after it or the end of the bar, so taking
a dot off undoes putting it on. Where the rests after it and the bar's
unwritten end are not enough, the change is refused rather than the bar
overfilled or a note written over, and the status line says there is no room.
It is refused the same way where no written rest could spell the silence left,
as beside an incomplete tuplet. A pickup, or another bar whose music is shorter
than its metre, ends where its longest voice does, so it is not made longer
either. A bar in free time grows or shrinks instead.

In a tuplet a note keeps the ratio when it takes a value or a dot, as a rest
does with a dot, and the tuplet keeps its length, in free time too: a longer
one takes up the rests after it inside the tuplet, and a shorter one moves the
later members earlier and leaves rests at the end. What does not fit is
refused, and the status line says there is no room in the tuplet. A two-note
tremolo takes no new value or dot.

`9`, also on the numpad, or the context menu's Triplet makes a triplet of what
is selected: one note or rest, or two or three that follow one another in a
measure, all of one value without dots. They keep their written value and rests
fill the places left, so an eighth starts a triplet of eighths over a quarter.
The room that takes comes from the rests after it in the measure, and a bar in
free time grows or shrinks instead. While entering, one note or rest makes room
differently: as if the missing length were entered after it, so insert pushes
the later music on and overwrite replaces it. A tuplet never crosses a barline.

The context menu's Tuplet…, or Alt+9 (Option+9 on macOS), makes one of another
ratio. It asks for the number of
notes and how many of the same value they take the space of, 3 and 2 to start
with, each from 2 to 16: 5 in the space of 4, for instance. The rest is as for
`9`, and two equal numbers change nothing. Alt with the numpad's 9 does not open
it.

With notes or rests of one tuplet selected, Tuplet… shows that tuplet's numbers
and gives it the ones typed, in one undo step. The tuplet takes no note from
after it and puts none of its own out: its notes keep their values, the rests
before the last note and any rest that carries something, such as a fermata,
stay, and rests fill the places left. A longer tuplet takes its room from the
rests after it in the measure, a shorter one moves the later music earlier, and
a bar in free time grows or shrinks instead. A change whose tuplet cannot hold
what stays, or for which the measure has no room, is refused.

`9` on a tuplet, or Remove Tuplet, takes off every tuplet the selection is in.
Each note keeps its written value, the rests after the last note of the tuplet
and then those after it in the measure give up the room the longer values need,
and a change without room is refused. Neither command works on selected bars.
The written beams of the measure are cleared, so the time signature beams it
again, except in free time, where they are kept.

`/` breaks the beam between the selected note and the one before it, or joins the
two, as in Finale. With notes selected that follow each other it joins them all
under one beam, or breaks every beam between them where they are joined already.
Two notes with only rests between them are joined or parted over the rests, as in
Finale; a quarter rest or longer ends a beam, so none is made over one, and no
beam goes over a barline. A note inside a written group that turns into a rest
stays under the beam, and one at the end of the group leaves it. `Shift+/` takes
the written beams off the bars of the selected notes, in their voices, and the
time signature beams them again, over no rest. A note entered later in a bar
with written beams joins its neighbours by the time signature.

A note's menu has these under Beams, each only where it does something. Among
them, Secondary Beam Break stops the beams of the sixteenth and shorter before
the selected note and leaves the outermost one running; with notes selected that
follow each other, before the first of them only. It stands where the note and
the one before it are under one beam and both are sixteenths or shorter, is
ticked where the break is there, and then joins the beams again. The break stays
while `/` joins or breaks the beam elsewhere, and `Shift+/` takes it off with
the rest. Deleting a note or changing its length keeps a break between notes
that stay under one beam and still have two beams each; entering notes next to a
break may join the beams there again.

`\`, or Flat Beams under Beams, makes the beam of each group with a selected
note level, and gives the slopes back where all of them are level already, as in
Finale's Speedy Entry. The key is matched by position, so on a Japanese keyboard
it is the `]` (む) key. The browser takes the `¥` and `ろ` keys too; the desktop
app gets neither by position, and takes them only where the layout types `\`
with them and the input method is off. A level beam stays level when the group
is cut in two, joined to another or loses a note, and `/` and `Shift+/` leave
it. MusicXML cannot say it, so an export loses it.

`Alt+Shift+Down` and `Alt+Shift+Up` (Option on macOS) draw the selected notes on
the staff below or above, within the part, as in Finale: a chord goes as a
whole. The notes stay in their voice, so a beam runs on between the staves and
the other key brings them back. Accidentals are written again for the staff they
are read on. Nothing moves onto a percussion staff.

Delete takes the selected notes and rests out of the bar; what follows them in
the bar moves earlier and rests fill the bar up again at its end. A rest
already at the end of a bar is that fill, so deleting it changes nothing. In a
tuplet a deleted note becomes a rest in place, and a bar in free time gets
shorter instead of refilled.

Selected bars stand for every note and rest in them, so the same keys and menu
items act on all of those. Delete leaves each bar a whole-bar rest, which takes
over the bar's dynamics and words, and the bars stay selected.

Edit > Select All (primary+A) selects every bar on every staff. A text field
with the focus keeps the key, and while entering it does nothing.

With bars selected, the page menu's Layout submenu sets where systems and pages
start; see [page-layout.md](page-layout.md) for how the engraver follows it. In
a part view the breaks are that part's own, and in the full score they are the
score's, which no part view follows.

- **System Break** (Enter) and **Page Break** (primary+Enter) start a system or a
  page at the first selected bar, and are ticked where it does; again takes the
  break off. The first bar of the score takes none. A page break taken off takes
  the staff size its page was given in the source with it.
- **Move to Previous System** (Up) takes the bars from the start of their system
  to the last selected one, and **Move to Next System** (Down) those from the
  first selected one to the end of their system.
- **Keep on One System** makes the selected bars a system of their own, and
  **Measures per System** makes systems of 1 to 8 bars: of the selected bars, or
  from a single selected bar to the end of the score. A gathered rest counts as
  one bar.
- **Remove Breaks** takes off every break and kept system in the selected bars.

Moving bars and the two commands that keep bars together may set a line closer
than Otofu does by itself, down to 0.5 of its natural spacing. Bars that still
do not fit are refused, with the number of the first one in the status line;
only Move to Next System then divides them instead. Music added later that no
longer fits divides the system again.

Inserting, deleting and pasting bars leave the breaks where they are; a break on
a deleted bar goes to the bar after it. A change of metre keeps the breaks and
releases the kept systems whose bars it divides anew. After a layout command the
page follows the selected bars where none of them is left in view.

While bars are selected, small signs at the right of the systems show the breaks
of the page and a padlock the kept systems. They are not printed or exported.
While entering, Enter does nothing and Up and Down change the pitch. A button
that has the focus keeps Enter.

With bars selected, the first group of the page menu is Cut, Copy and Paste
(primary+X, C and V), and the second inserts as many empty bars as are
selected, before them (menu only) or after them (primary+B), on every staff,
and selects the new bars. Delete Measures (primary+Delete or primary+Backspace)
takes the bars out of the score on every staff, whichever staves were selected,
and selects nothing. The menu then calls Delete "Clear Measures", since that is
all the Delete key does to bars. A score keeps at least one bar, and staves
with different numbers of bars are refused; both say so in the status line.
Primary is Command on a Mac and Ctrl elsewhere. The keys do nothing, and are
left to the browser, where no bars are selected, while a text field has the
focus, and while entering. The clipboard keys are the browser's own: the page
handles its copy, cut and paste events, and the menu items use the clipboard
API.

Copy puts the selected bars on the system clipboard as text, so they paste into
another document or tab. Cut is Copy followed by Clear Measures in one undo
step, and the bars stay selected; nothing is taken out if the text did not
reach the clipboard. When the browser refuses the menu's Copy, the status line
says the clipboard is not available, but the text is kept for this tab. The
menu's Paste uses that text where the browser refuses to let the page read the
clipboard, and says the same where there is none. Paste replaces what is in the
bars from the first selected one, on the staves from the top selected one
downwards (a copy of more staves than there are below loses the rest), puts in
as many bars as were copied, and adds bars at the end of the score where they
run out. The pasted bars are selected, and one undo reverses the paste. To
insert a copy rather than replace, insert empty bars and paste into them.

What belongs to the place stays: barlines, repeats, endings, key, metre, bar
numbers, changes of instrument with their clefs, rehearsal marks, metronome
marks, tempo words (bold and upright, a guitar position such as "VII" excepted,
or right before their metronome mark), segno and coda are neither copied nor
replaced. Other words are copied with the bars, tempo alterations such as
"rit." among them. Clef changes inside the copied bars come along; the clef the
copy opens in does not. Slurs, hairpins and other lines are copied only where
both ends are in the copied bars. Notes copied from under an octave line that
stays behind still stand where they did on the page, and sound by the lines
over the bars they are pasted into. Accidentals are written again where the key
or the transposition of a bar differs from the one copied, and a note keeps its
sound, between transposing parts and over a [change of
instrument](#changing-the-instrument-inside-a-piece). A paste is refused, with
a message and no change, when the text is not a copy of bars in this
file-format version, when a copied bar's metre is not as long as that of the
bar it would go in (4/4 matches 2/2; free time matches only free time), or when
the staves have different numbers of bars. A bar shorter than its metre, such
as a pickup, stays as short where it is pasted.

A drum cannot be read as a pitch, or a pitch as a drum, so a paste that would
put a note of a drum staff on a pitched one, or the reverse, is refused too,
also between whole parts, as from a flute to a drum set: "Measures with notes
cannot change to or from drums". Empty bars paste either way, and the bars they
go over stay of drums, or pitched, as they were.

A third group of the page menu, menu only, sets what stands on the selected
bars, on every staff but for the clef, the slashes, the instrument and the
brackets:

- Clef sets the clef of the selected staves, and Key the key signature of every
  staff but the percussion ones. A bar of drums among the selected bars keeps its
  percussion clef and takes no key. With one bar selected they hold up to the next
  change, with several over those bars alone, and what was in force before comes
  back. Choosing the value in force before the bars takes a change off. No pitch
  changes: accidentals are written again for the new key. The key is the one the
  top selected staff writes in the first selected bar; a transposing part, and
  each side of a change of instrument, gets the key that sounds the same. The
  new written key that a change of instrument brings does not count as a change
  of key.
  Custom…, under the usual keys and ticked in a signature of your own, asks for
  its signs, such as `Bb F#`: each a letter and a sharp or flat, printed in the
  order typed. Signs that make up a usual key give that key. The dialog opens
  with the signs in force where they can be typed, and OK is off while the text
  cannot be read or names a letter twice. A transposing part gets the signs
  moved by its interval, the flats first; where one would pass a double sharp or
  flat, it gets them as they are.
- Slashes has Slash Notation, a stemless slash on each beat on the middle line
  in place of the notes, and Rhythmic Notation, the notes' rhythm, stems, beams,
  ties and rests with slash heads on the middle line. Either applies to the
  first voice of the selected bars of the selected staves; other voices print as
  written. The notes are kept: choosing the ticked style again takes it off.
  Under Slash Notation chord names, dynamics and words still print, note entry
  changes the notes underneath without showing them, and a click on a slash
  selects its bar. Copied bars keep their style and a paste replaces that of the
  bars it goes over. A bar inserted between two bars of one style gets it.
- Change Instrument… gives the bars of one part to another instrument; see
  [Changing the instrument inside a piece](#changing-the-instrument-inside-a-piece).
- Staff Bracket shows where the selected staves are of two or more parts, and
  sets what joins those parts; see [Brackets and numbers](#brackets-and-numbers).
- Time Signature… asks for the beats in a bar and the beat unit, starting from
  the metre in force at the first selected bar. The beats are one number or
  groups such as `3+2`, 64 in all at most, and OK is off while they cannot be
  read. Groups are printed as typed, the bars are beamed by them, and a rest or
  a note that does not fill its bar stops at the start of each. Abbreviate to C
  or ¢ draws 4/4 as C and 2/2 as ¢; it is off for any other metre and for beats
  in groups. The metre holds over one bar
  or several as Clef and Key do, and the music is divided into bars of the new
  length: a note across a new barline becomes tied notes, and the last bar of
  the score is filled with rests. A bar can come out short before a repeat, an
  ending, a double or final barline, a change of key or instrument, or the end of
  the selected bars. Where only empty bars are divided, they keep their number. It is
  refused, with a message and no change, where a tuplet or a length cannot be
  cut at a new barline.
  Free Time turns the other choices off and takes the metre away: no signature
  is printed, the barlines, notes and rests stay, the beams the metre drew
  become written beams, and a bar is as long as its notes, an empty one as four
  quarters. The dialog opens with it ticked in free time. Choosing a metre there
  divides the free bars as one stretch of music, so their barlines move; a short
  first bar is not kept as a pickup, and a staff that stops before the others in
  a bar gets rests. Undo brings the old barlines back.
- Pickup shows with the first bar of the score selected, and makes that bar, on
  every staff, as short as an eighth, quarter, dotted quarter, half or dotted
  half, whichever of them are shorter than the bar. The bar is then numbered 0
  and the bars after it from 1; None makes it a full bar numbered 1 again, with
  rests before any notes in it. A bar with notes is not made shorter, and the
  status line says to insert a bar before it for the pickup, so choose the
  pickup before entering its notes. It is not offered in free time or while the
  first bar is drawn in a gathered rest.
- Barline puts a single, double or final barline at the right of the last bar.
  In place of a repeat sign it ends that repeat, and takes the endings of that
  repeat off with it.
- Repeat repeats exactly the selected bars; repeat signs inside them go.
  Choosing it again takes the signs off, with the endings that belong to them.
- 1st Ending makes the selected bars the first ending and closes the repeat on
  the last of them. 2nd Ending does it for the bars right after a first ending,
  and is refused with a message anywhere else, since those bars would never be
  played. Right after a second ending the item reads 3rd Ending, and so on: the
  ending before it then closes the repeat too. The number is one above the
  highest of the endings before. Choosing any of them again takes the bracket
  off, and the ending that is then the last has a repeat sign only where its
  numbers ask for one.
- Ending Numbers… shows where the selected bars all lie under one ending. It
  takes a list such as `1, 2` or `1-3`, from 1 to 99, and prints "1, 2." over
  the ending, which is then played on each of those passes. OK is off while the
  list cannot be read. Endings that follow one another share a repeat: the first
  needs the number 1 and a later one cannot take a number an earlier one has,
  and the status line says so. The ones after keep their numbers where the group
  then counts from 1 up with none left out or repeated, and are otherwise given
  the lowest numbers still free, each as many as it had. An ending closes the
  repeat if it has 1 or its lowest number is below the highest of the group, and
  the repeat signs are written and taken off to match.
- Times Played shows only where the last bar closes a repeat without an ending
  over it.

What applies is ticked, and the bars stay selected. After a change of metre the
selection is the bars the selected music now fills, or the first of them where
one bar was selected.

With one note or rest selected instead of bars, Clef sets the clef from that
note up to the next clef change, inside a bar or at a barline, and the clef in
force just before the note takes the change off. It is not offered for a note
drawn on another staff than its own.

Each key press is sent as one batch over the whole selection, so one undo
reverses it.

Keys are matched by physical key, not by the typed character, so they work with
a Japanese input method on (which reports every letter as `Process`).

## Entering notes

The palette's **enter** tool, or `e`, switches to note entry; Escape switches
back. A digit picks the value of the next note, and `0` enters a rest of that
value.

`9` after a note starts a triplet on it: the caret moves to the triplet's next
place, so two more notes complete it. After `9` takes a tuplet off, the caret
stands after the selected note. A key held down acts once.

While entering, a **caret**, a line one staff high in the selection colour, is
shown. A click goes where it is made and moves the caret after the note;
[midi-input.md](midi-input.md#the-caret) says where else the caret goes.

A click asks the engine where on the staff it fell, and the note goes in at
that position:

- In rests, an empty bar, or after the last note of a voice that stops short of
  its bar, the position is rounded to the grid of the entered value.
- On a note, the position is rounded to the nearest start of a note or rest.
- On a percussion staff, an unpitched note is entered at the clicked position.

A click belongs to a staff as far as the notes that take five ledger lines, above
or below, and where two staves reach that far, to the nearer one. Farther out it
enters nothing, and neither does a click on the letters of a title or a credit.

A mouse or a pen resting over the page shows, faint, what a click there would
enter: a note of the chosen value on its line or space, with its stem, its flag,
any sign it would print and its ledger lines, a rest, or a small grace note. It
stands on the column where the note goes, not under the pointer. With Shift it
is the head that would join the chord or the grace note. It follows the value,
the voice, the mode and the modifiers as they change. A note that would be
beamed is shown with the flag it would have alone.

There is no preview where a click would enter nothing, while a button is down,
on touch, while text is typed, or under a menu or a dialog. Nor is there one
where the page does not draw the place yet: in a bar the entry would append, or
on another page. In insert mode the preview looks only a few bars past the one
clicked, so it can show a note where the click then says that it cannot go, as
when the push would leave a tuplet across a barline much later. The preview is
drawn over the page and is no part of it: it is not printed or exported, and a
screen reader is not told of it. The desktop app shows the same, and none while
playing.

The note takes the pitch the key signature gives its line or space. It prints a
sign where an earlier one in the bar would make it read otherwise, and so does
any later note whose reading the entry changes.

What happens to the music already there depends on the entry mode. Entry starts
in **insert**. The palette's insert and overwrite buttons, or `i` while
entering, switch between the two. Option-click (macOS) or Alt-click (Windows
and Linux) uses the other mode for that one click. The status line names the
mode while entering, and after each click names the mode that click used.

A bar shorter than its time signature, such as a pickup, a short last bar or
one split at a repeat, is as long as its longest voice on any staff, a
whole-bar rest aside. Every voice is entered into it up to that length, and no
further: insert carries what does not fit into the next bar, as from any full
bar, and overwrite refuses it.

The palette's **rest** button, under the values, makes a click enter a rest of
the chosen value instead of a note, in the same place and mode. It stays on until
pressed again or until entry ends. Only clicks change with it: keys, `0` among
them, and Shift-click do what they do without it.

Shift-click adds the note to the nearest chord of the voice instead, whatever the
mode. It takes the chord's value and leaves the rhythm alone, so it is refused
where a rest is nearest, and also on a line or space the chord already uses. It
joins that one chord, not the ones tied to it, and is selected by itself.

`0`, also on the numpad, enters a rest of the chosen value at the caret and
moves the caret past it, in the voice and the entry mode a click would use; what
is already there is pushed or replaced as by a note. It does nothing outside
note entry, and a key held down enters one rest. The rest is selected, every
piece of it where it was split over a barline. A rest that fills a whole bar
becomes a whole-bar rest. In overwrite the silence after the caret may be spelled
again, but not the rests before it. Each press is one undo step.

`.` right after an entry, while entering, enters that note or rest again with a
dot, or without one, in the entry mode in force: in insert the later music moves
and what crosses a barline is tied over it, and in overwrite it replaces what it
covers and is refused across a barline, as the note itself would be. It is one
undo step. After another edit or an arrow, with something else selected, or
on a chord with grace notes, `.` acts on the selection as it does while
selecting.

The **grace** button, beside rest, makes a click put a grace note, at the
clicked height, before the note or chord at or right of the click, in the same
bar and in the voice chosen (else the bar's first). Among grace notes already
there it goes after those left of the click. One alone is slashed where it has a
flag; several are beamed without strokes. Where no note follows in the bar, the
click is refused and the status line says so. Shift-click adds the note to the
nearest grace note instead, as a chord; insert, overwrite and Option- or
Alt-click change nothing. Each click is one undo step.

While the button is on, the palette and the digits have a value of their own for
it, an eighth at first, and switching it off brings the former value back. The
button changes what a click does and nothing else: a MIDI key or `0` still
enters a full-size note or a rest, of the value the palette shows. The grace and
rest buttons switch each other off, and both go off when entry ends.

**Insert** puts the note in and moves the later music of the same voice on the
same staff later by its length:

- Rests after the note absorb the move, earliest first, so music past the
  absorbed rests stays where it was. A rest that only partly absorbs it is
  shortened. A rest carrying a fermata or a clef change is moved, not absorbed.
- The move crosses barlines into the following bars. Each bar is filled to its
  own time signature, and a bar without the voice counts as silence.
- A note or chord that would straddle a barline is split there into tied
  pieces, one tie per note. The first piece keeps the articulations, lyrics,
  accidental and anything else that belongs to the attack; the last keeps the
  fermata, a breath mark, doit or fall, and any tie or line that leaves the
  note. A rest is split the same
  way, without ties. The entered note is split the same way too. Notes that
  move over a [change of instrument](#changing-the-instrument-inside-a-piece)
  keep their sound, and pieces on its two sides are not tied.
- When the rests run out before the end of the score, bars are appended to
  every staff, holding whole-bar rests, and the music runs into them. A final
  barline moves to the new last bar.
- Slurs, lyrics, clef changes and the directions of a staff travel with the
  note they belong to. A note entered right before the first note of an octave
  line starts the line. Chord names stay on their beat, and marks for the whole
  score at their place in the bar, on whatever now stands there. Those marks are
  rehearsal marks, metronome marks, segno, coda, tempo words (bold and upright,
  a guitar position such as "VII" excepted, or right before their metronome
  mark) and tempo alterations such as "rit." (italic, set above, and naming
  neither a technique nor a manner of playing, such as "pizz." or "dolce").
  Words that open dashes or a bracket travel with their line. A dynamic on an
  absorbed rest stays at its place too. A tie that would
  jump over the entered note is removed. The notes of a bar in free time are not
  taken out to be moved, so everything on them, chord names and whole-score
  marks included, goes with them.
- Written beams in the bars the move touches are cleared, and the notes are
  beamed by the time signature. They stay where the note only takes the place
  of a rest, so that no other note moves. A bar in free time keeps its written beams,
  since nothing beams it otherwise; a group the move splits or leaves with
  one note is rewritten so that every group still has a start and an end.
- A tuplet or a two-chord tremolo moves whole. A move that would carry one
  across a barline is refused, and so is an entry inside a tremolo. Entry inside
  a tuplet is described below.
- A bar in free time takes what reaches it as extra length, and the move stops
  there; entering into such a bar makes it longer.
- An entry that would need appended bars is refused when the staves have
  different numbers of bars, or a staff ends with a clef change.

**Overwrite** replaces what the note covers, so the bar keeps its length; the
rest of a note it cuts short becomes rests. A note that would run past the end
of the bar, or that starts before a tuplet and runs into it, is not entered.
A note written over one that starts at the same moment keeps its grace notes.
The graces of a note covered from an earlier start go with it, and a rest keeps
none.

**Inside a tuplet** the entered note or rest takes the tuplet's ratio, and the
tuplet keeps its length, so nothing outside it moves. A click on a rest goes to
the nearest place among the rests there that has room for the chosen value; a
click on a note goes to the nearest note or rest of the tuplet, or after the
tuplet past the middle of its last note. In insert it fills rests only, and no
note is replaced: on a note that opens the tuplet, a click or the caret puts it
before the tuplet instead and pushes the tuplet later. In
overwrite it replaces whatever of the tuplet it covers, and what is left of
those is written as rests. A value that runs past the end of the tuplet is
refused, never cut.

The **voice** buttons choose the voice; the default is the bar's own voice.
After a click the entered note is selected, every tied piece of it, and one undo
takes the whole click back.

A **MIDI keyboard** enters notes too, as described in
[midi-input.md](midi-input.md). MIDI, Use MIDI Keyboard turns it on, and the
browser then asks for permission. The choice is remembered: on a later visit
the keyboard is on at once if the permission still stands. The item is there
only in a browser with Web MIDI, such as Chrome, Edge or Firefox; Safari has
none.

## Setting lengths

The palette's **set lengths** tool, or `M`, gives notes their lengths one after
the other: play a melody at one value, press `M`, then press one digit for each
note. The later notes move by themselves. The desktop app has the same mode, and
there the current note also sounds.

It is selecting with a few keys changed. The selected note or rest is the
**current** one, with a caret at its start; a note that a barline cut into tied
pieces is current as a whole, every piece selected. Clicks, menus, `=`, `-`,
`N`, Up and Down, slurs, marks and `R` work as while selecting.

`M` starts on the first note of the selected bars; else on the first note entered
since note entry was last switched on and since the mode last started, where
nothing or just the last entry is selected; else on the selection; else at the
caret, or on the first note of the page. So `M` pressed again after Escape goes
on from the selection rather than from the first note played. Where there is no
note to start on, the status line says so and nothing changes. Escape leaves the
current note selected.

| Key | What it does | Current afterwards |
| --- | --- | --- |
| a digit | gives the current note or rest that length, without dots | the next note or rest |
| Right | leaves it as it is | the next |
| Left | goes back | the one before |
| `.` or `t` straight after a digit or Right | dots the note just left, or ties it to the next note; again takes that off | stays |
| `.`, `t` or `9` at any other time | the same on the current note | stays; after `9`, the note after the triplet |
| `9` straight after a digit or Right | makes a triplet of the note just left and the next two; again takes it off | the note after the triplet |
| `0` | puts a rest before the current note, of that note's value | the rest |
| Delete, Shift+Backspace | takes the current note or rest out, and the later music moves up | the next |
| a MIDI key | gives the current note that pitch; a rest becomes a note | stays |
| a MIDI key after that | first goes on to the next note, passing rests | that note |
| Undo, Redo | one key back or forward | as before, or after, that key |
| `E`, Escape | goes to note entry, or to selecting | |

- At the last note a digit sets it and it stays current, so another digit sets
  it again. A digit with the value the note has already changes nothing and goes
  on. Right goes over empty bars to the music after them; a digit does not.
- A `.` straight after a refused digit does nothing.
- `t` ties to the next note only where that is the same note, and never back.
  The two notes it ties stay two while the mode is on, also when gone back to and
  where one value could write them, so a digit still sets one of them. Only the
  pieces a barline cut read as one note.
- `9` takes the note, which has no dot, and the next two, rests among them, in
  one bar and in no tuplet. All three take the note's value.
- `0` does nothing on a rest, only goes to a rest that already stands before the
  note, and is refused inside a tuplet.
- Delete treats ties, syllables and lines as `R` does. Inside a tuplet it leaves
  a rest.
- A digit gives a grace note its value, which moves nothing, and then its main
  note is current.
- A digit, `.`, `t` or `M` held down acts once, here and everywhere else.

A wrong note is put right by playing the right one and then giving the length.
A note missing right after a rest cannot be put in with `0`, which goes to that
rest: put the note in first, then the rest before it.
Where the rhythm is written first, press `M` on its first note and play the
pitches one after the other. Playing again without Undo changes the next note.
One key replaces a chord by one note, and keys held together make a chord; a tied
note changes with all it is tied to. What a key is written as is described in
[midi-input.md](midi-input.md#what-a-key-is-written-as). After the last note a
further key is refused; press `E` to enter more.

### What moves

- The voice of the current note moves, from that note to the next bar that is
  empty in it: one that lacks the voice or holds only rests with nothing on them.
  That end is remembered while the mode is on, so a melody played into a gap does
  not take the music after the gap with it.
- Rests between notes move along, and rests in a row count as one rest.
- Music is cut at the barlines there are. Each bar keeps its time signature, a
  note that comes to cross a barline is written as tied notes, and it is one note
  again when it no longer does. Rests fill the bar after the last note. A bar
  left empty gets a whole-bar rest, and loses a second voice.
- The room is what the rests and empty bars before the next music hold. When it
  is used up the key is refused: insert measures first. At the end of the score
  bars are added to every staff, and they stay if the music gets shorter again.
- Inside a tuplet the tuplet keeps its length and nothing outside it moves; a
  value that does not fit is refused. A bar in free time grows or shrinks.
- A key is refused where a tuplet, a two-note tremolo or a rest with a fermata or
  a clef change would come to stand across a barline, and where bars would have
  to be added to staves that have different numbers of bars.
- Starting again in a gap whose last bar already has notes counts the music
  after the gap as part of what moves. Insert an empty bar first.

| What | Where it goes |
| --- | --- |
| Lyrics, slurs, articulations, fingerings, grace notes, hairpins, dynamics, words | with their note |
| Chord names, tempo, rehearsal marks, segno, coda | stay at their place in the bar, as do marks on rests that give way |
| A note cut at a barline | the first piece keeps what belongs to the attack; the last keeps the fermata, breath mark, doit or fall and outgoing tie |
| A note over a [change of instrument](#changing-the-instrument-inside-a-piece) | keeps its sound; where it is cut there no tie joins the pieces, which are two notes when you go back to them |
| Pieces that join into one note again | the note keeps the first piece's marks, with the last one's breath mark, doit or fall, and takes the slurs of the later ones |
| Octave and trill lines | stay over their notes |
| A clef change inside a bar | with its note |
| Key and time signatures, barlines, repeats, endings | stay with their bar; notes move across them, pitches stay and accidentals are written again |
| Another voice or staff | never moves in time or on the page; under an octave line that moves with the voice being set, its pitches follow the line |
| The voice being set, under another voice's octave line | keeps its pitches: a note that comes under the line, or out from under it, sounds as before and is written where it then has to stand. The line does not grow over a tie of this voice |
| Written beams | cleared in the bars written, except in free time |
| Ties | kept while the two notes stay neighbours on one pitch; a rest that comes between them, as a triplet may leave one, takes the tie off |

### What else is selected

The keys above are the mode's only while nothing more than the current note or
rest is selected. With several notes selected, by Shift-click or a dragged box,
or with bars selected, keys act as while selecting, on all that is selected, and
there is no caret; a MIDI key does nothing. Left and Right still belong to the
mode where notes are selected. A selected mark is deleted by itself. The mode
goes on afterwards. With nothing selected, only `M`, `E`, Escape, Undo and Redo
of the keys above do anything.

The palette's value buttons show the current note's value and act as the digits;
with several notes or bars selected they choose the value of note entry. Insert,
overwrite, rest, grace and the voices are dimmed. Another document, or a new one,
ends the mode.

## Editing text

Double-clicking written text (title, credit, lyric, chord name, part name, staff
text, rehearsal mark) opens it for typing in place, in the font it is drawn in;
Edit Text in the page menu does the same. The engine says whether there is
editable text at the point; measure numbers, dynamics and metronome marks are
not editable text. A double-click on a metronome mark opens the Tempo Mark
dialog instead, and one on a dynamic the Text dialog.

- Enter or clicking elsewhere commits; Escape cancels. Text committed as it was
  changes nothing, but a part's name that a file hides, which only the heading
  of the part on its own shows, is then printed beside the staves too.
- Emptying a title or a name removes it. Staff text or a rehearsal mark left
  empty, or with only spaces, is taken off, a rehearsal mark as Delete takes
  it off.
- While an input method is composing, the keys are the input method's, so
  Japanese is typed as in any other field.

### Lyrics

Select a note, or bars, and press `v` or choose Text and Signs, Lyrics in the
page menu, while selecting or while entering. A field opens under the note,
where its syllable stands, and moves along the notes of that voice as you type.
The press that opens it types nothing, however long the key is held. A
double-click on a syllable opens the same field there. Rests are passed over,
and so are tied notes without a syllable.

| Key | What it does |
| --- | --- |
| Space | goes to the next note; on a note left empty, also draws the line of the syllable held before |
| `-` | goes to the next note, and the word goes on, without the line of a held syllable |
| Shift+Space | goes to the previous note |
| Tab, Shift+Tab | go to the first note of the next, the previous bar |
| → at the end, ← at the start | go to the next, the previous note |
| ↓, ↑ | go to the next, the previous verse |
| Backspace at the start | goes back to the note before and takes the text along; held down, it stops at the start |
| Alt+Space or Ctrl+Space (Option+Space on a Mac) | types a space inside the syllable |
| Alt+`-` (Option+`-` on a Mac) | types a dash inside the syllable |
| Enter | puts the syllable in and ends |
| Escape | drops what is in the field and ends |

- Each syllable goes into the score as you leave it and is one undo step. The
  page is laid out again each time, so the notes may move under the field.
- A field left empty removes the syllable.
- Backspace at the start takes along the syllable of the note it leaves, even
  where it has been edited or emptied in the field. Where there is none to take,
  a hyphen on the note gone back to is taken back, so that no word is left going
  on.
- Japanese is cut into one kana or kanji to a note, when a composition is
  confirmed. Small kana such as ゃ stay with the one before. To put two on one
  note, press Backspace at the start of the field. Only what is put in is cut
  this way: deleting inside such a syllable leaves it on its note.
- A pasted text is spread over the notes by the same rules, in one step. Where
  it goes into an empty field or replaces all of it, spaces, line ends and
  hyphens at its start are dropped, so that no note is skipped.
- On the last note the field stays, with the cursor after its syllable, so that
  what you go on typing shows there. Where a text runs out of notes, the status
  line says how many syllables are left.
- Undo and Redo in the field take back and restore what was typed on that note
  only. Undo in the top bar ends typing, then takes the last step back.
- Clicking elsewhere, a menu, or a change of view ends typing. A click on a note
  selects it; a click on empty paper selects the note typing was at. While
  entering notes, the syllable goes in before the click enters a note, and the
  selection is not changed by typing.
- Switching to another window and back leaves the field as it was, for a text
  copied from elsewhere.

### Chord names

Select a note, a rest or bars, and press `k` or choose Text and Signs, Chord
Names. A field opens over the staff and moves along its notes, rests, beats and
chord names, so two names can stand over one whole note. A double-click on a
chord name opens the same field there.

| Key | What it does |
| --- | --- |
| Space, → at the end | goes to the next note, rest or beat |
| Shift+Space, ← at the start | goes to the previous one |
| Tab, Shift+Tab | go to the start of the next, the previous bar |
| Enter | puts the name in and ends |
| Escape | drops what is in the field and ends |

- Type a name as it is read: `Cm7`, `Bbmaj7/D`, `F#7(b9)`, `N.C.`. It starts
  with A to G, in either case, or is N.C.; full-width letters are read too.
- Flats and sharps are printed as signs, alterations in parentheses, `o` as °,
  `%` as ø, and a half-diminished chord typed with a 5 as m7(♭5). A suffix
  Otofu does not know is printed as typed.
- What cannot be read stays in the field, and the status line says why.
  Clicking elsewhere drops it.
- Undo, the opening key, an emptied field and ending are as for lyrics.
- A name belongs to its staff and is not shown in the other parts. On a
  transposing staff it is typed as it is printed there.

## Text fonts

The font files are passed to the engine at startup, and the engine reports the
families they contain. The page registers each as a `FontFace` and sizes a run
by the first font's cap height. The draw list calls a text font `serif`; the
page replaces it with the reported families before it reaches the DOM, so the
browser does not pick a system font.
