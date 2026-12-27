# Writing a score as text for Otofu

## What to do

1. Write the script: a header, then the bars, one line for each voice of each bar.
2. `otofu new --from piece.txt -o piece.otofu` (`--from -` reads standard input). It prints every
   error with its line and writes nothing until all are put right. It overwrites `-o`.
3. `otofu lint piece.otofu`: fix errors, look at hints.
4. `otofu render piece.otofu -o piece.png` and look at the picture (`--bars 5-8` for some bars; the
   command prints the files it wrote). Then `-o piece.pdf`.

`otofu show FILE [--bars 5-8] [--part P1]` prints any score as this text. To change a score that
exists, see "Changing a score" at the end.

## Five rules that matter most

- **Every note says its own sharp or flat. The key changes nothing.** In G major write `F#4`; `F4`
  is F natural and is printed with a natural.
- **Every voice line fills its bar exactly.** Add the values up: 3/4 is three `/4`.
- **A note without a value takes the value before it on that line.** The first note of a line needs one.
- `C4` is middle C. The octave number goes with the letter: `B#3` sounds as C4, `Cb4` as B3.
- No barlines `|`, no backslashes. A new bar is a new `bar` line. A comment starts with `%`.

## Examples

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
bar 5
P1.1: C5/4 D5/8( C5 B4 A4)
P1.2: A3/2.
bar 6
P1.1: B4/4 C5/8( B4 A4 G4)
P1.2: G3/2.
bar 7
P1.1: F#4/4 G4/8( A4 B4 G4)
P1.2: D4/4 B3 G3
bar 8
P1.1: A4/2.
P1.2: D4/4 D3/8 C4 B3 A3
```

A song: pickup, two verses, chord names, first and second endings.

```otofu
title "Morning"
part V "Voice"
part P "Piano" clefs=treble,bass
bar 0 short key=F time=4/4 tempo="Andante" metronome=4:84
V: C4/8 E4
V lyrics: The morn-
V lyrics2: And by
P.1: r/4
bar 1 repeat=start
V: F4/4 G4 A4 Bb4
V lyrics: ing light is com-
V lyrics2: and by the wa-
V chords: F@1 Bb@4
P.1: [A3 C4]/1
P.2: F3/2 Bb2
bar 2 ending=1 repeat=end
V: C5/2.( Bb4/4)
V lyrics: ing. _
V lyrics2: ter _
V chords: C7@1
P.1: [Bb3 C4 E4]/1
P.2: C3/1
bar 3 ending=2
V: F4/2. r/4
V lyrics: gone.
V chords: F@1
P.1: [A3 C4 F4]/1
P.2: F2/1
```

Several instruments: a transposing part, a bracket, a second voice, triplets, lines, a change of
metre and key.

```otofu
part Cl "Clarinet in Bb" clefs=treble short="Cl." sounds=-M2
part Va "Viola" clefs=alto short="Va."
part Vc "Cello" clefs=bass short="Vc."
group bracket Cl-Vc
bar 1 key=G time=2/4 tempo="Allegro" rehearsal="A"
Cl: grace{B4/16 C#5} D5/4!f!accent 3{E5/8 F#5 G5}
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

## The lines

| Line | Form |
| --- | --- |
| Header | `title` `subtitle` `composer` `arranger` `lyricist` `copyright`, then `"text"`; a quote inside is written twice |
| Part, before the bars | `part ID "Name" clefs=treble,bass short="Pno." sounds=-M2`. One clef a staff: `treble` `bass` `alto` `tenor` `percussion` `treble-8` `treble+8` `bass-8` `bass+8` |
| Group | `group bracket Vn-Vc "Strings"`; also `brace`, `line` |
| Bar | `bar 1 key=G time=3/4`; bars count from 1, or 0 for a pickup. A bar line alone is a bar of rests |
| Voice | `P1:` or `P1.2:`; a second voice `P1v2:` or `P1.2v2:` |
| Words | `P1 lyrics:`, `P1 lyrics2:` for the second verse |
| Chord names | `P1 chords: C@1 G7/B@3` (name@beat); for a piano `P1.1 chords:` |

**Transposing parts**: `key=` is the concert key; the notes are written as the player reads them.
`sounds=` runs from written to sounding: `-M2` B flat clarinet or trumpet, `-m3` A clarinet, `-M6`
alto sax, `-M9` tenor sax, `-P5` horn in F, `-P8` double bass.

**Beats** count in the lower number of the metre from 1: in 6/8 beat 4 is the fourth eighth.

## Bar items

| Item | Values |
| --- | --- |
| `key=` | `G`, `Cm`, `Bb`, `F#m`, or `2#`, `3b` |
| `time=` | `3/4`, `6/8`, `3+2/8`, `common`, `cut`, `free` |
| `short` | a bar meant to be under its metre, as a pickup. Its staves last alike |
| `tempo="..."` `metronome=4:96` `4.:60` | above the staff; `tempo@3=` puts it on beat 3 |
| `tempo-change="rit."` `rehearsal="A"` | |
| `repeat=` | `start`, `end`, `both`; `times=3` |
| `ending=1`, `ending=2`, `ending=1,2` | on every bar under the bracket |
| `line=` | `double`, `final`, `regular`; the last bar is `final` by itself |
| `sign=` | `segno` `coda` (start of bar); `to-coda` `fine` `dc-fine` `dc-coda` `ds-fine` `ds-coda` (end of bar) |

## Notes and marks

| Write | For |
| --- | --- |
| `F#4` `Bb3` `C##5` `Ebb2` | pitch; `=` after it prints a sign that is not needed, `?` one in brackets |
| `/1 /2 /4 /8 /16 /32 /64 /128 /256 /breve /long`, `/4.` | value, with dots |
| `r/4` `s/4` `r/bar` | rest, rest that is not printed, whole bar of rest |
| `[C4 E4 G4]/2` | chord: value and marks after the bracket |
| `C4/2~` | tie to the same pitch next in the voice; `[C4~ E4]` ties one note |
| `C4/8( D4 E4)` | slur: `(` after the first note, `)` after the last |
| `3{C4/8 D4 E4}` | triplet; `5{` `6{` `7{`, or `9:8{` |
| `grace{D5/8} C5/4`, `slash{D5/8} C5/4` | grace notes before a note; they take no time |
| `clef=bass C3/2` | clef from here on |

Marks follow their note with no space, in the order `~` `)` `(` `!...`: `C5/4)!f!staccato`

| Marks | |
| --- | --- |
| Dynamics | `!ppp !pp !p !mp !mf !f !ff !fff !sfz !sf !fp !rfz !fz` |
| On one note | `!staccato !staccatissimo !accent !marcato !tenuto !up-bow !down-bow !breath !caesura !trill !mordent !inverted-mordent !turn !inverted-turn !fermata !arpeggio !tremolo=3` |
| Words | `!text"dolce"` italic, `!tech"pizz."` upright |
| Hairpins, pedal | `!cresc ... !cresc-end`, `!dim ... !dim-end`, `!ped ... !ped-change ... !ped-end`. They end where the `-end` note starts; `-end=after` ends them after it |
| Octave lines | `!8va ... !8va-end`, `!8vb`, `!15ma`, `!15mb`. Write the pitch that sounds |
| Other | `!finger=1,3,5` from the lowest note up, `!staff=2` (drawn on the other staff of the part) |

**Lyrics**: one syllable for each note that is struck. Rests, grace notes and notes a tie leads to
take none. `Twin-` the word goes on, `_` the syllable before is held, `*` no syllable, `~` a space
within one syllable, `"-"` the letters themselves.

**Not in the form**: glissando, trill line, cue notes, two-note tremolo, special noteheads (ghost
notes among them), nested tuplets, drums other than those below. `show` names them in a comment.

## Drums

On a staff with `clefs=percussion` a drum's name stands where a pitch would. Values, chords, ties,
grace notes and marks are those of notes; there is no `?` or `=`.

| Name | Drum | Name | Drum |
| --- | --- | --- | --- |
| `bd` | bass drum | `tom-high` | high tom |
| `sn` | snare | `tom-mid` | middle tom |
| `stick` | side stick | `tom-low` | low tom |
| `clap` | hand clap | `tom-floor` | floor tom |
| `hh` | closed hi-hat | `crash` | crash cymbal |
| `hh-open` | open hi-hat | `ride` `bell` | ride cymbal, its bell |
| `hh-pedal` | hi-hat, foot | `splash` `china` | splash, china cymbal |
| `cowbell` | cowbell | `tambourine` | tambourine |

`kick`, `snare`, `hihat`, `hihat-open` and `hihat-pedal` are read too.

Write the hi-hat and cymbals in one voice and the drums in a second, so that their stems part.

```otofu
title "Rock beat"
part D "Drums" clefs=percussion
bar 1 time=4/4
D: hh/8 hh hh hh hh hh hh hh-open
Dv2: bd/4 sn bd/8 bd sn/4
bar 2
D: sn/16 sn sn sn tom-high tom-high tom-mid tom-mid tom-low tom-low tom-floor tom-floor grace{sn/8} sn/4!accent
Dv2: bd/4 bd bd bd
bar 3
D: crash/4 r sn/2!tremolo=3
Dv2: bd/4 s/2.
```

A flam is `grace{sn/8} sn/4`, a roll `sn/2!tremolo=3`. Timpani and mallet instruments are pitched:
give them `treble` or `bass` and write notes. In a file read from elsewhere, a drum that no name
says all of (another drum, or another line or head) is `x/`; keep the `x/` to keep it.

## Bar items and whole bars with `edit`

In an `edit` script a bar line changes what it names. An item not written stays.

| Write | Does |
| --- | --- |
| `bar 5 key=F` | the concert key from bar 5 to the next change; every note keeps its pitch |
| `bar 5 time=2/4` | the metre from bar 5 to the next change; the music stays in its bars. Where a bar no longer fits, the edit is refused: send the lines of those bars, or use `rebar` in place of `time=` |
| `bar 5 repeat=start` | the repeat signs of this bar: `start`, `end`, `both`, `none` |
| `bar 8 ending=1` | this bar is under that bracket; bars side by side with the same numbers share one |
| `bar 4 line=double` | the barline at its end |
| `bar 4 tempo="Largo"` | replaces the tempo on beat 1, or adds it; `metronome`, `tempo-change` and `rehearsal` alike |
| `bar 4 tempo=none` | takes every tempo of the bar off; `tempo@3=none` the one on beat 3 |
| `bar 9 sign=fine` | adds the sign; `sign=none` takes every sign of the bar off |

A verb is a line of its own, with no `bar` line above it:

| Verb | Does |
| --- | --- |
| `insert 2 after 4`, `insert 1 before 1` | empty bars on every staff |
| `delete 9`, `delete 9-10` | takes bars out |
| `copy 1-4 to 9` | writes bars 1 to 4 over bars 9 to 12 on every staff, adding bars at the end |
| `copy 1-4 P1.1 to 9`, `copy 1-8 P1.1 to 1 P2` | one staff, over itself or another; a part that transposes otherwise keeps the sound |
| `rebar 5-8 3/4` | changes the metre and divides the music again. `rebar 5 3/4`, one bar, goes on to the next change of metre |
| `transpose all -M2 with-key` | the whole piece a tone lower, key signatures too |
| `transpose 5-8 P1 +M3` | notes and chord names of those bars and staves; the key stays, and signs are printed. No staff named: all |

The script runs from the top. After a verb the lines count the bars as it left them, and need their
`bar` line again:

    insert 2 after 4
    bar 5
    P1.1: C5/4 D5 E5

- Barlines, repeat signs, rehearsal marks and tempo belong to the bar: `copy` leaves those of the
  bars it writes over.
- A cut can part a tie, a slur or a hairpin; `edit` names it (`lost`).
- `rebar` and `copy` are refused where they would leave a bar too short or too long. Where the bars
  of `rebar` do not hold a whole number of new ones, take more in, as far as the last bar, which is
  filled out with rests. `copy` takes full bars; a short one goes only where the whole bar is short. A
  bar that stops short at a repeat sign, an ending or a double bar is allowed, as `lint` has it.
- The interval of `transpose` is `+` up or `-` down, `P` `M` `m` `A` `d`, and a number: `+P8` an
  octave up, `-M2` a tone down, `+m3` a minor third up. It decides the spelling: `+A1` makes C into
  C#, `+m2` into Db. For another key, take the interval between the two: from G into F is
  `-M2 with-key`. A key that would have more than seven sharps or flats is written as its twin.
- `with-key` moves the keys of every staff, so it names no staff; with bars, the old key is back
  after them. `P1` alone is every staff of the part. Drum notes stay. A tie from a moved note to
  one that stays goes (`lost`). For an instrument that transposes, do not `transpose`: its part says
  so with `sounds=`, and `copy` into it keeps the sound.

| Code | Do this |
| --- | --- |
| `bad-verb` | write the verb as in the table; nothing after that line is looked at |

## Errors

```text
error bar-short: bar 5 P1.1 (line 14): 2 1/2 beats written, 3 needed; 1/2 beat is missing from beat 3.5
  P1.1: C5/4 D5/8 B4 A4
```

Here `B4` and `A4` took `/8` from `D5/8`. Meant as a quarter, the last is written `A4/4`.

| Code | Do this |
| --- | --- |
| `bar-short` | add the missing length; for a pickup write `bar 0 short` |
| `bar-long` | take length out, or look for a value carried further than meant |
| `voice-short` | fill the second voice with `s` |
| `no-value` | give the first note of the line a value |
| `unknown-token` | correct the note named; flats are `b`, an octave is needed, marks have no space before them |
| `bad-mark` | use a mark from the tables, on a note that takes it |
| `tie-pitch` `tie-open` | write the same pitch, with its sharp or flat, right after `~`; for a phrase use `( )` |
| `slur-open` `line-open` | give every `(` its `)`, every `!cresc` its `!cresc-end` |
| `drum-staff` | drum names go on a staff with `clefs=percussion`, and pitches do not |
| `tuplet-count` | `3{}` holds three equal parts: `3{C4/8 D4 E4}` or `3{C4/4 D4/8}` |
| `lyrics-count` `lyrics-held` | count the struck notes; use `_` and `*` |
| `chord-name` `beat-range` | write `Am7@3`, on a beat within the bar |
| `voice-repeated` | one line a voice; a second voice is `v2`, the lower staff `.2` |
| `bar-order` | bar lines count up by one; every music line stands under one |
| `no-part` `part-unknown` `staff-unknown` | declare parts first; a piano is written `P1.1`, `P1.2` |
| `bad-item` | correct the header, part, group or bar item named |
| `unknown-line` `string-open` | no Markdown fence or other text; close every quote |
| `unwritable` | replace `x/` from `show` by notes or rests |
| `bar-unknown` `bar-repeated` `bar-range` | name bars `show --bars` has: `5`, `5-8`, `5-`, `#15` (by position), `all` |

`lint` says these of a file, and:

| Code | Do this |
| --- | --- |
| `sign-missing` `structure` | the file is at fault: `structure` is put right by `otofu fix`; a missing sign by writing the bar again |
| `tuplet-open` | write the tuplet again |
| `tie-gap` `word-open` | hint: tie to the next note; finish the word |
| `empty-part` `overlap` | hint: a part with no notes; marks on top of each other (`--overlaps`) |

## Changing a score

`otofu edit` changes a `.otofu` file in place. Make one of another file first:
`otofu save song.musicxml -o song.otofu`.

1. `otofu show piece.otofu --bars 5-8` prints the bars as they are now. Run it again if the person
   may have saved the file since you looked: `edit` works on the file as it is, not as you saw it.
2. Send only the lines that change, each under its `bar` line:

       otofu edit piece.otofu - <<'END'
       bar 5
       P1.2: C3/4 [E3 G3 C4] [E3 G3 C4]
       END

   or `-e 'bar 5' -e 'P1.2: C3/2.'` (single quotes keep the shell off `!` and `"`), or a script
   file in place of `-`.
3. It prints `piece.otofu: bars 5-6 changed`, then what was lost and what `lint` finds in those
   bars. It names a neighbour too where a barline, tie or slur there changed with yours.
   `show --bars 5-6` reads them back.

- **A line says everything about its voice in that bar.** Start from the line `show` printed: a
  mark, tie, `(` or `)` that you leave out is taken off.
- Voices, staves and bars you do not send stay. So do chord names, tempo and other bar items, and
  the lyrics of notes that stay.
- A slur or hairpin over two bars needs the lines of both: `(` or `!cresc` in one, `)` or
  `!cresc-end` in the other.
- `P1.2v2: -` takes a voice out, `P1 lyrics: -` its lyrics, `P1.1 chords: -` the chord names.
- The number after the last bar adds a bar, and the final barline moves to it.
- Titles, parts and groups are changed by their lines: see "Titles, parts and groups with `edit`".

`--dry-run` writes nothing, and also prints the changed bars as they would read. `-o other.otofu`
writes the result there and leaves the file. On any error nothing is written; put the lines named
right and send the whole script again. There is no undo.

**Where the person has the file open**: the desktop app goes on showing the old music, and its Save
asks before replacing yours. Ask them to save their own changes before you edit, and afterwards to
open the file again without saving over it; or leave their file alone and write another with `-o`.
In the web editor, they open the file again.

| Code | Do this |
| --- | --- |
| `lost` | hint: this went with the edit, such as a glissando on a note you changed; tell the person. Where `show` has an `also has:` comment on a bar, `--dry-run` first names what would go |
| `refused` | the score cannot take the change; the message says why, at times without naming a bar. Send fewer bars to find which |

## Titles, parts and groups with `edit`

Header, `part` and `group` lines are written as in a new script. What a line leaves out stays, and a
line that says what is there changes nothing.

| Write | Does |
| --- | --- |
| `title "New"`, `composer none` | sets a title line, or takes it off |
| `part Vc "Cello" clefs=bass short="Vc."` | an id the score does not have adds a part, at the end; `before=Va` puts it above Va |
| `part P1 "Vocals" short="Vo."` | renames; `short=` is the name beside later systems, so change it too |
| `part Va clefs=alto` | the clef the part starts in. Notes keep their pitch, later clef changes stay |
| `part Cl sounds=-M2` | a part that exists keeps its sound: notes and keys are written anew. `sounds=+P1` is concert pitch |
| `part P1 none` | takes the part out |
| `group bracket Vn-Vc "Strings"` | adds a group, or names the one there |

- A new part rests in every bar, with the key, metre, barlines and endings of the others. Lines
  further down the same script write into it, or `copy` does.
- Add first and take out last: a score keeps one part at least.
- After such a line, music needs its `bar` line again.
- A group takes a new part in only where it lands between two of its parts. A new last part stands
  outside: send the group line with the new last id. A group line takes the place of the groups of
  its symbol that lie within it or cross it, so a bracket is widened by naming it anew; one around
  it stays. Groups go only with their parts.
- A part cannot be moved, nor be given more or fewer staves. Add a new part, copy the music over
  and take the old one out.

A piano piece of 16 bars for clarinet and cello instead, in one script:

    part Cl "Clarinet in Bb" short="Cl." sounds=-M2
    part Vc "Cello" clefs=bass short="Vc."
    group bracket Cl-Vc
    copy 1-16 P1.1 to 1 Cl
    copy 1-16 P1.2 to 1 Vc
    part P1 none

`copy` keeps the sound, so the clarinet's notes are written a tone higher; after a pickup copy from
bar 0 (`copy 0-16 P1.1 to 0 Cl`). Chords are copied as they are: `show` the file afterwards and
write anew the bars where an instrument that plays one note at a time has one. Words copied with the
notes stay with them; chord names of the part taken out go with it unless their staff was copied.

For a piano on one staff, add `part P2 "Piano"`, copy `P1.1` to it, write the left hand as `P2v2:`
lines, and take `P1` out.

| Code | Do this |
| --- | --- |
| `respelled` | hint: the part's notes were written anew for its `sounds=`. To keep the written notes instead, send their lines again |
