// The shapes `Otofu.draw` and `Otofu.fonts` answer with, as serde writes them.
// Enums cross externally tagged: `{ "Glyph": { ... } }`.

export type Point = { x: number; y: number };

export type Ink = 'Black' | { Rgb: { r: number; g: number; b: number } };

export type LineCap = 'Butt' | 'Round' | 'Square';

export type FontSpec = {
  kind: 'Smufl' | 'Text';
  family: string;
  style: { italic: boolean; bold: boolean };
};

export type PathCommand =
  | { MoveTo: Point }
  | { LineTo: Point }
  | { QuadTo: { control: Point; to: Point } }
  | { CubicTo: { control1: Point; control2: Point; to: Point } }
  | 'Close';

export type Paint = 'Fill' | { Stroke: { width: number; cap: LineCap } };

export type DrawItem =
  | {
      Glyph: {
        ink: Ink;
        font: number;
        codepoint: string;
        origin: Point;
        scale: number;
        /** Counter-clockwise quarter turns about `origin`, `y` down, 0 to 3. */
        rotation: number;
      };
    }
  | { Line: { ink: Ink; from: Point; to: Point; thickness: number; cap: LineCap } }
  | { Path: { ink: Ink; path: { commands: PathCommand[] }; paint: Paint } }
  | {
      Text: {
        ink: Ink;
        font: number;
        content: string;
        origin: Point;
        size: number;
        align: 'Start' | 'Center' | 'End';
      };
    };

/// What in the score an item draws. Absent where nothing in the score answers
/// for it, which is the barline drawn because a system has more than one staff.
export type Source = { id: number; nth: number };

export type Item = { source: Source | null; draw: DrawItem };

/// Where a mouse rests over a page, in its units, and the modifiers held.
export type Rest = Point & { shift: boolean; alt: boolean };

export type Page = {
  size: { width_mm: number; height_mm: number };
  staff_space_mm: number;
  items: Item[];
};

/// What a click landed on, as `Otofu.hit` answers.
export type Hit = { source: Source; role: string };

/// How a source is written into the page, so that every piece of ink drawn for
/// one piece of music can be found again without asking the engine.
export function key(source: Source | null): string | undefined {
  return source ? `${source.id}.${source.nth}` : undefined;
}

export function colour(ink: Ink): string {
  return ink === 'Black' ? '#000000' : `rgb(${ink.Rgb.r},${ink.Rgb.g},${ink.Rgb.b})`;
}

const CAPS = { Butt: 'butt', Round: 'round', Square: 'square' } as const;

export function cap(end: LineCap): 'butt' | 'round' | 'square' {
  return CAPS[end];
}

export function pathData(commands: PathCommand[]): string {
  const parts: string[] = [];
  for (const command of commands) {
    if (command === 'Close') {
      parts.push('Z');
    } else if ('MoveTo' in command) {
      parts.push(`M${command.MoveTo.x} ${command.MoveTo.y}`);
    } else if ('LineTo' in command) {
      parts.push(`L${command.LineTo.x} ${command.LineTo.y}`);
    } else if ('QuadTo' in command) {
      const { control, to } = command.QuadTo;
      parts.push(`Q${control.x} ${control.y} ${to.x} ${to.y}`);
    } else {
      const { control1, control2, to } = command.CubicTo;
      parts.push(`C${control1.x} ${control1.y} ${control2.x} ${control2.y} ${to.x} ${to.y}`);
    }
  }
  return parts.join(' ');
}

/// One em of a SMuFL font is four staff spaces, by the specification.
export const SMUFL_EM = 4;

/// SMuFL's own code points, and its accidentals among them: what the engine
/// sets from the music font where no text face has it (`MUSIC_CHARACTERS` and
/// `ACCIDENTALS` in `otofu-font`). The browser falls back the same way, by
/// the list of families, which ends in Bravura for these code points.
const MUSIC = /[\uE000-\uF3FF]/;
const PIECES = /[\uE260-\uE49F]|[\uE000-\uE25F\uE4A0-\uF3FF]+|[^\uE000-\uF3FF]+/g;
const ACCIDENTAL = /[\uE260-\uE49F]/;

/// A stretch of a text item set in one way. `raise` is how far its baseline
/// stands above the item's, in ems.
export type TextPiece = { text: string; music: boolean; raise: number };

let ruler: CanvasRenderingContext2D | null = null;
const depths = new Map<string, number>();

/// How far the music font's ink of `character` hangs below its baseline, in
/// ems. Asked only once the font is registered, as it is before a page is drawn.
function depth(character: string): number {
  let known = depths.get(character);
  if (known === undefined) {
    ruler ??= document.createElement('canvas').getContext('2d')!;
    ruler.font = '1000px Bravura';
    known = Math.max(ruler.measureText(character).actualBoundingBoxDescent / 1000, 0);
    depths.set(character, known);
  }
  return known;
}

/// The pieces of a text item that holds characters of the music font, or
/// nothing for one without, which is drawn whole. An accidental is raised to
/// stand on the baseline, as in the engine.
export function musicPieces(content: string): TextPiece[] | null {
  if (!MUSIC.test(content)) return null;
  return content.match(PIECES)!.map((text) => ({
    text,
    music: MUSIC.test(text),
    raise: ACCIDENTAL.test(text) ? depth(text) : 0,
  }));
}

/// A text face the engine was opened with, as `Otofu.textFonts` reports it.
///
/// Only the first face's cap height is consulted, here and in both native
/// backends: a run is set at the size that face's capitals make the height
/// asked for, whichever face ends up covering a given character.
export type TextFace = {
  family: string;
  weight: number;
  italic: boolean;
  cap_height: number;
};
