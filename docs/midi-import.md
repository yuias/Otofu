# MIDI import and its defaults

A MIDI file records a performance: when a key went down, when it came up, how
hard. A score records what was written: note values on a metrical grid. Import
is therefore a decision at every note, and this document collects the decisions
in one place — what each option means, what Otofu does when nobody chooses, and
where that choice comes from.

The options are named after Finale's Import MIDI File Options dialog, because
that is the vocabulary the editor's users already have. Where a value below is
marked **Finale**, the v27 manual states it; **Otofu** marks a choice this
project made, either because the manual is silent or because the model cannot
hold what Finale holds.

Two front doors read the same options:

```sh
otofu render performance.mid -o performance.pdf
otofu save performance.mid -o performance.otofu
```

and, in the editor, File › Open of a `.mid` (or MIDI › Import MIDI File…),
which shows the dialog and remembers the settings per browser.

## Reading the file

| What | Behaviour |
| --- | --- |
| File formats | Standard MIDI File 0, 1 and 2. Format 2 is read as format 1: nothing here plays the file back, so tracks meant to follow one another read the same as tracks meant to sound together. |
| Timing | Ticks per beat only. SMPTE timecode division is refused rather than guessed at. |
| Events read | Note on/off, and the meta events for key, time, track name and end of track. |
| Events dropped | Tempo, controllers, pitch bend, aftertouch, programme changes, markers. See *Not read yet* below. |
| Empty file | A file with no notes is an error, not a blank score: unlike a piece started by hand, it can only be a mistake. |

Tempo is discarded on purpose. Once the notes are quantised, only where they
fall relative to the beat matters, and the model has nowhere to keep a
ritardando.

## Track and staff layout

| Option | Default | Source |
| --- | --- | --- |
| Tracks Become Staves | **the default** — one part per track that has notes | Finale (the option), Otofu (that it is the default) |
| Channels Become Staves | off — one part per channel, tracks merged | Finale |
| Set Track-to-Staff List | off — one part per row of the mapping dialog | Finale |
| Grand staff split | a part whose notes span both registers is split at F3 (key 53) | Otofu; Finale splits "wide-range tracks" without saying where |
| Format-0 file | grouped by channel, since such a file has one track and no other way to tell instruments apart | Otofu |

### The mapping dialog

One row is one part. A row names tracks (empty = every track) and channels
(empty = every channel), and may filter to a range of keys, transpose, fix the
clef, and split itself over several staves.

| Row setting | Default |
| --- | --- |
| Rows a file opens with | one per track; a format-0 file gets one per channel |
| Filter | none |
| Split | None |
| Name | the track's own name |
| Transpose | none |
| Clef | by register |
| Percussion | on where every note of the row is on channel 10 |

The dialog's **Piano grand staff** button replaces every row with one: all
tracks and channels, named Piano, on a Hand Width Split. It is the one layout
asked for often enough to deserve a button rather than four edits.

Splits:

- **None** — one staff, or two by register when the clef is left to the
  register.
- **Fixed Split** — up to four key ranges, the highest on the top staff. A note
  in no range goes to the nearest one rather than being dropped (**Otofu**:
  losing notes silently is worse).
- **Multiple Split** — notes at one onset go to staves in order from the top,
  two to eight staves. For separating single lines, such as string parts.
- **Hand Width Split** — two staves, right hand above left, by tracking how
  wide each hand is reaching. The span defaults to **14 semitones** (**Otofu**;
  Finale documents neither its algorithm nor its span). A note matched by two
  rows is written on both (**Otofu**; Finale is silent).

## Key signature

| Option | Default | Source |
| --- | --- | --- |
| Use the File's | **the default** — the file's key meta events, C major where it states none | Finale (the option) |
| Infer from the File | off — worked out from the notes, with changes where the music moves | Finale |
| Set | off — one key throughout | Finale |

Inference correlates each measure's pitch histogram against major and minor
profiles. The model holds no mode, so a minor key is written as its relative
major's signature. Every constant below is **Otofu**: Finale writes changes
measure by measure and documents no thresholds.

