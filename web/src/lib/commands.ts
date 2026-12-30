// Building the commands the engine takes, and reading what it answers.
//
// A command crosses externally tagged, which is what serde does when nothing
// says otherwise: `{"SetAccidental":{"note":42,"accidental":"Flat"}}`. That is
// a contract, and a test in `otofu-session` says so in those words.

export type Accidental =
  | 'DoubleFlat'
  | 'Flat'
  | 'Natural'
  | 'Sharp'
  | 'DoubleSharp'
  | 'QuarterSharp'
  | 'ThreeQuarterSharp'
  | 'QuarterFlat'
  | 'ThreeQuarterFlat'
  | 'NaturalUp'
  | 'NaturalDown'
  | 'SharpUp'
  | 'SharpDown'
  | 'FlatUp'
  | 'FlatDown';

export type Step = 'C' | 'D' | 'E' | 'F' | 'G' | 'A' | 'B';

/// A written pitch. The alteration is in quarter-tones, so a sharp is 2.
export type Pitch = { step: Step; alter_quarters: number; octave: number };

/// What a note is, and so where it goes on a staff. A drum has no pitch and is
/// written as a position read against a treble clef, or as nothing at all. Its
/// `sound`, a General MIDI drum key, is there only where the source gave one.
export type NotePlacement =
  | { Pitched: Pitch }
  | { Unpitched: { display: [Step, number] | null; sound?: number } };

/// A length in whole notes, exact: the numerator and the denominator, since a
/// third of a bar is not a number that survives a round trip.
export type Beats = [number, number];

/// Every written value the model knows. Only a few of them are worth a key.
export const VALUES = [
  'Maxima',
  'Longa',
  'Breve',
  'Whole',
  'Half',
  'Quarter',
  'Eighth',
  'Sixteenth',
  'ThirtySecond',
  'SixtyFourth',
  'HundredTwentyEighth',
  'TwoHundredFiftySixth',
] as const;
export type NoteValue = (typeof VALUES)[number];

/// How long an event lasts. A whole-measure rest and a captured performance
/// both have a length and no written value, which is why this is not simply a
/// value and some dots.
export type Duration =
  | { Written: { value: NoteValue; dots?: number; tuplet?: unknown } }
  | 'Measure'
  | { Exact: Beats };

export const STEMS = ['Automatic', 'Up', 'Down', 'None'] as const;
export type StemDirection = (typeof STEMS)[number];

export const HEADS = [
  'Normal',
  'X',
  'CircleX',
  'Diamond',
  'Triangle',
  'Cross',
  'Slash',
  'Square',
] as const;
export type NoteheadShape = (typeof HEADS)[number];

/// One chord of one note, which is what entering a note builds. Everything the
/// model defaults is left out.
///
/// `Rest` is the other half of the pair `Event` names in the model, and this
/// end never builds one — a deletion's refill and its tuplet replacements are
/// the engine's own `InsertEvent`s, not this front end's — so every field is
/// spelled out rather than trimmed to what entering needs.
export type Event =
  | { Chord: { duration: Duration; notes: [{ placement: NotePlacement }] } }
  | {
      Rest: {
        duration: Duration;
        visible: boolean;
        tuplet_start: boolean;
        tuplet_stop: boolean;
        directions: Direction[];
      };
    };

/// A note as the engine holds it, carried whole in a command that moves an
/// existing note rather than building a new one — `SetGraces` chief among
/// them, which replaces a chord's whole run of grace notes at once.
export type Note = {
  id: number;
  placement: NotePlacement;
  head: NoteheadShape;
  /// Against what the note value would choose: `false` an open head on a short
  /// note, `true` a black one on a half or whole. Absent in a note that never
  /// had a say.
  filled?: boolean | null;
  accidental: Accidental | null;
};

/// One or more grace notes sharing a stem, a flag and a value.
export type Grace = {
  id: number;
  notes: Note[];
  value: NoteValue;
  slash: boolean;
  staff_shift?: number;
};

/// Which side of the staff a direction sits on, where the source asked for
/// one.
export type Placement = 'Above' | 'Below';

