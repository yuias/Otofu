# Otofu web editor

The browser editor: a Svelte and Vite application over the engine compiled to
WebAssembly.

## Setup

Run from `web/`:

```sh
../scripts/fetch-assets.sh   # once: downloads the fonts
pnpm install
pnpm run wasm                # builds the engine bindings into src/wasm
pnpm run dev
```

`pnpm run wasm` needs the `wasm32-unknown-unknown` Rust target and `wasm-pack`.
Run it again after changing the Rust crates.

The first run downloads the Paraglide message-format plugin from jsDelivr and
caches it under `project.inlang/`.

## Scripts

| Script | What it does |
| --- | --- |
| `pnpm run dev` | Start the Vite dev server |
| `pnpm run build` | Build into `dist/` |
| `pnpm run preview` | Serve the built `dist/` |
| `pnpm run check` | Compile messages, then type-check with `svelte-check` and `tsc` |
| `pnpm run wasm` | Build the engine bindings (`../scripts/build-wasm.sh`) |
| `pnpm run deploy` | `wasm` with the `musx` feature, `build`, then `wrangler deploy` |

Deployment is described in
[docs/development.md](../docs/development.md#deploy).

## Layout

| Path | Contents |
| --- | --- |
| `src/App.svelte` | The editor window |
| `src/components/` | Top bar, tool palette, page view, status bar, dialogs |
| `src/lib/engine.ts` | Calls into the engine |
| `src/lib/shortcuts.ts` | Reads the key bindings from `shortcuts.json` |
| `src/tokens.css` | Colours, type, spacing and radii, with a dark set |
| `messages/` | Interface text in English and Japanese |
| `shortcuts.json` | Key bindings, shared with the desktop app |

Generated and git-ignored: `src/wasm/` (engine bindings) and `src/paraglide/`
(compiled messages).

Menus, the palette, tooltips and dialogs use [bits-ui](https://bits-ui.com).

How the editor behaves is described in
[docs/web-editor.md](../docs/web-editor.md).
