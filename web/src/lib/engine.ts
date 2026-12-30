// Loading the engine, and the fonts it is opened with.
//
// wasm-pack `--target web` produces an ESM whose default export must be
// awaited before anything else in it can be called.
import init, {
  Otofu,
  blankDocument,
  documentText as documentTextBinding,
  defaultMapping as defaultMappingBinding,
  formats as formatsBinding,
  importFile as importFileBinding,
  importMidi as importMidiBinding,
  lyricPaste,
  chordNamePaste,
  endingNumbers,
  readGroups,
  readKey,
  keySigns,
  midiSummary as midiSummaryBinding,
  quantisationDefaults as quantisationDefaultsBinding,
  instrumentTable as instrumentTableBinding,
  searchInstruments as searchInstrumentsBinding,
  ensembles as ensemblesBinding,
  placed as placedBinding,
} from '../wasm/otofu.js';
import bravura from '../../../assets/fonts/Bravura.otf?url';
import metadata from '../../../assets/fonts/bravura_metadata.json?url';
import glyphnames from '../../../assets/fonts/glyphnames.json?url';
import serifRegular from '../../../assets/fonts/SourceSerif4-Regular.otf?url';
import serifBold from '../../../assets/fonts/SourceSerif4-Bold.otf?url';
import serifItalic from '../../../assets/fonts/SourceSerif4-It.otf?url';
import serifBoldItalic from '../../../assets/fonts/SourceSerif4-BoldIt.otf?url';
import japanese from '../../../assets/fonts/SourceHanSerifJP-Regular.otf?url';
import type { TextFace } from './drawlist';
import type {
  FileSummary,
  FormatInfo,
  Instrument,
  NameLanguage,
  MidiImportOptions,
  NewDocument,
  QuantiseSettings,
  StaffMapping,
} from './commands';

export { Otofu, lyricPaste, chordNamePaste, endingNumbers, readGroups, readKey, keySigns };

// The same pairing the command line falls back to, in the order it puts them:
// a serif, upright regular first, then the Japanese face designed alongside it
// so that a line mixing the two scripts holds together. Fallback runs down the
// list, so the order is the fallback order.
const TEXT_FONTS = [serifRegular, serifBold, serifItalic, serifBoldItalic, japanese];

/// The family that sets the music font's signs within written text.
const SIGNS = 'Otofu Signs';

type Loaded = {
  music: Uint8Array;
  metadata: string;
  glyphnames: string;
  text: Uint8Array[];
};

let started: Promise<Loaded> | null = null;

function ready(): Promise<Loaded> {
  if (!started) {
    started = load();
  }
  return started;
}

async function bytes(url: string): Promise<Uint8Array> {
  const response = await fetch(url);
  return new Uint8Array(await response.arrayBuffer());
}

async function load(): Promise<Loaded> {
  const [music, metadataText, glyphnamesText, text] = await Promise.all([
    init().then(() => bytes(bravura)),
    fetch(metadata).then((response) => response.text()),
    fetch(glyphnames).then((response) => response.text()),
    Promise.all(TEXT_FONTS.map(bytes)),
    // The music glyphs are drawn as text in Bravura, so the browser needs the
    // same file the engine measures from.
    register('Bravura', 400, false, bravura),
    // Again for the signs typed into text, confined to SMuFL's code points:
    // Bravura also has Unicode's music symbols, which the engine does not
    // take from it.
    register(SIGNS, 400, false, bravura, 'U+E000-F3FF'),
  ]);
  return { music, metadata: metadataText, glyphnames: glyphnamesText, text };
}

async function register(
  family: string,
  weight: number,
  italic: boolean,
  url: string,
  unicodeRange = 'U+0-10FFFF',
): Promise<void> {
  const face = new FontFace(family, `url(${url})`, {
    weight: `${weight}`,
    style: italic ? 'italic' : 'normal',
    unicodeRange,
  });
  await face.load();
  document.fonts.add(face);
}

export type Opened = {
  engine: Otofu;
  /// What to set a text item in, as a CSS font-family list.
  family: string;
  /// The cap height the engraver sized every text item against.
  capHeight: number;
};

/// An empty document to start writing in, as the text a save would have
/// produced. Hand it to `open`, which is the only way in either way.
///
/// Asynchronous only because the wasm module has to be initialised before
/// anything in it can be called, and a new document may be the first thing
/// this page does.
export async function blank(settings: NewDocument): Promise<string> {
  await ready();
  return blankDocument(JSON.stringify(settings));
}