/// What a direction says. Only the shape is spelled out here — nothing on
/// this end reads inside one, since a deletion's `SetDirections` only ever
/// carries directions back that were already on the chord or rest they move
/// to.
export type DirectionKind =
  | { Dynamic: string }
  | {
      Words: {
        text: string
        italic?: boolean
        bold?: boolean
        size?: number | null
      }
    }
  | { HairpinStart: { number: number; shape: 'Crescendo' | 'Diminuendo' } }
  | { HairpinStop: { number: number } }
  | { DashesStart: { number: number } }
  | { DashesStop: { number: number } }
  | { PedalDown: { line: boolean } }
  | 'PedalUp'
  | 'PedalChange'
  | { Harmony: Harmony };

/// A chord name. The front end only carries it back unread, so the chord kind
/// and degree kinds are left as the engine's own variant names.
export type HarmonyNote = { step: string; alter: number };
export type Harmony = {
  root: HarmonyNote;
  kind: string;
  text?: string | null;
  bass?: HarmonyNote | null;
  degrees?: { value: number; alter?: number; kind: string; printed?: boolean }[];
};

export type Direction = {
  kind: DirectionKind;
  placement?: Placement | null;
  /// Tenths of a staff space above the top line where the source drew it.
  source_height?: number | null;
  /// Whole notes from the event it hangs on, as `[numerator, denominator]`.
  offset?: [number, number];
  /// Tenths of a staff space the source moved it sideways, positive to the right.
  shift?: number;
  /// Which part of it stands at its position; null keeps the kind's convention.
  align?: 'Left' | 'Center' | 'Right' | null;
};

/// Where in the music a point fell, with nothing drawn there. Only the fields
/// this front end passes straight back are spelled out.
export type Spot = { part: number; staff: number; measure: number; position: number };

/// The score's title block: six credits shown above the first system, and the
/// rights line at its foot. `id` names the block as a whole, the way a click
/// on any of its six lines answers — the same id every time, only the `nth`
/// beside it differs.
export type ScoreInfo = {
  id: number;
  title: string | null;
  subtitle: string | null;
  composer: string | null;
  arranger: string | null;
  lyricist: string | null;
  copyright: string | null;
};

/// Which version of the save format the open document was read from, as the
/// engine's `origin()` writes it.
export type Origin = 'Current' | { Older: { version: number } } | { Newer: { version: number } };

/// Which voice of which measure an event belongs to.
export type VoiceRef = { measure: number; number: number };

export type Command =
  | { SetAccidental: { note: number; accidental: Accidental | null } }
  | { SetPlacement: { note: number; placement: NotePlacement } }
  | { SetNotehead: { note: number; head: NoteheadShape } }
  | { SetStem: { chord: number; stem: StemDirection } }
  | { SetDuration: { event: number; duration: Duration } }
  | { SetGraceValue: { grace: number; value: NoteValue } }
  | { RemoveEvent: { id: number } }
  | { InsertEvent: { voice: VoiceRef; after: number | null; event: Event } }
  | { RemoveNote: { id: number } }
  | { RemoveSpanner: { id: number } }
  | { SetGraces: { chord: number; graces: Grace[] } }
  | { SetDirections: { event: number; directions: Direction[] } }
  | { SetInfo: { info: ScoreInfo } }
  | { SetLyrics: { chord: number; lyrics: unknown[] } };

/// Where the field that goes along the notes stands, as `Otofu.typeStart` and
/// `Otofu.typeAt` answer. `measure` is a bar of one staff, `onset` a moment in
/// it.
export type TypePlace =
  | { Syllable: { chord: number; verse: number } }
  | { ChordName: { measure: number; onset: Beats } };

/// How to draw that field, in the page's staff spaces, as `Otofu.typeSpot`
/// answers.
export type TypeSpot = {
  page: number;
  x: number;
  baseline: number;
  /// Cap height.
  size: number;
  align: 'Start' | 'Center' | 'End';
  /// Ahead of the document's text fonts.
  family: string | null;
  /// What is written there; empty where nothing is.
  text: string;
  /// The ink the field covers.
  ink: { id: number; nth: number } | null;
  /// The note or rest to select when typing ends.
  owner: number;
};

/// How the field is left.
export type Leave =
  | 'Stay'
  | 'Next'
  | 'Previous'
  | 'NextBar'
  | 'PreviousBar'
  | 'VerseDown'
  | 'VerseUp'
  | 'Join'
  | 'End';

