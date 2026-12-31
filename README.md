# Otofu

A music engraving engine, with a command line and a notation editor (browser
and desktop) built on it.

![Entering notes in the browser editor: an inserted note pushes the later notes on and ties the whole note across the barline](docs/images/note-entry.gif)

![The opening of Beethoven's Piano Sonata No. 14 as engraved by Otofu](docs/images/engraving-moonlight.png)

## Features

- Engrave MusicXML and MIDI files to PDF, SVG or PNG
- Read Finale `.musx` files (read only)
- Edit scores in the browser or in a desktop app for macOS and Windows, with
  the mouse, the computer keyboard or a MIDI keyboard
- Play a score in the desktop app on macOS
- Save a score with its layout settings as a `.otofu` document, or export it as
  MusicXML
- Write and change scores as text from the command line

[Supported notation](docs/notation.md) lists what is engraved.

> [!NOTE]
> Otofu cannot be built from a clone yet: it depends on `nod`, an audio engine
> whose repository is still private.

## Requirements

- Rust 1.100 or later
- For the browser editor only: the `wasm32-unknown-unknown` target,
  `wasm-pack`, Node.js and pnpm

## Building

Run every command from the repository root.

1. Download the fonts into `assets/`, once after cloning:

   ```sh
   ./scripts/fetch-assets.sh
   ```

2. Build and start what you need.

   The desktop editor:

   ```sh
   cargo run --release -p otofu-app
   ```

   The browser editor:

   ```sh
   ./scripts/build-wasm.sh
   pnpm -C web install
   pnpm -C web run dev
   ```

   The command line, as `target/release/otofu`:

   ```sh
   cargo build --release -p otofu-cli
   target/release/otofu render score.musicxml -o score.pdf
   ```

The packaged desktop app and its command line read `.musx` files, and so does the
browser editor that `pnpm -C web run deploy` publishes. For any other build to
read them, add `--features musx` to the `cargo` commands, or
`-- --features musx` to `build-wasm.sh`. To package the desktop app with its
fonts, run `scripts/package-macos.sh` or `scripts/package-windows.ps1`.

## Documentation

- [Quick start](docs/quick-start.md) ([日本語](docs/quick-start.ja.md)): writing
  a score, and which setting to change for what
- [Development](docs/development.md): tests, packaging, deployment and the
  crates
- [All documents](docs/README.md)

## License

MIT; see [LICENSE](LICENSE). The fonts that `fetch-assets.sh` downloads are
under the SIL Open Font License, and their licence texts come with them.
