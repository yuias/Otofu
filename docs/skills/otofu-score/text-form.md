# Writing a score as text for Otofu

You write music as lines of text, and `otofu` makes a score file (`.otofu`) of it. It refuses most
mistakes, with the line and what to write. **A sharp or flat left off, or a wrong octave, is not
noticed**: it is valid music. So before you say a score is done, read your
own notes back with `otofu show` or look at the picture.

## 1. Write a piece

1. Write a script: the header lines, then the bars, one line for each voice of each bar.
2. `otofu new --from piece.txt -o piece.otofu` (`--from -` reads standard input). It prints the
   errors with their lines and writes nothing until all are put right. It overwrites `-o`.
3. `otofu lint piece.otofu`: fix what it calls `error`, look at each `hint`.
4. `otofu render piece.otofu -o piece.png`, and look at the picture. Then `-o piece.pdf`.

Five rules:

- **Every note says its own sharp or flat. The key changes nothing.** In G major write `F#4`: `F4`
  is F natural. The sign goes before the octave: `F#4`, `Bb3`.
- **Every voice line fills its bar exactly.** A bar of 3/4 holds three `/4`.
- **A note without a value takes the value before it on its line.** The first note of a line needs one.
- `C4` is middle C. The octave number goes with the letter: `B#3` sounds as C4, `Cb4` as B3.
- No barlines `|`, commas or backslashes. A mark starts with `!` and touches its note: `D5/4!f`.
  A new bar is a new `bar` line. A comment starts with `%`.

A piano piece. `P1.1` is the upper staff, `P1.2` the lower.

```otofu
title "Minuet in G"
composer "Christian Petzold"
part P1 "Piano" clefs=treble,bass
bar 1 key=G time=3/4
P1.1: D5/4!mf G4/8( A4 B4 C5)
P1.2: [G3 B3 D4]/2 A3/4
bar 2
P1.1: D5/4 G4!staccato G4!staccato
P1.2: B3/2.
bar 3
P1.1: E5/4 C5/8( D5 E5 F#5)
P1.2: C4/2.
bar 4
P1.1: G5/4 G4!staccato G4!staccato
P1.2: B3/2.
```

A song with two verses, chord names and two endings. A pickup is `bar 0 short`, and the last bar is
then usually short by as much.

```otofu
title "Morning"
part V "Voice"
part P "Piano" clefs=treble,bass
bar 0 short key=F time=4/4 tempo="Andante" metronome=4:84
V: C4/8 E4
V lyrics: The morn-
V lyrics2: And when
P.1: r/4
bar 1
V: F4/4 G4 A4 Bb4
V lyrics: ing light com- _
V lyrics2: the eve- ning comes
V chords: F@1 Bb@4
P.1: [A3 C4]/1
P.2: F3/2 Bb2
bar 2 short ending=1 repeat=end
V: C5/2 Bb4/4
V lyrics: ing home,
V chords: C7@1
P.1: [Bb3 C4 E4]/2.
P.2: C3/2.
bar 3 short ending=2
V: F4/2.
V lyrics2: home.
V chords: F@1
P.1: [A3 C4 F4]/2.
P.2: F2/2.
```

Otofu fills the lines and pages itself, so a `break=` of your own is seldom needed.
`render --bars 5-8` draws the whole systems with those bars; it also takes `--page 2`, `--part P1`
and `--paper letter`. `otofu export piece.otofu -o piece.musicxml` writes MusicXML.

## 2. The form