/// What `Otofu.typed` answers. `to` is null where typing has ended. A null
/// `text` is what is written at `to`, selected whole. `left_over` is set where
/// the text went past the last place, which the field then stays at with the
/// cursor at its end: how many pieces with text had none left.
export type TypedAnswer =
  | { Ok: { commands: Command[]; to: TypePlace | null; text: string | null; left_over: number | null } }
  | { Err: 'NotAChordName' };

/// What a selection resolves to, as `Otofu.held` answers: the ids of its notes,
/// of the chords and grace groups those belong to, of its rests, and of its ties
/// and slurs, each id once.
export type Held = {
  notes: number[];
  chords: number[];
  graces: number[];
  rests: number[];
  curves: number[];
  lines: number[];
};

/// A line over a run of notes as `Otofu.lineToggle` takes it.
export type LineKind =
  | 'OctaveUp'
  | 'OctaveDown'
  | 'TwoOctavesUp'
  | 'TwoOctavesDown'
  | 'Trill'
  | 'Pedal'
  | 'PedalLine'
  | 'Glissando'
  | 'GlissandoWavy'
  | 'DashedSlur'
  | 'Line'
  | 'DashedLine'
  | 'Bracket'
  | 'DashedBracket';

/// Where a dragged end of a line would stop, as far as the page reads it: the
/// whole answer goes back to `Otofu.lineMove`.
export type LineStop = { drawn: { page: number; x: number; top: number; bottom: number } };

/// What `Otofu.lineMove` answers: one batch for `apply`, and what names the
/// line once it is applied.
export type LineMove = { commands: Command[]; line: { id: number; nth: number } };

/// A mark on a chord as `Otofu.chordMarkToggle` takes it. `direction` is null
/// for a roll without an arrow.
export type ChordMark =
  | 'Caesura'
  | { Ornament: 'Trill' | 'InvertedMordent' | 'Mordent' | 'Turn' | 'InvertedTurn' | 'DelayedTurn' }
  | { Arpeggio: { Rolled: { direction: 'Up' | 'Down' | null } } | 'Together' }
  | { Tremolo: number };

/// An `Articulation` of the model: a bare name, or an object for one that
/// carries a shape or a length, such as `{ Falloff: 'Short' }`.
export type Articulation = string | object;

/// What the page menu ticks for a selection, as `Otofu.marked` answers:
/// whether every held chord has a breath mark, the marks every held chord has,
/// whether every held chord and rest has a fermata, is a cue or is hidden, whether every
/// held chord with a written value has two dots (every such rest, with no chord
/// held), the first held note's fingering as written ("3", "12"), and the dynamic a choice would replace. A breath mark or caesura among the marks is an object, not a name.
/// `chord_marks` are those every held chord that can have them has, and
/// `arpeggio` says that some held chord has notes enough for one. `grace_slash`
/// says that some grace note is held and every held one has a stroke.
/// `tremolo_pair` says that what is held can be, or is, two-note tremolos, and
/// `tremolo_pair_strokes` how many strokes they have where all have as many.
/// `curves` are the curves beside the head that every held chord has in some
/// length, each named by its short one.
export type Marked = {
  breath: boolean;
  articulations: Articulation[];
  fermata: boolean;
  cue: boolean;
  hidden: boolean;
  double_dot: boolean;
  tuplet: boolean;
  fingering: string | null;
  dynamic: string | null;
  chord_marks: ChordMark[];
  arpeggio: boolean;
  tremolo_pair: boolean;
  tremolo_pair_strokes: number | null;
  grace_slash: boolean;
  curves: Articulation[];
};

/// What `Otofu.tupletRatio` answers: `actual` notes in the space of `normal`.
export type TupletNumbers = { actual: number; normal: number };

/// What `Otofu.gracing` answers. Nothing is applied: `Ok` is for `apply`, and
/// its `entered` names the new note alone.
export type Gracing = { Ok: Entry } | { Err: 'NoNote' | 'NoPlace' };

/// What `Otofu.keysGrace` answers. Only `Entered` edited the score, and it is
/// already applied.
export type Graced =
  | 'Waiting'
  | 'Dropped'
  | { Refused: 'NoNote' | 'NoPlace' }
  | { Entered: { changed: Changed; entered: number[] } };

/// What Delete takes off when the selection holds marks, as `Otofu.erasure`
/// answers: the batch for `apply`, and the notes and rests the marks were
/// written on, to select afterwards. No commands means Delete does nothing.
export type Erasure = { commands: Command[]; owners: number[] };

