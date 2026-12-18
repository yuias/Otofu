# Playback

The desktop app plays the score on macOS, through the General MIDI instrument
that comes with the system. Nothing has to be installed. The web editor and the
app on other systems have no playback and show no control for it.

## Using it

- Space, or the button left of Undo, plays the score shown and stops it. The
  next Play goes on from where it stopped; after the end it starts over.
- Shift+Space plays from the beginning.
- A part view plays that part alone, and the full score plays every part.
- A line on the page shows the moment being heard, and stays, paler, where
  playback stopped. The page follows it until the page is scrolled or turned by
  hand, and again once the music reaches the page shown.
- An edit, an undo or another view stops playback. Opening another document
  stops it and closes the sound device.

The sound device is opened at the first Play, with its current settings, and is
the system's default output. A device that cannot be opened or goes away is
reported, and the next Play tries the default device again.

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

## What is not

- Dynamics, hairpins, articulations, slurs, fermatas, breath marks and pedal:
  every note has the same strength and its full written length.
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