/// The text of a `.otofu` file, which may be compressed, for `open`.
export async function documentText(bytes: Uint8Array): Promise<string> {
  await ready();
  return documentTextBinding(bytes);
}

/// The formats this build of the engine reads and writes.
export async function formats(): Promise<FormatInfo[]> {
  await ready();
  return JSON.parse(formatsBinding());
}

/// A document read from a file of `extension` (no dot), as the text a save
/// would have produced. Hand it to `open`, the same as `blank`'s.
export async function importFile(bytes: Uint8Array, extension: string): Promise<string> {
  await ready();
  return importFileBinding(bytes, extension);
}

/// A document read from a Standard MIDI File, as the text a save would have
/// produced. Hand it to `open`, the same as `blank`'s and `importFile`'s.
export async function importMidi(bytes: Uint8Array, options: MidiImportOptions): Promise<string> {
  await ready();
  return importMidiBinding(bytes, JSON.stringify(options));
}

/// What a Standard MIDI File holds, for the Track/Channel Mapping dialog to
/// build its rows from.
export async function midiSummary(bytes: Uint8Array): Promise<FileSummary> {
  await ready();
  return JSON.parse(midiSummaryBinding(bytes));
}

/// The rows the Track/Channel Mapping dialog opens with for a summarised file.
/// Synchronous because a summary can only exist once the engine has started.
export function defaultMapping(summary: FileSummary): StaffMapping[] {
  return JSON.parse(defaultMappingBinding(JSON.stringify(summary)));
}

/// The quantiser's own defaults, for the Quantization Settings dialog to open
/// on before anything has ever been saved to local storage.
export async function quantisationDefaults(): Promise<QuantiseSettings> {
  await ready();
  return JSON.parse(quantisationDefaultsBinding());
}

/// A row of the instrument table. `names` and `short` are in English, Japanese
/// and Italian, `family` in the first two.
export type InstrumentRow = {
  instrument: Instrument;
  family: [string, string];
  names: [string, string, string];
  short: [string, string, string];
};

export type Ensemble = { names: [string, string]; instruments: Instrument[] };

// What follows answers at once, so it is for after the engine has started,
// which `formats` waits for as the page is loaded.

let rows: InstrumentRow[] | undefined;

/// Every instrument, in the order of a full score.
export function instrumentTable(): InstrumentRow[] {
  return (rows ??= JSON.parse(instrumentTableBinding()));
}

/// The name of an instrument in the language of the interface, `locale`
/// being the column of `names`.
export function instrumentName(instrument: Instrument, locale: number): string {
  return instrumentTable().find((each) => each.instrument === instrument)!.names[locale];
}

/// What a search field finds, and the one to have chosen already, where
/// `language` is that of the interface.
export function searchInstruments(
  text: string,
  language: NameLanguage,
): { found: Instrument[]; best: Instrument | null } {
  return JSON.parse(searchInstrumentsBinding(text, language));
}

export function ensembles(): Ensemble[] {
  return JSON.parse(ensemblesBinding());
}

/// Where one more instrument goes among those picked for a new score, or
/// nothing where their order does not tell.
export function placed(held: Instrument[], next: Instrument): number | undefined {
  return placedBinding(JSON.stringify(held), next);
}

/// Opens a saved document, the file `otofu save` writes.
export async function open(document: string): Promise<Opened> {
  const loaded = await ready();
  const engine = new Otofu(
    document,
    loaded.music,
    loaded.metadata,
    loaded.glyphnames,
    loaded.text,
  );
  const faces: TextFace[] = JSON.parse(engine.textFonts());

  // The engine passes over a file it cannot parse, so the faces it reports
  // line up with the files handed over only when every one of them read. When
  // they do not, nothing is registered and the text falls back to the reader's
  // own serif, which is the wrong face but the right size.
  if (faces.length === loaded.text.length) {
    await Promise.all(
      faces.map((face, index) =>
        register(face.family, face.weight, face.italic, TEXT_FONTS[index]),
      ),
    );
  } else {
    console.warn(
      `${loaded.text.length} text fonts were handed over and the engine read ` +
        `${faces.length}; the text will be set in whatever serif this browser ` +
        `has, at the size the engine measured.`,
    );
  }

  const families = [...new Set(faces.map((face) => face.family))];
  return {
    engine,
    family: [...families, SIGNS].map((name) => `"${name}"`).concat('serif').join(', '),
    capHeight: faces[0]?.cap_height ?? 0.7,
  };
}