/// One measure of one staff, by the score's indices.
export type BarAt = { part: number; staff: number; measure: number };

/// A block of bars, from the one clicked first to the one it was extended to,
/// or every staff between their measures for a `stack`.
export type BarRange = { from: BarAt; to: BarAt; stack: boolean };

/// A barline the page menu can put at the right of a bar.
export type BarlineStyle = 'Regular' | 'Double' | 'Final';

/// What a bar of a staff prints in place of its notes: a slash on each beat,
/// or their rhythm with slash heads.
export type BarStyle = 'Slashes' | 'Rhythm';

/// A change of what stands on the held bars, as `Otofu.change_bars` takes it.
export type BarChange =
  | { Barline: BarlineStyle }
  | 'Repeat'
  | { Times: number }
  | 'FirstEnding'
  /// The number `BarMarks.next_number` says.
  | 'NextEnding'
  | { Clef: Clef }
  /// By how many sharps, flats counting negative, as the top held staff
  /// writes it.
  | { Key: number }
  /// Makes the first bar as short as this value with its dots, or with null a
  /// full bar again.
  | { Pickup: [NoteValue, number] | null }
  /// Starts a system at the first held bar, or takes that break off.
  | 'SystemBreak'
  /// The same for a page.
  | 'PageBreak'
  /// Takes every break off the held bars.
  | 'ClearBreaks'
  /// Moves the bars from their system's start to the last held one onto the
  /// system before.
  | 'Previous'
  /// Moves the bars from the first held one to their system's end onto the
  /// system after.
  | 'Next'
  /// Holds the held bars on a system of their own, or takes that off.
  | 'OneSystem'
  /// Holds every so many bars from the first held one on a system of their
  /// own.
  | { PerSystem: number }
  /// Prints the held bars of the held staves in this style, or takes it off
  /// where all of them have it.
  | { Slashes: BarStyle }
  /// Puts this sign on the parts from the first held to the last, or takes it
  /// off where their group has it.
  | { StaffBracket: GroupSymbol }
  /// Runs the barlines of that group through its staves, or stops them.
  | 'BarlinesThrough'
  /// Makes the brackets of the whole score anew, as the rule does.
  | 'AutoBrackets';

/// A metre as the engine holds it: `groups` has one entry for each addend of
/// an additive one.
export type TimeSignature =
  | 'Free'
  | { Measured: { groups: number[]; beat_type: number; symbol: TimeSymbol } };

/// How a metre is drawn: as numbers, as C or as the struck C.
export type TimeSymbol = 'Numeric' | 'Common' | 'Cut';

/// What stands at the left of the staves of a group of parts.
export type GroupSymbol = 'None' | 'Bracket' | 'Brace' | 'Line';

/// What the page menu ticks for the held bars, as `Otofu.bar_marks` answers.
/// `barline` can also be one the menu does not offer, and `times` is null
/// where the last bar closes no repeat. `clef` is null where the held staves
/// differ, and `key` where every staff is percussion.
export type BarMarks = {
  barline: string;
  repeat: boolean;
  first_ending: boolean;
  next_ending: boolean;
  /// The number `NextEnding` gives the bars, or the one they have.
  next_number: number;
  /// The numbers of the one ending all the bars lie under.
  ending: number[] | null;
  times: number | null;
  clef: Clef | null;
  takes_clef: boolean;
  key: { Fifths: number } | { Custom: unknown } | null;
  /// At the first bar.
  time: TimeSignature;
  /// Whether one bar is selected and it is the first of the score.
  takes_pickup: boolean;
  /// What the first bar is as long as where it is shorter than its metre; null
  /// also where one value with its dots cannot write that.
  pickup: [NoteValue, number] | null;
  /// Whether the first bar starts a system by a break, not by a page's.
  system_break: boolean;
  /// Whether the first bar starts a page.
  page_break: boolean;
  /// Whether the first bar can hold a break: not the first of the score.
  takes_break: boolean;
  /// Whether `ClearBreaks` would change anything.
  clears_breaks: boolean;
  /// Whether the system of the last bar has one before it.
  takes_previous: boolean;
  /// Whether the first bar is past the start of its system, and a system
  /// follows that one.
  takes_next: boolean;
  /// Whether the held bars are held on a system of their own.
  one_system: boolean;
  /// What plays the part of the top selected staff at the first bar.
  instrument: Instrument | null;
  /// Whether that part takes a change of instrument: not one of drums.
  takes_instrument: boolean;
  /// The style all the held bars of the held staves have.
  style: BarStyle | null;
  /// Null where the held staves are of fewer than two parts. `symbol` is that
  /// of the group over exactly those parts, `through` whether barlines run
  /// through it (null also where a larger group joins the staves already), and
  /// `automatic` whether `AutoBrackets` would change nothing.
  staff_bracket: { symbol: GroupSymbol | null; through: boolean | null; automatic: boolean } | null;
};

