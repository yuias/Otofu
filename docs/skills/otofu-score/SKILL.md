---
name: otofu-score
description: Write, read, check or change sheet music with the `otofu` command. Use when asked to compose or transcribe a score, arrange or transpose one, fix or edit bars of a `.otofu` file, or say what a MusicXML, MIDI or `.otofu` file contains. For turning a finished score into PDF, images or MusicXML, use otofu-export.
---

# Writing and changing scores with Otofu

A score is written as lines of text, one for each voice of each bar, and the
`otofu` command makes a `.otofu` document of it.

## Before you start

1. Find the command: `otofu` on the `PATH`, else `target/release/otofu` in an
   Otofu checkout. To build it there: `cargo build --release -p otofu-cli`.
2. **Run `otofu guide` and read all of it before you write any music.** It is
   the reference of the text form, and always that of the program you run. The
   same text is in [text-form.md](text-form.md).
3. For instruments other than piano, look up the exact names with
   `otofu instruments`.

## New score

```sh
otofu new --from piece.txt -o piece.otofu   # overwrites piece.otofu
otofu lint piece.otofu                      # put every "error" right
otofu show piece.otofu --bars 1-8           # read your notes back
otofu render piece.otofu -o piece.png       # look at the image
```

## Existing score

```sh
otofu inspect song.musicxml                 # title, parts and their ids, page
otofu save song.musicxml -o song.otofu      # only a .otofu file can be edited
otofu show song.otofu --bars 5-8 --part P1
otofu edit song.otofu changes.txt --dry-run # prints the bars, writes nothing
otofu edit song.otofu changes.txt
```

`show`, `lint` and `inspect` read `.otofu`, MusicXML and MIDI files alike, and
`.musx` files where the program was built with that feature.

## What goes wrong most

- A missing sharp or flat, or a wrong octave, is valid music and no check finds
  it. The key signature changes no note: in G major write `F#4`. Compare the
  output of `show` with what you meant.
- `edit` has no undo and writes over the file. Use `--dry-run`, or `-o` to write
  another file, when the person has not asked for the file itself to change.
- An edited line replaces its whole voice in that bar. Start from the line that
  `show` prints; a mark you leave out is taken off.
- If the person has the file open in an editor, ask them to save first, and to
  open it again after the edit.
- Tell the person of every `lost` hint that `edit` prints.