| Line | Form |
| --- | --- |
| Header | `title` `subtitle` `composer` `arranger` `lyricist` `copyright`, then `"text"`; a quote inside is written twice |
| Part, before the bars | `part ID "Name" clefs=treble,bass short="Pno." sounds=-M2`. One clef a staff: `treble` `bass` `alto` `tenor` `percussion` `treble-8` `treble+8` `bass-8` `bass+8`. The ID is yours: letters, digits, `_`, `-`. `instrument="Oboe"` fills in what is left out (`otofu instruments` lists them all) |
| Group | `group bracket Vn-Vc "Strings"`; also `brace`, `line` |
| Bar | `bar 1 key=G time=3/4`. Bars count from 1, or 0 for a pickup |
| Voice | `P1:` for a part of one staff, `P1.1:` `P1.2:` for its staves; a second voice is `P1v2:`, `P1.2v2:` |
| Words | `P1 lyrics:`, `P1 lyrics2:` for the second verse |
| Chord names | `P1 chords: C@1 G7/B@3` (name@beat); for a piano `P1.1 chords:` |
| Instrument | `P1 instrument: "Oboe"`, a change from that bar on (see above) |

A staff that a bar does not name rests; a `bar` line alone is a bar of rests. A second voice fills
its whole bar, with `s` where it is silent. **Beats** count in the lower number of the metre from 1:
in 6/8, beat 4 is the fourth eighth.

**Transposing parts**: `key=` is the concert key; the notes are written as the player reads them.
`sounds=` runs from written to sounding: `-M2` B flat clarinet or trumpet, `-m3` A clarinet, `-M6`
alto sax, `-M9` tenor sax, `-P5` horn in F, `-P8` double bass. `instrument=` sets `sounds=` for you
(`"Clarinet in Bb"` is `-M2`). Chord names over such a part are in
its written pitch too, so put concert ones on the piano.

**A change of instrument inside a piece** is a line under its `bar` line, for the whole part:
`Fl instrument: "Piccolo"`. It holds from that bar to the part's next such line. To go back, name
the instrument before. The notes of a bar under a change, the ones on its own voice lines among
them, are written as that instrument reads them, and `key=` stays the concert key.

```edit
part Fl instrument="Flute"
bar 1
Fl: D5/4 G4/8 A4 B4 C5
bar 2
Fl: D5/4 G4 G4
bar 3
Fl instrument: "Piccolo"
Fl: E5/4 C5/8 D5 E5 F#5
bar 4
Fl instrument: "Flute"
Fl: G5/4 G4 G4
```

- In `new`, the notes under a change are taken as you write them.
- In `edit`, the lines of `instrument:` act first, from the first bar on, wherever they stand under
  their bar: the music up to the part's next change, in the score or the script, is written anew to
  sound as before, moved by octaves where the new instrument could not play it. Then the voice lines
  you sent go in, their notes as written for the new instrument. A line that says what is so already
  does nothing.
- `Fl instrument: -` takes the change at that bar off: what plays before goes on.
- The clef is the instrument's, unless the staff's line in that bar starts with `clef=`.
- `sounds=` after the name says another transposition, `+P1` for concert pitch. Alone, as
  `Fl instrument: sounds=-M2`, it names no instrument, and the part's name tells what plays.
- `short="Picc. 2"` is the name beside later systems. Left out, it is the instrument's, or on the
  way back the part's own. `short=""` prints none, and `short=own` the part's own.
- Not under the first bar, where `part Fl instrument=` says what plays. Not to a plain treble or
  bass staff.
- Drums: `instrument: "Drum Set"` or `"Percussion"` turns every staff of the part to drums, and
  its lines take drum names; a pitched instrument turns it back. In `edit` this takes bars
  without notes: to empty bars that have notes, write them as rests in an edit before this one.
- `show --bars` that starts under a change does not repeat its line: the last one before it tells
  what the notes are written for.
- `sounds=` or `instrument=` on the part line changes only the bars of the part's first instrument.
- A change that no line can state, such as a transposition no interval names, is named
  `% P1 also has: a change of instrument`. `edit` leaves it, and `new --from` loses it.

### Items on the bar line

No spaces around `=`; words go in straight quotes.