/// A sign of a break, as `Otofu.breaks_on` answers them: at the right end of a
/// system's top staff line, in staff spaces. It is not part of the page's
/// drawing.
export type BreakSign = {
  kind: 'System' | 'Page' | 'Kept';
  at: { x: number; y: number };
};

/// What a command on bars sends, and the range to select once it is applied:
/// the new bars after an insert, the pasted ones after a paste, nothing after
/// a removal.
export type BarEdit = { commands: Command[]; select: BarRange | null };

/// Why a command on bars did nothing. `Gone` is a range the pages no longer
/// draw, which says nothing worth showing.
export type BarRefusal =
  | 'EveryBar'
  | 'Uneven'
  | 'NotBars'
  | 'Metre'
  | 'Drums'
  | 'Gone'
  | 'NoFirstEnding'
  | 'EndingNumbers'
  | { Crosses: { number: number } }
  | 'HasNotes'
  | { NoRoom: { number: number } };

/// What `Otofu.insert_bars`, `Otofu.remove_bars`, `Otofu.paste_bars` and
/// `Otofu.change_bars` answer.
export type BarAnswer = { Ok: BarEdit } | { Err: BarRefusal };

/// Why a change of rhythm was not made.
export type RhythmRefusal = 'NoRoom' | 'NoRoomInTuplet' | 'NotATuplet';

/// What `Otofu.revaluing` and `Otofu.dotToggle` answer.
export type RhythmAnswer = { Ok: Command[] } | { Err: RhythmRefusal };

/// How an entered note treats what stands where it goes: Insert moves the
/// later music of the voice on, Overwrite writes over it.
export type EntryMode = 'Insert' | 'Overwrite';

/// What putting an event in at a spot takes, as `Otofu.entry` answers: where
/// it lands, the batch that puts it there, and the notes to select once it is
/// applied (every tied piece of the entered note). The commands go straight
/// back to `apply` unread — entering rewrites the music around the new note,
/// which is several commands and one thing the user did.
export type Entry = { onset: Beats; commands: Command[]; entered: number[] };

/// What plays a part, in the order of a full score. The two plain staves are
/// choices only, which no part holds.
export type Instrument =
  | 'Piccolo'
  | 'Flute'
  | 'AltoFlute'
  | 'SopranoRecorder'
  | 'AltoRecorder'
  | 'Oboe'
  | 'EnglishHorn'
  | 'ClarinetEFlat'
  | 'ClarinetBFlat'
  | 'ClarinetA'
  | 'BassClarinet'
  | 'Bassoon'
  | 'Contrabassoon'
  | 'SopranoSax'
  | 'AltoSax'
  | 'TenorSax'
  | 'BaritoneSax'
  | 'Horn'
  | 'TrumpetBFlat'
  | 'TrumpetC'
  | 'Cornet'
  | 'Flugelhorn'
  | 'Trombone'
  | 'BassTrombone'
  | 'Euphonium'
  | 'Tuba'
  | 'Timpani'
  | 'Glockenspiel'
  | 'Xylophone'
  | 'Vibraphone'
  | 'Marimba'
  | 'TubularBells'
  | 'Percussion'
  | 'DrumSet'
  | 'Harp'
  | 'Piano'
  | 'Celesta'
  | 'Harpsichord'
  | 'Organ'
  | 'ElectricPiano'
  | 'Synthesizer'
  | 'Guitar'
  | 'ElectricGuitar'
  | 'ElectricBass'
  | 'Ukulele'
  | 'Mandolin'
  | 'Voice'
  | 'Soprano'
  | 'MezzoSoprano'
  | 'Alto'
  | 'Tenor'
  | 'Baritone'
  | 'Bass'
  | 'Violin'
  | 'Viola'
  | 'Cello'
  | 'DoubleBass'
  | 'TrebleStaff'
  | 'BassStaff';

