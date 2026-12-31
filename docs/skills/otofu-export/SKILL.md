---
name: otofu-export
description: Turn a score into PDF, PNG, SVG or MusicXML with the `otofu` command, and set its page layout. Use when asked to print, engrave, render or convert a `.otofu`, MusicXML, MIDI or Finale `.musx` file, to extract one part, to fit a score on fewer pages, or to change its paper, margins or staff size. For writing or changing the notes, use otofu-score.
---

# Exporting scores with Otofu

Find the command: `otofu` on the `PATH`, else `target/release/otofu` in an Otofu
checkout (`cargo build --release -p otofu-cli`). `otofu help render` describes
every flag.

| Wanted | Command |
| --- | --- |
| PDF for a print shop (CMYK, the default) | `otofu render score.otofu -o score.pdf` |
| PDF for a screen or a tablet (RGB) | add `--for-screen` |
| PDF with bleed and crop marks | add `--bleed 3 --crop-marks` |
| images to look at | `otofu render score.otofu -o score.png` |
| one page, or the lines with some bars | add `--page 2`, or `--bars 5-8` (PNG only) |
| SVG | `otofu render score.otofu -o score.svg` |
| one part | `otofu inspect score.otofu` for its id, then add `--part P2` |
| MusicXML | `otofu export score.otofu -o score.musicxml`, or `.mxl` |
| an editable document | `otofu save score.musicxml -o score.otofu` |

The input is a `.otofu`, `.musicxml`, `.xml`, `.mxl`, `.mid` or `.midi` file. A
`.musx` file needs the `otofu` of the packaged app, or one built with
`--features musx`; the error message lists what the build reads.

`export` writes `.musicxml` and `.mxl` only. PDF, PNG and SVG come from
`render`. PNG and SVG output is one file a page: with more than one page the
names end in the page number, `score-1.png`.

## Page layout

These flags work with `render`, `save` and `export`. With `save` they are kept in
the document; with `render` they hold for that output alone.

| Wanted | Flag |
| --- | --- |
| other paper | `--paper letter` (`a3` `a4` `a5` `jis-b4` `jis-b5` `letter` `legal` `tabloid`), `--landscape` |
| fewer pages | `--staff-size 1.5` (mm between two staff lines; the default is 1.75), then `--margin 10` |
| larger music | `--staff-size 2` |
| fewer pages for many instruments | `--hide-empty-staves always` |
| at most so many systems on a page | `--systems-per-page 4` |
| ignore the line breaks of the source | `--system-breaks own` |
| ignore all layout of a source file | `--no-source-layout` (no effect on a `.otofu` file) |

## Before you say it is done

- Read the output: `render` prints each path it wrote, with the number of
  pages for a PDF and the bars for a PNG.
- Render a PNG of the same input with the same flags and look at it. The PDF has
  the same layout.
- "no font assets found": run `scripts/fetch-assets.sh` in the checkout, or set
  `OTOFU_ASSETS_DIR` to the directory with the fonts.
- A MIDI file is quantised with default settings, and the command line has no
  flags for them. If the rhythm comes out wrong, the person can import the file
  in the editor, where the settings can be changed.