| Constant | Value | Why |
| --- | --- | --- |
| Window | 9 measures, weighted 1 2 3 2 1 outward from the centre | A single chromatic bar should not move the key. |
| Margin over the key in force | 0.2 correlation | Without it, real pop files flickered 7–12 times where the key never changed. |
| Run before a change is written | 16 measures | Same reason; a passing tonicisation is not a modulation. |
| Run at the end of the piece | 8 measures, if it reaches the last measure | A final key can never have 16 measures of hindsight, so it would never be written at all. |
| Enharmonic fold | −5..=6 — F-sharp major, never G-flat | A choice; the mirror is as defensible. |
| Transposed part | wrapped, not clamped: 8 fifths becomes −4 | Clamping at 7 wrote a key the part does not play in. |

## Time signature

| Option | Default |
| --- | --- |
| Use the File's | **the default** — the file's time meta events and their changes, 4/4 where it states none |
| Set | off — one time signature throughout, ignoring the file |

## Percussion staves

| Setting | Default | Source |
| --- | --- | --- |
| Create Percussion Staves | **off** | Otofu — on would change what every existing file imports as; Finale's default is unverified |
| Channels | 10, General MIDI's | Finale |
| Part name | the track's name, or "Percussion" | Otofu |
| Position | after the pitched parts | Otofu |
| Clef | percussion clef on every staff of the row | Otofu |

A percussion row still applies its split, on untransposed notes.

## Quantisation

Finale reaches these through the Quant Settings button, and Otofu through
MIDI › Quantization Settings. Every default here is **Otofu**: the manual
describes the controls but not the values it ships with.

| Setting | Default | What it does |
| --- | --- | --- |
| Smallest note value | sixteenth | The finest value the grid may write. |
| Rhythm | Mix Rhythms | A beat may be read as a triplet where that fits the performance better. The alternatives are No Tuplets and Space Notes Evenly in Beat, which spreads a beat's onsets evenly over it. |
| Remove notes smaller than | a 64th of a whole note | Below this a note is noise from the keyboard, not an event. |
| Minimize number of rests | on | Prefer a longer written value to a value plus a rest. |
| Soften syncopations | off | |
| Allow dotted rests in simple metres | off | |
| Allow dotted rests in compound metres | on | A dotted rest is how a compound beat's silence is written. |
| Include voice two | **off** | On, notes that overlap without sharing an onset become a second voice, stems down, instead of being cut at the next onset. Off keeps one voice per staff. |
| Grace notes | Convert to Real Notes | A note shorter than the smallest note value is lengthened to it and then snapped. Allow writes it as a grace on the note after it; Remove drops it. Convert is the default because it writes what snapping alone would, except where the beat's grid is finer than the smallest note value — an x/32 metre. |
| Sensitivity level | sixteenth | The grid a note's *end* is measured against, as distinct from its onset. |

Two of Finale's quantisation options have no counterpart: Retain Key Velocities
and Retain Note Durations, because the model holds neither. They wait on a
document format that can carry performance data beside the notation.

## Not read yet

Three of Finale's options are understood but not implemented. Each is a model
change rather than a reading change, which is why none of them is in the
dialog.

- **Tempo Changes.** The decided shape is a direction the model does not have
  yet — a metronome mark carrying a note value, its dots and a number per
  minute — written at the start and at each later change that holds for at
  least a beat, a ramp coalesced to the value it lands on. The same direction
  is what MusicXML's `<metronome>` would read into, which today is skipped.
- **Continuous Data.** Only the sustain pedal (CC64) has anything to map to:
  pedal-down and pedal-up marks on the chord at or after the event. Wanted,
  but low priority. Pitch bend, aftertouch and programme changes have no
  counterpart at all.
- **Convert Markers.** A marker meta event becomes bold words above the first
  chord of the measure it falls in. A rehearsal-mark type in the model would be
  the fuller answer; the words are what is decided for now.

## What the command line cannot choose yet

`otofu render` and `otofu save` import with the defaults above. There is no flag
for the layout, the key or the time signature, and no mapping rows — the
editor's dialog is the only way to set those today.