/// A language names are put into a score in, whatever that of the interface.
export type NameLanguage = 'English' | 'Japanese' | 'Italian';

/// One change of the parts, as the engine plans and applies it. `to` counts
/// from 0; `below` is the part a new one goes under where the score's order
/// does not tell. Both fields of a rename are what they read afterwards.
export type PartEdit =
  | { Add: { instrument: Instrument; below: number | null } }
  | { Remove: { part: number } }
  | { Move: { part: number; to: number } }
  | { Change: { part: number; instrument: Instrument } }
  | { Rename: { part: number; name: string | null; short: string | null } }
  | { Print: { part: number; short: boolean } }
  /// The bars selected, on the part of the top staff; one bar goes on to that
  /// part's next change of instrument.
  | { PlayBars: { bars: BarRange; instrument: Instrument } }
  /// Another instrument for the stretch that starts at this measure.
  | { PlaySwitch: { part: number; measure: number; instrument: Instrument } }
  | { DropSwitch: { part: number; measure: number } };

/// What a `PartEdit` came to: the part to select, the octaves a changed part's
/// notes moved by, whether curves between parted staves were taken away, and
/// the numbers of the bars whose tempo, rehearsal mark or sign found no place.
export type PartsDone = {
  changed: Changed;
  part: number | null;
  octaves: number;
  /// Where only some bars of the part may have changed, what plays them now.
  instrument: Instrument | null;
  parted: boolean;
  homeless: number[];
};

export type PartRefusal = 'LastPart' | 'Drums' | 'Gone';

/// A part as a list of them shows it. `label` is empty where it has no name.
export type PartRow = {
  id: number;
  label: string;
  name: string | null;
  short: string | null;
  instrument: Instrument | null;
  switches: SwitchRow[];
};

/// A change of instrument inside a part: the measure of its first staff that
/// states it, and that measure's printed number.
export type SwitchRow = {
  measure: number;
  number: number;
  instrument: Instrument | null;
};

/// What a new document is made of, as `blankDocument` asks for it. The page is
/// in millimetres, turned the way it is to be read.
export type NewDocument = {
  instruments: Instrument[];
  names: NameLanguage;
  fifths: number;
  time: [number, number];
  /// The sign printed in place of the numbers, where it stands for `time`.
  symbol: TimeSymbol;
  measures: number;
  page: { width_mm: number; height_mm: number };
};

/// A key signature, in the one form a MIDI import can set outright: a
/// position on the circle of fifths, positive counting sharps.
export type Key = { Fifths: number };

/// Where a score's key signature comes from — Finale's Key Signature: Use the
/// File's / Infer from the File / Set choice, on the Import MIDI File
/// Options dialog.
export type KeyChoice = 'UseTheFiles' | 'InferFromTheFile' | { Set: Key };

/// Where a score's time signature comes from — Finale's Time Signature: Use
/// the File's / Set choice, on the same dialog. `symbol` is left out: the
/// model defaults it.
export type TimeChoice =
  | 'UseTheFiles'
  | { Set: { Measured: { groups: number[]; beat_type: number } } };

/// An inclusive range of MIDI key numbers — a Track/Channel Mapping row's
/// note filter, or one staff of a Fixed split.
export type KeyRange = { low: number; high: number };

/// How one Track/Channel Mapping row's notes are spread over staves.
export type Split =
  | 'None'
  | { Fixed: KeyRange[] }
  | { Multiple: number }
  | { HandWidth: { span: number } };

/// A clef, the same shape the model draws it in.
export type Clef = { shape: 'G' | 'F' | 'C' | 'Percussion'; line: number; octave_change: number };

/// Which clef a Track/Channel Mapping row's staves get.
export type ClefChoice = 'ByRegister' | { Clef: Clef };

/// Written-to-sounding, as the model's `Part::transpose` holds it.
export type Transpose = { chromatic: number; diatonic: number; octave_change: number };

/// One row of the Track/Channel Mapping dialog: one part.
export type StaffMapping = {
  tracks: number[];
  channels: number[];
  filter: KeyRange | null;
  split: Split;
  name: string | null;
  transpose: Transpose | null;
  clef: ClefChoice;
  percussion: boolean;
};

/// Tracks Become Staves / Channels Become Staves / Set Track-to-Staff List.
export type StaffLayout =
  | 'TracksBecomeStaves'
  | 'ChannelsBecomeStaves'
  | { SetTrackToStaffList: StaffMapping[] };