| Item | Values |
| --- | --- |
| `key=` | `G`, `Cm`, `Bb`, `F#m`, or `2#`, `3b` |
| `time=` | `3/4`, `6/8`, `3+2/8`, `common`, `cut`, `free` |
| `short` | the bar is meant to be under its metre, and its staves last alike |
| `tempo="Allegro"` `metronome=4:96` or `4.:60` | above the staff; `tempo@3=` puts it on beat 3 |
| `tempo-change="rit."` `rehearsal="A"` | |
| `repeat=` | `start`, `end`, `both`; `times=3` |
| `ending=1`, `ending=1,2` | on every bar under the bracket |
| `line=` | `double`, `final`, `regular`; the last bar is `final` by itself |
| `break=` | `system`, `page`: the bar starts a system or a page of the score (a part's view has its own breaks). Not on the first bar (the pickup, where there is one), which starts both anyway |
| `sign=` | `segno` `coda` (start of bar); `to-coda` `fine` `dc-fine` `dc-coda` `ds-fine` `ds-coda` (end of bar) |

### Notes and marks

| Write | For |
| --- | --- |
| `F#4` `Bb3` `C##5` `Ebb2` | pitch; `=` after it prints a sign that is not needed, `?` one in brackets |
| `Cq#4` `Ctq#4` `Cqb4` `Ctqb4`; `Cn^4` `C#v4` `Cbv4` | quarter tones: `q` a quarter, `tq` three; `^` `v` after `n` `#` `b` are the signs with arrows |
| `/1 /2 /4 /8 /16 /32 /64 /128 /256 /breve /long`, `/4.` | value, with dots |
| `r/4` `s/4` `r/bar` | rest, rest that is not printed, whole bar of rest |
| `[C4 E4 G4]/2` | chord: value and marks after the bracket |
| `C4/2~` | tie to the same pitch next in the voice; `[C4~ E4]` ties one note |
| `C4/8( D4 E4)` | slur: `(` after the first note, `)` after the last |
| `3{C4/8 D4 E4}` | triplet, the values inside; also `5{` `6{` `7{`, or `9:8{` |
| `grace{D5/8} C5/4`, `slash{D5/8} C5/4` | grace notes; they take no time |
| `clef=bass C3/2` | clef from here on, on the first voice of a staff |

Marks follow their note unspaced, in the order `~` `)` `(` `!...`: `C5/4)!f!staccato`

| Marks | |
| --- | --- |
| Dynamics | `!ppp !pp !p !mp !mf !f !ff !fff !sfz !sf !fp !rfz !fz` |
| On one note | `!staccato !staccatissimo !accent !marcato !tenuto !up-bow !down-bow !breath !caesura !trill !mordent !inverted-mordent !turn !inverted-turn !fermata !arpeggio !tremolo=3 !spiccato !soft-accent !stress !unstress !harmonic !open-string !thumb-position !snap-pizzicato !fingernails !stopped !half-muted !open !double-tongue !triple-tongue !scoop !plop !doit !doit-medium !doit-long !falloff !falloff-medium !falloff-long`. `!stopped` is the + sign: stopped horn, left-hand pizzicato, closed hi-hat |
| Words | `!text"dolce"` italic, `!tech"pizz."` upright |
| Hairpins, pedal | `!cresc ... !cresc-end`, `!dim ... !dim-end`, `!ped ... !ped-change ... !ped-end`. They end where the `-end` note starts; `-end=after` ends them after it. Start and end one in the same voice, one at a time on a staff |
| Octave lines | `!8va ... !8va-end`, `!8vb`, `!15ma`, `!15mb`. Write the pitch that sounds |
| Other | `!finger=1,3,5` from the lowest note up, `!staff=2` (drawn on the other staff of the part) |

**Lyrics**: one syllable for each struck note of the voice. Rests, grace notes and notes a
tie leads to take none. `Twin-` the word goes on, `*` no syllable, `~` a space within one syllable,
`"-"` the letters themselves. `_` holds the syllable before: a line runs from it up to the verse's
next syllable, through any `*` (above, `com-` has two notes). Where no syllable follows, write
`*` in place of the `_`.

**Not in the form**, among others: glissando, trill line, line bracket, line of dashes, a sign over
an ornament, cue notes, hidden notes, two-note tremolo, special noteheads, nested tuplets, a key
signature that names its own signs. `show` names what a file has of them (`% P1 also has: ...`); it
stays while its notes do.
A dashed slur shows as `( )` and is named too; `edit` keeps its dashes while its ends stay.
Nor are kept systems (bars held on the system of the bar before) or the breaks of a part's own
view: `show` names them too (`% the bar also has: ...`), and `edit` leaves them as they are, except
that `break=system` or `break=page` on a bar of a kept system ends it there.
Nor is slash or rhythmic notation: `show` names it on its staff (`% P1 also has: slash notation`)
and `edit` leaves it, so notes written into a bar in slash notation do not print.

## 3. Change a score

`otofu edit` changes a `.otofu` file; `otofu save song.musicxml -o song.otofu` makes one.

1. `otofu show piece.otofu --bars 5-8` prints the bars as they are (`--part P1` for one part;
   without `--bars`, the first 32). Run it again if they may have saved since.
2. Send only the lines that change, each under its `bar` line: `otofu edit piece.otofu -` reads them
   from standard input, a script file may stand for `-`, or give `-e 'bar 3' -e 'P1.2: C3/2.'`
   (single quotes keep the shell off `!` and `"`).
3. It prints `piece.otofu: bar 3 changed`, names a bar you sent that is `as it was`, then says what
   was lost and what `lint` finds. An `error` there is in the file: put it right with another edit.
   Look at the bars named: a `bar` line left out puts its lines in the bar above.

A refused script changes nothing. `--dry-run` writes nothing and prints the changed bars as they
would read; `-o other.otofu` writes there and leaves the file. There is no undo.

A new left hand in bar 3 of the minuet:

```edit
bar 3
P1.2: C3/4 [E3 G3 C4] [E3 G3 C4]
```

- **A line says everything about its voice in that bar.** Start from the line `show` printed: a
  mark, tie, `(` or `)` that you leave out is taken off. A `clef=` at the start of the line stays;
  to undo it, write the old clef.
- What you do not send stays, as do bar items, chord names and lyrics of kept notes.
- A slur or hairpin over two bars needs the lines of both.
- `P1.2v2: -` takes a voice out, `P1 lyrics: -` its lyrics, `P1.1 chords: -` the chord names.
- The number after the last bar adds a bar; the final barline moves to it.

### Bars, keys, titles and parts

Verbs, titles, `part` and `group` lines take no `bar` line.

| Write | Does |
| --- | --- |
| `bar 5 key=F` | the concert key from there to the next change; notes keep their pitch |
| `bar 5 time=2/4` | the metre to the next change, the music staying in its bars. Refused where a bar no longer fits: send those bars too, or use `rebar` |
| `bar 4 tempo="Largo"` | sets an item; `tempo=none`, `repeat=none`, `sign=none`, `break=none` take it off |
| `insert 2 after 4`, `insert 1 before 1` | empty bars on every staff |
| `delete 9`, `delete 9-10` | takes bars out |
| `copy 1-4 to 9` | writes bars 1-4 over bars 9-12 on every staff, adding bars at the end |
| `copy 1-4 P1.1 to 9`, `copy 1-8 P1.1 to 1 P2` | one staff, over itself or another, keeping the sound |
| `rebar 5-8 3/4` | a new metre, any `time=` takes, the music divided again, but `free` keeps the bars; `rebar 5 3/4` goes on to the next change |
| `transpose all -M2 with-key` | the whole piece a tone down, key signatures too |
| `transpose 5-8 P1 +M3` | notes and chord names of those bars and staves (none named: all); the key stays |
| `title "New"`, `composer none` | sets a title line, or takes it off |
| `part Vc instrument="Cello"` | a new id adds a part at the end; `before=Va` puts it above Va |
| `part Vc before=Va` | moves Vc above Va, its music with it; `before=none` puts it last |
| `part P1 "Vocals" short="Vo."` | renames; `short=` is the name beside later systems |
| `part Va clefs=alto` | the clefs it starts in, one a staff; notes keep their pitch. More clefs than it has add staves of rests. With fewer, a staff with music becomes a part below |
| `part Cl sounds=-M2` | writes notes, chord names and keys anew to sound the same; `sounds=+P1` is concert pitch |
| `part Fl instrument="Tuba"` | makes it a tuba: clef, `sounds=` and names follow, and it sounds the same, moved by octaves if out of range. Send it alone: a name, `clefs=`, `short=` or `sounds=` on the line stays as written |
| `part P1 none` | takes the part out |
| `group bracket Vn-Vc "Strings"` | adds a group, or names the one there |

- A script runs from the top. After a verb, title, `part` or `group` line, bars are counted as it
  left them, and music needs a `bar` line again.
- `copy` leaves the barlines, repeat signs, breaks, tempo and rehearsal marks of the bars it writes over.
- `rebar` must leave whole bars: where it is refused, take in more bars, as far as the last.
- When bars are put before a pickup or after a short last bar, `edit` fills that bar with rests and
  says so (`filled`); with no pickup left, bars are counted from 1. Any other edit that would leave
  a bar short is refused, with what to write.
- Intervals are `+` up or `-` down, `P` (unison, 4th, 5th, octave), `M` or `m` (the others), `A` or
  `d`, and a number: `+P8` an octave up, `+m3` a minor third up. For another key take the interval
  between the two: from G into F is `-M2 with-key`, which takes no staff name.
- Do not `transpose` for an instrument that transposes: its part says so with `sounds=`.

```edit
insert 1 after 2
bar 3
P1.1: C5/4 D5 E5
P1.2: C3/2.
copy 1-2 to 6
transpose all -M2 with-key
bar 1 tempo="Andante" rehearsal="A"
```

Two bars of introduction for the song, sent as bars 0 and 1. `show` then counts them 1 and 2, and
the old pickup, filled with rests before its notes, is bar 3.

```edit-song
insert 2 before 0
bar 0
P.1: [A3 C4 F4]/1
P.2: F2/1
bar 1
P.1: [G3 Bb3 C4]/1
P.2: C3/1
```

The minuet for clarinet and cello:

```edit
part Cl instrument="Clarinet in Bb"
part Vc instrument="Cello"
group bracket Cl-Vc
copy 1-4 P1.1 to 1 Cl
copy 1-4 P1.2 to 1 Vc
part P1 none
bar 1
Vc: G3/2 A3/4
```

- A score keeps one part at least, so add before you take out. A new last part stands outside a
  group: send the group line again.
- After a pickup, copy from bar 0. Chords are copied as they are: write anew the bars where one note
  must do, as bar 1 here.

**If the person has the file open** in the desktop app, have them save before you edit and reopen it
afterwards without saving over yours, or write with `-o`. In the web editor, reopen it.

## 4. When it is refused

```text
error bar-short: bar 5 P1.1 (line 14): 2 1/2 beats written, 3 needed; 1/2 beat is missing from beat 3.5
  P1.1: C5/4 D5/8 B4 A4
```

Here `B4` and `A4` took `/8` from `D5/8`. Meant as a quarter, the last is written `A4/4`.

Put the first error right first, as others may follow from it, and send the whole script again.
`lint` ends with 1 on an error. `lint` and `edit` take `--json`.

| Code | Do this |
| --- | --- |
| `bar-short` `bar-long` `voice-short` | add or take out length, or look for a value carried further than meant; a second voice is filled with `s` |
| `no-value` | give the first note of the line a value |
| `unknown-token` `bad-mark` `bad-item` `unwritable` `sign-missing` | write what the message shows; keep an `x/` from `show` where it is |
| `tie-pitch` `tie-open` | after `~` comes the same pitch, with its sharp or flat; for a phrase use `( )` |
| `slur-open` `line-open` `tuplet-count` | give every `(` its `)` and every `!cresc` its `!cresc-end`; `3{}` holds three equal parts |
| `lyrics-count` `lyrics-held` | count the struck notes; use `_` and `*` |
| `chord-name` `beat-range` | write `Am7@3`, on a beat within the bar |
| `bar-order` `voice-repeated` | look for a `bar` line missing or misnumbered; a bar has one line for each voice |
| `no-part` `part-unknown` `staff-unknown` | declare parts first; a piano is written `P1.1`, `P1.2` |
| `string-open` `unknown-line` | close the quote; send lines of the form alone, without a Markdown fence |
| `bad-verb` | write the verb as in the table; nothing after that line was looked at |
| `bar-unknown` `bar-repeated` `bar-range` | name bars `show` has: `5`, `5-8`, `5-`, `#15` (by position), `all` |
| `drum-staff` | drum names go on a staff with `clefs=percussion`, and pitches do not |
| `refused` | the score cannot take the change, as the message says; send fewer bars to find which |
| `filled` | hint: rests were put into a pickup or a short last bar that is one no more |
| `lost` | hint: this went with the edit; tell the person. `--dry-run` shows it first |
| `respelled` | hint: the part was written anew for its `sounds=` or `instrument=` |
| `structure` `tuplet-open` | a fault of a file: `otofu fix FILE --in-place`. A tuplet it leaves: send its line as `show` prints it, or written right |
| `tie-gap` `word-open` `range` | hint: a tie to a note that is not next, a word not finished, a note the instrument lacks |
| `empty-part` `overlap` | hint: a part with no notes; marks on top of each other (`lint --overlaps`) |

## 5. Several instruments and drums

A transposing part, a bracket, a second voice, and new metre and key:

```otofu
part Cl instrument="Clarinet in Bb"
part Va instrument="Viola"
part Vc instrument="Cello"
group bracket Cl-Vc
bar 1 key=G time=2/4 tempo="Allegro" rehearsal="A"
Cl: grace{B4/16 C#5} D5/4!f!accent 3{E5/8 Fq#5 G5}
Va: B3/8!p!cresc C4 D4 E4!cresc-end=after
Vc: G2/2~!tech"pizz."
bar 2
Cl: A5/2!fermata!trill
Va: [D4 F#4]/2!text"dolce"
Vav2: s/4 A3
Vc: G2/4 r
bar 3 key=F time=3/4 tempo-change="rit." line=final sign=fine
Cl: G5/4(!dim A5 G5/8. F5/16)!dim-end
Va: F4/2.
Vc: C3/4!8vb D3 E3!8vb-end
```

On a `clefs=percussion` staff a drum's name stands for a pitch. All else is as for notes; there is
no `?` or `=`.

`bd` bass drum, `sn` snare, `stick` side stick, `clap`, `hh` closed hi-hat, `hh-open`, `hh-pedal`
(foot), `tom-high` `tom-mid` `tom-low` `tom-floor`, `crash`, `ride`, `bell` (of the ride), `splash`,
`china`, `cowbell`, `tambourine`.

Put hi-hat and cymbals in one voice and drums in a second, so that their stems part.

```otofu
title "Rock beat"
part D "Drums" clefs=percussion
bar 1 time=4/4
D: hh/8 hh hh hh hh hh hh hh-open
Dv2: bd/4 sn bd/8 bd sn/4
bar 2
D: crash/4 sn/16 sn tom-high tom-mid tom-floor/4 grace{sn/8} sn!accent
Dv2: bd/4 bd bd bd
```
