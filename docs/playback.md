# Playback

The desktop app plays the score on macOS, through the General MIDI instrument
that comes with the system. Nothing has to be installed. The web editor and the
app on other systems have no playback and show no control for it.

## Using it

- Space, or the Play button in the top bar, plays the score shown and stops
  it. With nothing selected, the next Play goes on from where it stopped; after
  the end it starts over.
- Shift+Space plays from the beginning, whatever is selected.
- With a note, a chord, a rest or a grace note selected, Play starts there and
  goes on to the end. A mark (a dynamic, a lyric) starts where the note or
  chord it belongs to does, and a slur where it begins. Of several selected,
  the earliest counts. A grace note starts at the beat it is played on, so the
  grace notes of that beat sound with it. A part's name, the title, a clef, a
  time signature and a barline are nowhere in the music: with only those
  selected, Play acts as with nothing selected.
- Each Play starts from the selection again, also right after a stop, since it
  is still what was chosen. Clear the selection to go on from where it
  stopped. A note that is played more than once, in a repeat, starts in its
  first pass.
- With bars selected, Play plays those bars once, without their repeats, and
  stops at the end of the last. Only the staves of the selection sound: bars
  of one staff play that staff, and a range over several staves or a
  double-click (every staff) plays all of them. A part view plays that part
  alone. The next Play plays the same bars again.
- Selecting while it plays does not change what plays. Space stops it, and the
  Play after that starts from the new selection.
- A part view plays that part alone, and the full score plays every part.
- A line on the page shows the moment being heard, and stays, paler, where
  playback stopped. The page turns with the music and scrolls to the system
  that plays. After a scroll by hand it stays where it was put until the music
  reaches the next page; after turning to another page by hand it stays there
  until the music arrives on it. A Play that starts
  elsewhere in the score shows that page at once.
- An edit, an undo or another view does not stop the music. It goes on at the
  same bar and the same place in it. The bar is found again by itself, so bars
  put in or taken out before it, a bar made longer or shorter, and another
  tempo do not move it. A moment in a repeat goes on in the same time through
  it, or in the last one that is left. What changed is heard from the next
  note on: a note that sounds goes on to the end it was played with, also
  where it was deleted, shortened or left out of the part view now shown, and
  a note that already began is not started again. Only where the bars before
  it changed length are the notes that sound ended at once. It stops where the
  bar it is in is deleted and, for bars played from a selection, when none of
  them is left. The line that marks where it stopped stays with its bar the
  same way. A part that is renamed goes on with the instrument it has; the
  next Play sets up the new one.
- A note sounds for half a second when it is entered, clicked or moved, with
  the instrument of its part. Entering sounds the note put in. A click on a
  notehead sounds that note alone and a click on a stem its chord. The arrow
  keys and the end of a drag sound the notes moved, at their new pitch. At
  most ten notes sound at once; more stay silent. A rest, a slur and every
  other mark, a block of bars, a marquee, Shift+click, a paste, an undo or
  redo, and a cue note that is silent in Play make no sound, and nothing
  sounds while the score plays. "Play notes while editing" in Settings turns it
  off; it is on by default. A Play right after a note starts a moment later
  than usual, at most one frame.
- The percentage beside the Play button sets the speed, from 50 % to 150 % of
  the written tempo, and applies at once, also while it plays: the music goes
  on at the moment heard, and the notes that sound go on to their ends. The
  choice stays until the app is closed, also for the next document, and is not
  saved. A note sounded while editing lasts half a second at any speed.
- Opening another document stops it and closes the sound device.

The sound device is opened at the first Play or the first note that sounds,
with its current settings, and is the system's default output. The first note
waits for it, about 50 milliseconds. The stream stops after 10 seconds without
sound and starts again with the next one. A device that cannot be opened or
goes away is reported when it stops a Play, and the next Play tries the default
device again. A note that cannot be sounded only writes a line to the
error output, and no note tries the device again for five seconds.

## What is played

- Repeats, repeat counts, and first and second endings. A repeat without a
  start goes back to the start of the piece or to where the last one ended.
- Pickup bars, at the length they are written.
- Ties as one note, also into an ending, when the two notes are played one after
  the other.
- Tuplets, and transposing parts at their sounding pitch.
- Grace notes, on the beat: a 32nd note each, and together at most half of the
  note they belong to.
- Hidden notes. Cue notes are silent unless the source says that they sound.
- Metronome marks, read by the first number in their text. Without one the
  tempo is 120 quarter notes a minute, which includes every imported MIDI file:
  the import does not keep the file's tempo.