/// Create Percussion Staves: the channels (0-based) written unpitched, on a
/// percussion staff with drum-set noteheads, rather than as pitched notes.
export type PercussionOptions = { create: boolean; channels: number[] };

/// One file format the engine was built with.
export type FormatInfo = {
  id: string;
  name: string;
  /// Extensions it reads, lowercase and without the dot.
  reads: string[];
  /// Extensions it writes; empty for a format that is only read.
  writes: string[];
};

/// One track that has notes, as `midiSummary` reports it.
export type TrackSummary = {
  index: number;
  name: string | null;
  channels: number[];
  lowest: number;
  highest: number;
  notes: number;
};

/// What a MIDI file holds, for the Track/Channel Mapping dialog to build its
/// rows from.
export type FileSummary = { tracks: TrackSummary[] };

/// No Tuplets / Mix Rhythms / Space Notes Evenly in Beat, on the
/// Quantization Settings dialog.
export type Rhythm = 'NoTuplets' | 'MixRhythms' | 'SpaceNotesEvenlyInBeat';

/// Allow / Remove / Convert to Real Notes, governing a note performed
/// shorter than `smallest_note_value`.
export type GraceNotes = 'Allow' | 'Remove' | 'ConvertToRealNotes';

/// What a user has asked the quantiser to do, named after Finale's own
/// Quantization Settings dialog. `remove_notes_smaller_than` is in whole
/// notes, exact, the same as `Beats` above.
export type QuantiseSettings = {
  smallest_note_value: NoteValue;
  rhythm: Rhythm;
  remove_notes_smaller_than: Beats;
  minimize_number_of_rests: boolean;
  soften_syncopations: boolean;
  allow_dotted_rests_in_simple_meters: boolean;
  allow_dotted_rests_in_compound_meters: boolean;
  /// Write overlapping notes that share no onset in a second voice rather
  /// than cutting the earlier one off.
  include_voice_two: boolean;
  grace_notes: GraceNotes;
  /// The finest value a note end snaps to; onsets keep `smallest_note_value`.
  sensitivity_level: NoteValue;
};

/// The Import MIDI File Options dialog's own fields — everything on it but
/// the Quant Settings button, which edits `QuantiseSettings` separately.
export type MidiImportChoice = {
  layout: StaffLayout;
  key: KeyChoice;
  time: TimeChoice;
  percussion: PercussionOptions;
};

/// Everything `importMidi` takes. `quantisation` is left out where nothing
/// was ever saved, the same as every other field [`otofu_midi::ImportOptions`]
/// defaults on the Rust side — `JSON.stringify` drops an `undefined` field
/// rather than sending `null`, which is what makes that work.
export type MidiImportOptions = MidiImportChoice & { quantisation?: QuantiseSettings };

export type RehearsalStyle = 'Letter' | 'Number' | 'Measure';

export type RepeatSign =
  | 'Segno'
  | 'Coda'
  | 'ToCoda'
  | 'Fine'
  | 'DcAlFine'
  | 'DcAlCoda'
  | 'DsAlFine'
  | 'DsAlCoda';

/// Finale's categories for text on a staff.
export type TextKind = 'Expressive' | 'Technique' | 'TempoAlteration' | 'Dynamic';

export type StaffText = { text: string; kind: TextKind };

/// Without `text` there are no words, and without `per_minute` no metronome
/// mark.
export type TempoText = {
  text: string;
  beat: NoteValue;
  dots: number;
  per_minute: string;
  parentheses: boolean;
};

/// What `Otofu.markSet` is asked to put on or take off.
export type MarkChange =
  | { Text: StaffText }
  | { Tempo: TempoText }
  | { Rehearsal: RehearsalStyle }
  | { Repeat: RepeatSign };

/// What the page menu ticks under Text and Signs and what its dialogs open
/// with, as `Otofu.placeMarks` answers.
export type PlaceMarks = {
  text: StaffText;
  tempo: TempoText;
  rehearsal: RehearsalStyle | null;
  repeats: RepeatSign[];
  /// The one thing held is a metronome mark, which a double-click opens in
  /// the dialog.
  metronome: boolean;
  /// The same for a dynamic, which opens in the Text dialog.
  dynamic: boolean;
};

