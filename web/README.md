# The Otofu front end

Svelte and Vite over the engine compiled to WebAssembly. The engine holds the
document; this holds view state and input, and every question about the music
is a call.

```sh
../scripts/fetch-assets.sh   # once: the fonts, which git ignores
npm install
npm run wasm                 # writes src/wasm, which git ignores
npm run dev
```

`npm run wasm` runs the repository's build script, so the bindings always come
from the crate rather than from a copy checked in beside them.

Open a document written by `otofu save`:

```sh
cargo run -p otofu-cli -- save score.musicxml -o score.otofu
```

A page is drawn as SVG elements, one page at a time. Straight strokes are drawn
without antialiasing, since a staff line under a device pixel wide greys out
otherwise. A click is answered by the engine rather than by the DOM, which
would hand back whatever is drawn on top.

Text is set at a guessed cap-height ratio until the browser measures the font
it is actually drawn in.
