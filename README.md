# Otofu

A music engraving engine, with a command line and a notation editor (browser
and desktop) built on it.

![Entering notes in the browser editor: an inserted note pushes the later notes on and ties the whole note across the barline](docs/images/note-entry.gif)

![The opening of Beethoven's Piano Sonata No. 14 as engraved by Otofu](docs/images/engraving-moonlight.png)

## Features

- Engrave MusicXML (partwise and timewise, `.musicxml` and `.mxl`) and MIDI to
  PDF, SVG or PNG
- Read Finale `.musx` files (optional `musx` feature, read only)
- Export a score as MusicXML
- Save a score and its layout settings as a `.otofu` document
- Edit scores in the browser or in a desktop app for macOS and Windows
- Enter notes from a MIDI keyboard (desktop app, and browsers with Web MIDI)
- PDF output with embedded, subsetted fonts; SMuFL music fonts (Bravura)

See [docs/notation.md](docs/notation.md) for the notation that is engraved.

## Requirements

- Rust 1.100 or later
- For the browser build: the `wasm32-unknown-unknown` target, `wasm-pack`, and
  Node.js with pnpm
- macOS only: `iconutil`, to regenerate the app icon
- Access to the private `nod` audio engine repository over SSH. Cargo reads it
  while resolving the workspace, so every build and test needs it once per
  pinned revision, the web build included, although nothing of it is compiled
  there. `.cargo/config.toml` makes Cargo fetch with the system `git`, so the
  SSH key must work for plain `git clone`.

## Setup

Download the fonts into `assets/` (git-ignored). Run this once after cloning:

```sh
./scripts/fetch-assets.sh
```

Set `OTOFU_ASSETS_DIR` to keep the fonts in another directory. Every font is
under the SIL Open Font License, and its licence text is downloaded with it.

## Command line

```sh
cargo run -p otofu-cli -- render score.musicxml -o score.pdf
cargo run -p otofu-cli -- render performance.mid -o performance.pdf
cargo run -p otofu-cli -- render score.musicxml --part P2 -o violin.pdf
cargo run -p otofu-cli -- render score.musicxml --bars 5-8 -o bars.png
cargo run -p otofu-cli -- save score.musicxml -o score.otofu
cargo run -p otofu-cli -- export score.otofu -o score.musicxml
cargo run -p otofu-cli -- export score.otofu --part P2 -o violin.musicxml
cargo run -p otofu-cli -- new --from piece.txt -o piece.otofu
cargo run -p otofu-cli -- edit piece.otofu -e 'bar 5' -e 'P1.2: C3/2.'
```

Commands: `render`, `inspect`, `new`, `save`, `export`, `lint`, `fix`, `show`, `edit`, `guide`,
`instruments`. Run
`cargo run -p otofu-cli -- help <command>` for options. Layout flags are
described in [docs/page-layout.md](docs/page-layout.md).

`lint` reads any file the other commands read and reports what is wrong with its
music: bars of the wrong length, ties and tuplets that do not work out, notes
printed without a sign they need, and more. In a `.otofu` file it also checks
the structure. It exits with 1 on an error, not on a hint. `--json` prints one
object a finding, and `--overlaps` adds marks that stand on one another.

`show` prints any readable file as text, a line for each voice of each bar, such
as `P1.1: D5/4 G4/8 A4 B4 C5`, and names in a comment what that text cannot say.
`--bars 5-8` and `--part P1` choose what is printed; without `--bars` it prints
32 bars at most.

`new --from` builds a score from a script in that text, a file or `-` for
standard input, and writes nothing where the script has an error. `guide` prints
how a script is written; it is [docs/text-form.md](docs/text-form.md).

`edit` changes a `.otofu` file by a script in the same text: each line takes the
place of that voice in that bar, and the rest stays. It names the bars that
changed, and writes nothing where the script has an error. `--dry-run` prints
those bars instead of writing them, and `-o` writes to another file.

PNG output is one image a page, 1568 pixels wide unless `--width` says
otherwise. `--page` writes one page alone, and `--bars` only the systems that
hold those bars. Where there is more than one image, each file name ends in its
page number. The command prints each path with the bars that image holds.

To include the `.musx` reader, build with `--features musx`.

## Browser editor

```sh
./scripts/build-wasm.sh   # writes the bindings to web/src/wasm
cd web
pnpm install
pnpm run dev
```

See [web/README.md](web/README.md) for the front end.

### Deploy

The browser editor is served on `otofu.rly3h.app` by the `otofu` Cloudflare
Worker.

```sh
cd web
cp wrangler.example.jsonc wrangler.jsonc   # once, then set the hostname in routes
pnpm exec wrangler login   # once
pnpm run deploy            # wasm, Vite build, wrangler deploy
```

`wrangler.jsonc` is git-ignored because it holds the account's hostname; only
`wrangler.example.jsonc` is tracked.

## Desktop app

```sh
cargo run -p otofu-app
```

To build a standalone package with the fonts and their licences inside:

| Platform | Command | Output |
| --- | --- | --- |
| macOS | `./scripts/package-macos.sh` | `target/package/Otofu.app` |
| Windows | `.\scripts\package-windows.ps1` | `target\package\Otofu\` |

Neither package is signed or notarised.

## Development

```sh
cargo build
cargo test
```

Tests that need a font skip themselves when `assets/` is missing.

### Golden layout tests

`crates/otofu-engrave/tests/golden/` holds a text dump of the expected layout
for each test score. After a deliberate change to the engraver, regenerate the
files and review the diff before committing:

```sh
OTOFU_UPDATE_GOLDEN=1 cargo test -p otofu-engrave
```

The files depend on Bravura's metrics, so `scripts/fetch-assets.sh` pins the
font to an exact upstream commit.

### Desktop app snapshots

The window tests compare against images in
`crates/otofu-app/tests/snapshots/` (git-ignored). A missing image is written
on the first run; set `UPDATE_SNAPSHOTS=1` to replace existing ones.

### App icon

After editing `crates/otofu-app/icon/otofu.svg`, regenerate `Otofu.icns` and
`otofu.ico` (macOS only):

```sh
cargo run -p otofu-app --example icon
```

### MusicXML validation

`scripts/validate-musicxml.sh` checks an export against the MusicXML schema;
see [docs/formats.md](docs/formats.md).

## Crates

| Crate | Role |
| --- | --- |
| `otofu-model` | Score data model: parts, measures, voices, chords, durations, pitches |
| `otofu-format` | What a file format offers the front ends |
| `otofu-formats` | The formats compiled into this build, one feature each |
| `otofu-musicxml` | MusicXML import and export |
| `otofu-musx` | Finale `.musx` import (read only), behind the `musx` feature |
| `otofu-quantise` | Converting performed onsets and lengths to notated rhythm |
| `otofu-midi` | MIDI file import, on top of the quantiser |
| `otofu-font` | Font loading: SMuFL metadata, glyph metrics, anchors, outlines |
| `otofu-engrave` | Layout engine: spacing, staff placement, line and page breaking |
| `otofu-drawlist` | Backend-agnostic drawing primitives |
| `otofu-render-svg` | SVG output |
| `otofu-render-pdf` | PDF output with embedded, subsetted fonts |
| `otofu-document` | The `.otofu` save format |
| `otofu-playback` | What a score sounds like: bars in playing order, timed notes and tempo, without audio |
| `otofu-audio` | Turns a performance into what the `nod` engine plays; kept out of the engine crates |
| `otofu-midi-input` | Finds the connected MIDI keyboards and hands over their keys; kept out of the engine crates |
| `otofu-session` | A document being edited: pages, undo stacks, hit testing |
| `otofu-text` | Scores in words, for the command line: the text form and edits written in it, findings, names of places and checks of the music |
| `otofu-cli` | The `otofu` command |
| `otofu-app` | The desktop editor |
| `otofu-wasm` | The engine as called from JavaScript |

## Documentation

- [Architecture](docs/architecture.md)
- [Page layout](docs/page-layout.md)
- [Supported notation](docs/notation.md)
- [File formats](docs/formats.md)
- [MIDI import](docs/midi-import.md)
- [Finale import](docs/musx-import.md)
- [Save format versions](docs/document-versions.md)
- [Playback](docs/playback.md)
- [MIDI keyboard input](docs/midi-input.md)
- [Web editor](docs/web-editor.md)
- [Desktop app style](docs/app-style.md)

## License

MIT; see [LICENSE](LICENSE).