/// What an edit did: how many pages there now are, which of them to draw
/// again, and what the edit brought into being — the engine mints those ids,
/// so an insertion is the only way to learn them.
export type Changed = { pages: number; redraw: number[]; added: number[]; parts: boolean };

/// A key of the lengths mode (`LengthKey`), as `lengthsAct` reads it.
export type LengthKey =
  | { Value: NoteValue }
  | 'Dot'
  | 'Tie'
  | 'Tuplet'
  | 'Rest'
  | 'Delete'
  | 'Next'
  | 'Previous';

/// Why a key of the lengths mode did nothing (`LengthRefusal`).
export type LengthRefusal =
  | 'NoRoom'
  | 'NoRoomInTuplet'
  | 'NotATuplet'
  | { Crosses: { number: number } }
  | 'NoTie'
  | 'LastNote'
  | 'NoPlace';

/// What a key of the lengths mode did (`LengthStep`), already applied where
/// `changed` is there; `select` is the current unit.
export type LengthStep =
  | 'Ignored'
  | { Refused: LengthRefusal }
  | { Done: { changed: Changed | null; select: number[]; heard: number[] } };

/// Which engraving of the document is shown, as `Otofu.view` answers: the full
/// score, or one part by its id.
export type View = 'Score' | { Part: number };

/// A part the picker can show on its own, as `Otofu.partViews` lists it. A
/// part named only by its players' numbers carries its group's name first. A
/// part the source left unnamed has no name, whatever group it is in, and is
/// labelled by its place in the list.
export type PartView = { id: number; name: string | null };

/// The settings a view is engraved with, as `Otofu.options` answers. The
/// layout panel edits the page and the staff and sends the rest back as it
/// came.
export type EngraveOptions = {
  page: {
    size: { width_mm: number; height_mm: number };
    margins: { top: number; right: number; bottom: number; left: number };
    even_left: number | null;
    [key: string]: unknown;
  };
  staff: { space_mm: number };
  [key: string]: unknown;
};

/// What an id turned out to be, as `Otofu.read` answers. The engine answers
/// nothing at all for a kind it has no reading for, so this needs no variant
/// standing for one.
export type Reading =
  | {
      Note: {
        /// The chord it is one of, and nothing for a grace note.
        chord: number | null;
        /// The group of ornaments it is one of, and nothing for an ordinary
        /// note. Exactly one of this and `chord` is answered.
        grace: number | null;
        placement: NotePlacement;
        accidental: Accidental | null;
        head: NoteheadShape;
      };
    }
  | { Chord: { duration: Duration; stem: StemDirection } }
  | { Grace: { value: NoteValue; slash: boolean } };

export function isNote(reading: Reading): reading is Extract<Reading, { Note: unknown }> {
  return 'Note' in reading;
}

export function isChord(reading: Reading): reading is Extract<Reading, { Chord: unknown }> {
  return 'Chord' in reading;
}

export function isGrace(reading: Reading): reading is Extract<Reading, { Grace: unknown }> {
  return 'Grace' in reading;
}

const ALTERATIONS: Record<number, string> = {
  [-4]: '𝄫',
  [-3]: '¾♭',
  [-2]: '♭',
  [-1]: '¼♭',
  0: '',
  1: '¼♯',
  2: '♯',
  3: '¾♯',
  4: '𝄪',
};

/// A placement as a reader would say it: C♯5, or where a drum sits.
export function spelled(placement: NotePlacement): string {
  if ('Pitched' in placement) {
    const { step, alter_quarters, octave } = placement.Pitched;
    // Past a double sharp or flat, which only a file can hold, the number of
    // semitones is said.
    const semitones = alter_quarters / 2;
    const alteration =
      ALTERATIONS[alter_quarters] ?? `${semitones > 0 ? '+' : ''}${semitones}`;
    return `${step}${alteration}${octave}`;
  }
  const display = placement.Unpitched.display;
  return display ? `unpitched, on ${display[0]}${display[1]}` : 'unpitched';
}

/// A length as a reader would write it: 3/4, or 1 where it is a whole note.
export function fraction([numerator, denominator]: Beats): string {
  return denominator === 1 ? `${numerator}` : `${numerator}/${denominator}`;
}

/// The next entry of a list, wrapping round; the first where the current one
/// is not in it at all.
export function after<T>(list: readonly T[], current: T): T {
  return list[(list.indexOf(current) + 1) % list.length];
}
