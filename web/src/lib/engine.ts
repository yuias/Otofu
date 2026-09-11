// Loading the engine, and the fonts it is opened with.
//
// wasm-pack `--target web` produces an ESM whose default export must be
// awaited before anything else in it can be called.
import init, { Otofu } from '../wasm/otofu.js';
import bravura from '../../../assets/fonts/Bravura.otf?url';
import metadata from '../../../assets/fonts/bravura_metadata.json?url';
import glyphnames from '../../../assets/fonts/glyphnames.json?url';

export { Otofu };

export type Assets = {
  font: Uint8Array;
  metadata: string;
  glyphnames: string;
};

let started: Promise<Assets> | null = null;

/// Loads the engine and the font it engraves with, once.
///
/// The same file is also registered with the browser, since the page draws a
/// glyph as text in that font rather than as an outline the engine sent.
export function ready(): Promise<Assets> {
  if (!started) {
    started = load();
  }
  return started;
}

async function load(): Promise<Assets> {
  const [, font, metadataText, glyphnamesText] = await Promise.all([
    init(),
    fetch(bravura).then((response) => response.arrayBuffer()),
    fetch(metadata).then((response) => response.text()),
    fetch(glyphnames).then((response) => response.text()),
    registerFont(),
  ]);
  return {
    font: new Uint8Array(font),
    metadata: metadataText,
    glyphnames: glyphnamesText,
  };
}

async function registerFont(): Promise<void> {
  const face = new FontFace('Bravura', `url(${bravura})`);
  await face.load();
  document.fonts.add(face);
}

/// Opens a saved document, the file `otofu save` writes.
export async function open(document: string): Promise<Otofu> {
  const assets = await ready();
  return new Otofu(document, assets.font, assets.metadata, assets.glyphnames);
}
