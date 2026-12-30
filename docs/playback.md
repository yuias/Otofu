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
  the earliest counts. Where grace notes, of any staff, lead to the moment
  chosen, Play starts with the first of them, so that they are heard; a grace
  note and the note it leads to start at the same place. A part's name, the
  title, a clef, a time signature and a barline are nowhere in the music: with
  only those selected, Play acts as with nothing selected.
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
  playback stopped. While grace notes sound ahead of a beat the line stands at
  that beat, beside which they are drawn, also when they sound at the end of the
  bar before. The page turns with the music and scrolls to the system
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
  it changed length are the notes that sound ended at once. An edit made while
  grace notes sound goes on from the first of them, and ends the notes that
  sound. It stops where the bar it is in is deleted and, for bars played from a
  selection, when none of them is left. The line that marks where it stopped
  stays with its bar the same way. It also stops when parts are added, taken
  out or moved, or a part is given another instrument, and the next Play goes
  on from there. So does a change of instrument inside the piece that is put
  in, chosen anew or taken off, also with its bars, where the part then needs
  another sound: a change between instruments of one sound, as from a B♭ to an
  A clarinet, does not stop it. So does an edit that gives a sound of a part
  its first [quarter tone](#what-is-played), or takes off its last, since the
  instruments have to be loaded again for it; further quarter tones do not stop
  it. A rename in the editor keeps what the part plays. Only a part whose instrument nothing told before is played as its new
  name says, from the next Play, unless an instrument was chosen for it.
- A note sounds for half a second when it is entered, clicked or moved, with
  the instrument that plays its bar. Entering sounds the note put in, from a
  [MIDI keyboard](midi-input.md) as from a click. A click on a
  notehead sounds that note alone and a click on a stem its chord. Up and
  Down, with Shift or not, and the end of a drag sound the notes moved, at
  their new pitch. At most ten notes sound at once; more
  stay silent. A rest, a slur and every
  other mark, a block of bars, a marquee, Shift+click, a paste, an undo or
  redo, and a cue note that is silent in Play make no sound, and nothing
  sounds while the score plays. "Play notes while editing" in Settings turns it
  off; it is on by default. A Play right after a note starts a moment later
  than usual, at most one frame. A quarter tone sounds in tune. Where a note
  gives a part its first one, or the part has just lost its last, the
  instruments are loaded again before the note, which takes about as long as the
  wait for the first note; other notes load nothing.
- The percentage beside the Play button sets the speed, from 50 % to 150 % of
  the written tempo, and applies at once, also while it plays: the music goes
  on at the moment heard, and the notes that sound go on to their ends. The
  choice stays until the app is closed, also for the next document, and is not
  saved. A note sounded while editing lasts half a second at any speed.
- The button after the speed (instruments and volumes) opens the sounds panel:
  one row for each part, with its name (its number where it has none), its
  instrument, its volume, and M and S for mute and solo. It stays open while
  you work in it. Escape, a click outside it or the button closes it; Escape
  with an instrument list open closes only the list. Space plays and stops
  while the panel is open, unless a control of it has the keyboard; the other
  keys that the window handles, such as Delete and the arrows, wait until it
  is closed (the shortcuts of the menu bar are not held back).
  Many parts (30 and more) scroll, and the panel fits a small window.
  - The instrument is "from the instrument" (the one the part's instrument, or
    else its name, gives, which the entry shows) or one of the 128 General
    MIDI programs, in their 16 families. A list shows the families, and the one
    of the instrument chosen is open. The names are in English and in
    Japanese. Where the part [changes to another
    instrument](#what-is-played) inside the piece, the choice is for its own
    instrument: the others keep their sounds. An instrument with the same sound
    as the part's own shares its choice.
  - Volume, mute and solo hold for every instrument of a part.
  - The volume is a slider from -60 dB to +4 dB in steps of 1 dB, with the
    number beside it. The arrow keys move it by a step when it has the
    keyboard, and a double click puts it back to 0 dB. A part cannot go
    louder than +4 dB, since a volume is MIDI controller 7, which is at 100 of
    127 by default. Dragging it does not set the music up again, except for
    drum parts (below).
  - The instrument and the volume are saved with the document (not in undo, so
    undoing an edit leaves them, and a change marks the document unsaved), and
    a recovery copy has them. Changing the part's instrument in the [panel of
    instruments](web-editor.md#instruments) drops the one chosen here and
    keeps the volume, and Undo brings it back. A document that is opened plays
    with them from the first Play and sounds its notes with them. A new
    instrument is heard from the next Play and in the next note that sounds
    for editing, which opens the instruments again; the music that plays goes
    on with the one it has, because loading the instruments again takes a
    moment and cuts the notes.
  - Mute and solo are not saved, do not mark the document unsaved, and last
    until another document is opened. The button of the panel shows a dot and
    its accent colour while any part is muted or soloed, also with the panel
    closed. While a part is soloed, the parts that are not are silent. Mute
    wins over solo: a part that is both is silent. What plays is what the
    view, the bars selected, and mute and solo all allow, so a part view of a
    part that is not soloed is silent.
  - A part that is left out, or muted, falls silent at the next audio buffer
    (a few hundredths of a second after the click), with the notes that sound,
    and its notes are taken out of the music at the moment heard. A volume is
    heard in the same time. Two things ring on: the reverb of the instrument,
    which fades in about a second, and a drum that was already struck, such as
    a cymbal, which sounds to its own end.
  - A drum part has no instrument to choose: its row says "Drums". A part is
    a drum part when, in a bar that its first instrument plays, a staff of it
    has a percussion clef or it has a note without a pitch; a part that mixes
    pitched and drum notes there counts as one, and its pitched notes keep the
    instrument they had. A part that takes up drums only
    [for some bars](web-editor.md#drums-for-some-bars) keeps its choice, and
    those bars sound as drums whatever it is. Drums share the
    channel of the instrument, so their volume is in the strength of each note:
    it acts on the notes that begin after the change, the music is set up
    again at the moment heard for each step of the slider, and notes that
    sound go on at the old level. For silence, use mute.
  - Which drum a note is comes from the source where it says so: a Finale file's
    percussion map, a MIDI file's key and a MusicXML part's `midi-unpitched` are
    kept with the note. A note with none, such as one entered by hand, takes the drum of a note
    of the part on the same line with the same head, else the usual drum set's
    for that line and head, else the one the part's name names.
- Opening another document stops it, closes the sound device, and forgets mute
  and solo.

The sound device is opened at the first Play or the first note that sounds,
with its current settings, and is the system's default output. The first note
waits for it, about 50 milliseconds. The stream stops after 10 seconds without
sound and starts again with the next one. A device that cannot be opened or
goes away is reported when it stops a Play, and the next Play tries the default
device again. A note that cannot be sounded only writes a line to the
error output, and no note tries the device again for five seconds.

## What is played

- Repeats, repeat counts, and first, second and later endings. A repeat without a
  start goes back to the start of the piece or to where the last one ended.
- Jumps: "D.C." and "D.S." go back at the end of the bar their words are
  written in, once each: "D.C." to the start, "D.S." to the nearest segno
  before the bar, and a "D.S." with none does nothing. The words are read as a
  whole, in any case and with or without dots ("D.C. al Fine", "Da Capo",
  "dal segno", "DS"), so "Finale", "accel. molto al fine" and "Capo 4th fret"
  do nothing, and neither does a rehearsal mark. A mark belongs to the bar of
  the note it hangs on, whatever its offset, and the same mark in several
  staves or parts is one.
  - After a jump the repeats are not taken, only the last ending of each group
    of endings is played, and "Fine" ends the piece after its bar. Before a
    jump "Fine" does nothing, so a repeat before it is played the first time.
    A jump in a repeated section waits for the last pass, and a jump in a bar
    that also closes a repeat comes after the repeat. A jump in a first
    ending is not reached, since that ending is played on the first pass
    only, and the repeat goes back.
  - With "al Coda", the music leaves at the end of the bar that says "To Coda"
    (or "al Coda"), or without such words at the first coda sign, and goes on
    at the last coda sign, or the word "Coda", after it. Without a coda after
    that point, "al Coda" plays on to the end. A coda that is passed by
    playing straight on is just played.
  - The words and signs are all there is: the signs come from MusicXML, and
    `<sound>` is not read. A Finale file has the words only, since the import
    reads no segno or coda sign, so its "D.S." does nothing and its "D.C." goes
    to the start. Play from a note in a bar that a jump leaves out (after
    the "Fine", or between "To Coda" and the coda) acts as with nothing
    selected, as it does for a bar that an ending leaves out.
- Pickup bars, at the length they are written.
- Ties as one note, also into an ending, when the two notes are played one after
  the other.
- Tuplets, and transposing parts at their sounding pitch.
- Quarter tones, in tune. One is played as the key below it, on a MIDI channel
  that is tuned 50 cents up: C a quarter flat is B and 50 cents. A part has such
  a channel for each of its sounds that plays one, tuned when the instruments
  are loaded, so no pitch is bent while the music plays: a chord can mix them
  with other notes, and a note that rings on keeps its pitch. A tie between two
  spellings of one pitch is one note.
- Grace notes, ahead of the beat: the note they lead to starts on its beat with
  its whole length, and they sound right before it, a 32nd note each.
  - They take their time from what stands before the beat in their voice, as
    played. The note before ends that much earlier, and its marks act on what is
    left of it, so a slurred note leads into the grace notes and a staccato is
    half of the shorter note. A rest gives its end. On the first beat of a bar
    the time is in the bar played before, so after a repeat or a jump it comes
    from the note really heard before; a voice with nothing there counts as
    resting.
  - A run takes at most half of that note or rest, and its grace notes are
    shorter in equal parts: eight after an eighth note last 120 ticks each (16
    ms at quarter = 120).
  - Other voices, staves and parts are not moved. A note tied into the note with
    grace notes is held under them.
  - Where nothing in the voice is played before the beat, at the start of the
    piece or of selected bars, the grace notes are on the beat and take at most
    the first half of their note. So they are where what stands before is too
    short to give each a tick.
  - A tempo mark on the note does not change its grace notes, which are before
    it.
- Hidden notes. Cue notes are silent unless the source says that they sound.
- Bars in slash or rhythmic notation as their notes are written, printed or
  not: an empty bar under slashes is silent. Mute the part for silence where it
  has notes.
- Metronome marks, read by the first number in their text. Without one the
  tempo is 120 quarter notes a minute, which includes every imported MIDI file:
  the import does not keep the file's tempo.
  - Tempo is read in written order, so a repeat goes back to the tempo written
    at its start, and starting in the middle, or playing selected bars, sounds
    as it does after playing up to there, also inside a gradual change or a
    hold.
- Tempo words, where no metronome mark stands at the same moment (also in
  another part, and an unreadable mark does not count). A word counts when it
  is a whole word of the text, in any case, so "Molto allegro ma non troppo" is
  allegro and "largamente" is nothing; of several, the longest counts. The rate
  is in beats of the metre (a dotted quarter in 6/8, a half note in 2/2, an
  eighth in 5/8, a quarter in free time): grave 40, largo 50, lento 54,
  larghetto 62, adagio 70, andante 80, andantino 88, moderato 108, allegretto
  114, allegro 132, vivace 164, presto 184, prestissimo 200. A result outside 5
  to 1000 quarter notes a minute is ignored. "a tempo" goes back to the tempo
  from before the gradual changes since a tempo was last set, and does nothing
  without one; "Tempo I" and "Tempo primo" go to the first tempo set before
  them, or to 120. Other words, such as "meno
  mosso", "Slowly", "Swing", "Tempo di valse", "In tempo" and a bare number,
  change nothing, nor do rehearsal marks.
- Gradual changes: "rit.", "ritard.", "ritenuto", "rall." and "allargando"
  slow to 75 % of the tempo, and "accel." and "stringendo" speed up to 133 %,
  short or written out, in a step at each eighth note, and reach it where the
  change ends: at the next mark or word that sets a tempo, at the end of the
  dashes or line bracket written right after the words (a bracket's last note
  included), or at the start of the fourth bar after the one the words are in,
  whichever is first. A slowing that reaches
  its own end, with music after it, is back at the tempo from before, since
  scores write far fewer "a tempo" than "rit."; a faster tempo stays until a
  mark, a word or "a tempo". A text with such a word is a gradual change
  before it is anything else ("rit. al Adagio" slows). A change of the same
  direction that begins while one runs, as another part's "rit." a little
  later, is the same change; the opposite direction cuts it short. "no rit.",
  "senza rit." and "rit. last time" change nothing: the last would slow every
  pass.
- Fermatas and caesuras stretch time, not the written length: the tempo is
  divided by 1.25, 1.5, 2, 3 or 4 for a very short, short, normal, long or very
  long fermata, for as long as its event lasts (a rest too, to the end of the
  bar at most), and by 3 for the last eighth note of an event with a caesura.
  The tempo that holds there comes back afterwards, also when a mark or a step of
  a gradual change falls inside. Fermatas at one moment in several parts are one
  hold, as long as the shortest event and of its shape, and of fermatas that end
  together only the shortest event counts; holds that still overlap use the
  largest divisor. A hold that ends at a beat that grace notes lead to is over
  when they start, unless another goes on past the beat. The tempo does not go
  under 5.
- An instrument for each part: the one chosen in the sounds panel, or else that
  of the instrument the part holds (`instrument` in the file), or else the one
  its name gives, or its group's name where the part is only numbered. The
  names are recognised in English, Italian, German and Japanese; a name that is
  not recognised is a piano. "Bass" is a voice in a part with lyrics.
- A change of instrument inside the piece: the bars under it play the General
  MIDI sound of its instrument, on a MIDI channel of their own. No sound is
  switched while the music plays, so a start anywhere, a repeat and a jump play
  each bar with its own, and a note that rings over a change keeps its sound.
  Coming back, and another instrument with the same General MIDI program, use
  the channel that has it. So does a change that leaves the part with the
  instrument its name already tells, which sounds as the part does. An
  instrument that is not known, or has no program, plays with the part's own
  sound: a change that names none is not known where the part holds an
  instrument and its name means one of another family. A tie over a change to
  another sound is not joined, so each note sounds by itself. The sustain pedal
  of the part holds all of its sounds.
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
  "detached-legato") 75 %; the shortest staccato mark counts, and a spiccato
  is as short as a staccato. A breath mark shortens the note it stands on to
  75 %, or to the length its other marks give if that is shorter. Accent and
  marcato lengthen nothing; they add 15 and 25 to the strength, and a soft
  accent or a stress adds 8. The strength stays at 127 or less, and of several
  such marks only the strongest counts. The accent comes on top of the dynamic,
  a hairpin, and the raise of `sf` or `fp`.
  - On a hi-hat of a drum part, "open" and "half-stopped" sound a closed one as
    the open hi-hat, and "stopped" (the plus) sounds an open one as the closed.
  - The other playing marks are silent: harmonic, open string, thumb position,
    snap pizzicato, fingernails, double and triple tongue, unstress, and open,
    half-stopped and stopped on anything else. General MIDI has no such sound
    on a part's instrument, and a harmonic is written where it sounds.
  - Scoops, plops, doits and falls are silent: they change neither how long a
    note sounds, nor its strength, nor its pitch.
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
    and has the accent and the hi-hat of its first. A note with a tie that is
    not played, as over a repeat, sounds by its own marks.
  - Grace notes keep their length, take no accent and are not opened or
    closed. Drums follow the same marks. No note is shorter than a tick.
- The sustain pedal, for the whole part: it holds the notes that end while it
  is down until it comes up, and no note's length changes. A down goes down, an
  up comes up, and a change comes up and goes down again 30 ticks later (4 ms at
  quarter = 120). Drums have none.
  - The marks are paired as they are drawn: on each staff and side separately,
    in the order they are collected (a pedal that asks for no side is below the
    staff, above a staff with lyrics). A down while one is down ends it there,
    unless it is written at the same moment, which is a sign and a line written
    together and one pedal. An up, or a change, with nothing down says nothing.
    A pedal that is never released lasts to the end of the score, as it is
    drawn. The pedals of the staves of a part add up, so a piano's is written on
    either hand.
  - Marks are read in written order, so a repeat goes back to what stands at its
    start. A bar starts with the pedal down only where the score has it down
    there. A pedal that goes down at the start of a bar comes up and down again
    when the music jumps to that bar. Starting in the middle, or playing
    selected bars, sounds as it does after playing up to there.
  - The pedal comes up when playback stops or ends, and is set to what the score
    says where playback starts or moves to (a pedal that was down comes up
    first, so the old notes do not ring on), also after an edit, another view or
    another speed while it plays. A staff that is not heard still gives its
    part the pedal; a part that is not heard has none.

## What is not

- Trills, mordents, turns, rolled chords, glissandi and tremolos: the written
  note sounds plainly.
- Notes that started before the point playback starts from.

## Where it lives

`otofu-playback` turns a score into bars in playing order, timed notes and
tempos. It depends on `otofu-model` only and builds for the browser.
`otofu-audio` plays the result through the private `nod` engine. It builds on
every system, but only macOS has an output and an instrument for it. Each part
has a MIDI channel of its own, one more for each further sound it changes to,
and one for each of its sounds that plays quarter tones. Up to 15 of these share
one instrument, with their drums on its channel 10,
and more of them open another instrument.

Every Cargo build of the workspace needs access to the `nod` repository; see
[Access to nod](development.md#access-to-nod).