- An instrument for each part, chosen from its name, or from its group's name
  where the part is only numbered. The names are recognised in English, Italian,
  German and Japanese; a name that is not recognised is a piano. "Bass" is a
  voice in a part with lyrics.
- Drums, by the line and the head they are drawn with, as the MIDI import draws
  them.
- Dynamics and hairpins, as a note's strength. A note under no mark sounds at
  mf; pppp, ppp, pp, p, mp, mf, f, ff, fff and ffff are 16, 24, 36, 50, 64, 80,
  96, 112, 120 and 127, and a longer run of p or f is the same as four.
  Other text around a mark does not matter ("p dolce", "sub. p", "più f", any
  case); text without one, such as "cresc.", changes nothing. `sf`, `sfz`,
  `sffz`, `rf`, `rfz` and `fz` raise only the chords that start with them, in
  any voice, to at least 112; `fp` is f for those chords and p after, and `sfp`,
  `sfzp` and `sfpp` 112 for them and p or pp after. `pf` and `n` are not understood.
  - A mark counts from where it is written, whichever voice or event holds it
    and whether it is moved by an offset. It also holds on the other staves of
    the part that have no mark at that moment (a staff with a mark of its own
    takes none of another's), as a piano's dynamic written once between the
    hands.
  - Marks are read in written order, so a repeat goes back to what stands at its
    start, and starting in the middle, or playing selected bars, sounds as it does
    after playing up to there.
  - A hairpin goes from the level where it opens to the next dynamic at or
    after its end, in a straight line. That dynamic counts only if it follows
    before another note of the staff and is louder (or softer, for a
    diminuendo) than where the hairpin began; otherwise the hairpin goes 16 up
    or down. The level it reaches holds until the next mark, and a mark inside
    a hairpin ends it there. A hairpin counts on the part's other staves that
    have none at that place. A hairpin that is never closed, and a closing one
    that was not opened, are not played. Levels stay between 1 and 127.
  - A tied note has the strength of its first note, and grace notes the level of
    their chord, without its accent. Drums follow the dynamics too.
  - A note that sounds when it is entered or clicked keeps one strength, mf.
- Articulations, slurs and breath marks, as how long a note sounds of its
  written length, and accents as strength. A note with no mark sounds 95 % of
  its length, so that a repeated note is heard again and a note at the end of a
  bar stops before the barline. Staccato is 50 %, staccatissimo 25 %, tenuto
  100 %, and a staccato with a tenuto (which includes MusicXML's
  "detached-legato") 75 %; the shortest staccato mark counts. A breath mark
  shortens the note it stands on to 75 %, or to the length its other marks give
  if that is shorter. Accent and marcato lengthen nothing; they add 15 and 25 to
  the strength, which stays at 127 or less, and together count as the marcato
  alone. The accent comes on top of the dynamic, a hairpin, and the raise of
  `sf` or `fp`.
  - A slur holds the notes of the voice its first chord is in, from that chord
    up to but not including its last, to their written end (100 %); a staccato
    there is 75 % (portato). Its last chord is not under it, so it ends early,
    like a phrase end. That chord may be in another voice or staff; only its moment
    counts. Slurs inside or across each other hold what any of them holds. They
    go by the written score, so a slur over a barline or a repeat, a start
    in the middle of it, and the second pass of a repeat sound alike. A slur
    written on a grace note belongs to the note it ornaments, as the import
    reads it; one whose end is not a chord of the part is not played.
  - A tied note ends as its last note does, taking that note's marks for its
    own length (staccato on a tied-to quarter note shortens that quarter),
    and has the accent of its first. A note with a tie that is not played, as
    over a repeat, sounds by its own marks.
  - Grace notes keep their length and take no accent. Drums follow the same
    marks. No note is shorter than a tick.

## What is not

- Fermatas, caesuras and pedal.
- Tempo words such as "Allegro" and "rit."
- D.C., D.S., Fine and Coda.
- Trills, mordents, turns, rolled chords, glissandi and tremolos: the written
  note sounds plainly.
- Quarter tones, which sound as a semitone beside them.
- Notes that started before the point playback starts from.

## Where it lives

`otofu-playback` turns a score into bars in playing order, timed notes and
tempos. It depends on `otofu-model` only and builds for the browser.
`otofu-audio` plays the result through the private `nod` engine. It builds on
every system, but only macOS has an output and an instrument for it. Up to 15
parts share one instrument, each on a MIDI channel of its own, and their drums
share channel 10.

Every Cargo build of the workspace needs access to the `nod` repository; see
the requirements in the [README](../README.md).
