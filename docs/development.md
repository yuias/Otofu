# Development

How to build, test, package and deploy Otofu. The
[README](../README.md#building) has the first build. For how the crates fit
together, see [architecture.md](architecture.md).

## Access to nod

`otofu-audio` and `otofu-midi-input` use the private `nod` audio engine. Cargo
reads its repository over SSH while it resolves the workspace, so every build
and test needs access once per pinned revision. That includes the browser build
and the command line, although nothing of `nod` is compiled there.

`.cargo/config.toml` makes Cargo fetch with the system `git`, so the SSH key has
to work for a plain `git clone`.

## Fonts

`scripts/fetch-assets.sh` downloads the fonts into `assets/fonts`, which git
ignores. Otofu looks for them in this order:

1. the directory named by `OTOFU_ASSETS_DIR`,
2. `assets/fonts` under the current directory,
3. `assets/fonts` beside the executable or up to three directories above it,
4. the `Resources` directory of the macOS app bundle.

A binary copied out of the repository therefore needs `OTOFU_ASSETS_DIR`, or
`--assets` on the command line.

## Cargo features

`otofu-cli`, `otofu-app` and `otofu-wasm` have one feature for each file format:
`musicxml` and `midi`, on by default, and `musx`, off by default. See
[formats.md](formats.md#cutting-a-format-off).

```sh
cargo build -p otofu-cli --features musx
./scripts/build-wasm.sh -- --features musx
```

## Checks

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features
cargo check -p otofu-wasm --target wasm32-unknown-unknown
pnpm -C web run check
```

Tests that need a font skip themselves when `assets/` is missing, so fetch the
fonts first: without them a run can pass and prove little.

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

The window tests compare against images in `crates/otofu-app/tests/snapshots/`
(git-ignored). A missing image is written on the first run; set
`UPDATE_SNAPSHOTS=1` to replace existing ones.

### The text form

The tests of `otofu-cli` build every example in
[text-form.md](skills/otofu-score/text-form.md), which `otofu guide` prints. A
code block there must be marked `otofu`, `edit`, `edit-song` or `text`.

### MusicXML validation

`scripts/validate-musicxml.sh` checks an export against the MusicXML schema; see
[formats.md](formats.md#validation).

## Browser editor

[web/README.md](../web/README.md) describes the front end and its scripts. Build
the WebAssembly module again after changing a Rust crate: the Vite dev server
reloads only the TypeScript and Svelte sources.

### Deploy

The browser editor is served on `otofu.rly3h.app` by the `otofu` Cloudflare
Worker. Run from `web/`:

```sh
cp wrangler.example.jsonc wrangler.jsonc   # once, then set the hostname in routes
pnpm exec wrangler login                   # once
pnpm run deploy                            # wasm, Vite build, wrangler deploy
```

`wrangler.jsonc` is git-ignored because it holds the account's hostname; only
`wrangler.example.jsonc` is tracked.

## Desktop app

```sh
cargo run -p otofu-app
```

To build a standalone package with the command line, the fonts and all licence
texts inside:

| Platform | Command | Output in `target/package/` |
| --- | --- | --- |
| macOS | `./scripts/package-macos.sh` | `Otofu.app`, `Otofu-<version>-macos-arm64.dmg` |
| Windows | `.\scripts\package-windows.ps1` | `Otofu\`, `Otofu-<version>-windows-x64.zip` |

The macOS bundle is signed ad hoc and not notarised, so the first start of a
downloaded copy has to be allowed under System Settings › Privacy & Security.
The Windows executables are not signed, and need the Visual C++ runtime.

Both scripts need Python 3: `packaging/third_party_notices.py` collects the
licences of the linked crates, and stops at one it does not know.
`package-macos.sh` also runs on Linux, with `cargo-zigbuild`, `zig`, `rcodesign`
and `xorriso`. It links there against `packaging/macos-sdk-stubs`, which lists
the system symbols the app imports; add to it when an update makes the link fail
with "undefined symbol".

After editing `crates/otofu-app/icon/otofu.svg`, regenerate `Otofu.icns` and
`otofu.ico`. This needs `iconutil`, so it works on macOS only:

```sh
cargo run -p otofu-app --example icon
```

## Releases

`.github/workflows/release.yml` packages the desktop app for Windows (x64) on a
Windows runner and for macOS (arm64) on a Linux one. Started by hand, it leaves the packages on the run's
summary page. Started by a version tag, it also drafts a GitHub release with
them, to be published by hand:

1. Set `version` under `[workspace.package]` in `Cargo.toml`, let Cargo update
   `Cargo.lock`, and commit both.
2. Push a tag of the same version with no prefix, such as `0.1.0`. The run fails
   if the two differ.

The runners need access to `nod`. Once, make a key pair without a passphrase,
add the public key to the `nod` repository as a read-only deploy key, and the
private key to this repository as the Actions secret `NOD_DEPLOY_KEY`:

```sh
ssh-keygen -t ed25519 -N "" -C otofu-release -f nod-deploy-key
gh repo deploy-key add nod-deploy-key.pub -R yuias/nod -t otofu-release
gh secret set NOD_DEPLOY_KEY -R yuias/Otofu < nod-deploy-key
rm nod-deploy-key nod-deploy-key.pub
```

GitHub removes a deploy key added by `gh` when that `gh` login is revoked; one
added on the repository's settings page stays.

## Crates

| Crate | Role |
| --- | --- |
| `otofu-model` | Score data model: parts, measures, voices, chords, durations, pitches, and the table of instruments |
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
