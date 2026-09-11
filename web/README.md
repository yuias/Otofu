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

Written text is set in the same faces the engine measured it with: the bytes go
in at startup, the engine reports what they turned out to be, and the page
registers each as a `FontFace` and sizes a run by the first face's cap height.
The drawing list calls a text font `serif`, which the two native backends
resolve against the faces they hold; in a browser that word would be answered
by whatever the reader's system supplies, so the page substitutes the reported
families before it reaches the DOM.
