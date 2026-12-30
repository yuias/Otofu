<script lang="ts">
  import { flushSync, onMount, tick } from 'svelte';
  import { ContextMenu, Tooltip } from 'bits-ui';
  import { m } from './paraglide/messages.js';
  import { getLocale } from './paraglide/runtime.js';
  import EndingDialog from './components/EndingDialog.svelte';
  import FileInfoDialog from './components/FileInfoDialog.svelte';
  import InstrumentDialog from './components/InstrumentDialog.svelte';
  import KeyDialog from './components/KeyDialog.svelte';
  import InstrumentPanel from './components/InstrumentPanel.svelte';
  import LayoutDialog from './components/LayoutDialog.svelte';
  import MidiImportDialog from './components/MidiImportDialog.svelte';
  import NewScoreDialog from './components/NewScoreDialog.svelte';
  import PdfExportDialog from './components/PdfExportDialog.svelte';
  import PageView from './components/PageView.svelte';
  import QuantisationDialog from './components/QuantisationDialog.svelte';
  import RecoveryDialog from './components/RecoveryDialog.svelte';
  import StatusBar, { type Hint } from './components/StatusBar.svelte';
  import ToolPalette from './components/ToolPalette.svelte';
  import TopBar, { type Fit } from './components/TopBar.svelte';
  import TimeSignatureDialog from './components/TimeSignatureDialog.svelte';
  import TempoDialog from './components/TempoDialog.svelte';
  import TextDialog from './components/TextDialog.svelte';
  import TupletDialog from './components/TupletDialog.svelte';
  import TrackMappingDialog from './components/TrackMappingDialog.svelte';
  import VersionNoticeDialog from './components/VersionNoticeDialog.svelte';
  import Icon from './components/Icon.svelte';
  import { durationName, headName, restName, roleName, stemName, valueName } from './lib/labels';
  import { applyPaper, recallPaper, type Paper } from './lib/paper';
  import { recallPdf, type PdfChoice } from './lib/pdf';
  import { keepNames, nameLanguage, recallNames, type NamesChoice } from './lib/names';
  import { keepQuarterForm, recallQuarterForm, type QuarterForm } from './lib/quarter-form';
  import { printPdf } from './lib/print';
  import { Autosave, claimSlot, nextOrphan, type Orphan } from './lib/recovery';
  import { focusPage } from './lib/focus';
  import { allowed, keepWanted, listen, offered, recallWanted, type MidiInput } from './lib/midi-input';
  import {
    blank,
    documentText,
    formats,
    importFile,
    importMidi,
    chordNamePaste,
    instrumentName,
    keySigns,
    lyricPaste,
    midiSummary,
    open,
    quantisationDefaults,
    type Otofu,
  } from './lib/engine';
  import {
    defaultMapping,
    keepQuantisation,
    clefKey,
    PITCHED_CLEFS,
    recallMidiImport,
    recallQuantisation,
    toChoice,
  } from './lib/midi';
  import {
    actionFor,
    ALTERNATE_KEY,
    keysFor,
    valueOf,
    ENTERABLE,
    type Action,
    type Enterable,
  } from './lib/shortcuts';
  import { KEYS } from './lib/keys';
  import {
    key,
    type DrawItem,
    type FontSpec,
    type Hit,
    type Page,
    type Rest,
    type Source,
  } from './lib/drawlist';
  import {
    after,
    fraction,
    isGrace,
    isNote,
    spelled,
    HEADS,
    type Accidental,
    type BarAnswer,
    type BarChange,
    type Duration,
    type BarlineStyle,
    type BarMarks,
    type BarStyle,
    type GroupSymbol,
    type BreakSign,
    type Clef,
    type BarRange,
    type Changed,
    type ChordMark,
    type Command,
    type EngraveOptions,
    type Entry,
    type EntryMode,
    type Erasure,
    type FileSummary,
    type FormatInfo,
    type Graced,
    type Gracing,
    type Held,
    type Instrument,
    type Leave,
    type LengthKey,
    type LengthRefusal,
    type LengthStep,
    type LineKind,
    type LineMove,
    type LineStop,
    type MarkChange,
    type Marked,
    type TupletNumbers,
    type Articulation,
    type PlaceMarks,
    type RehearsalStyle,
    type RepeatSign,
    type MidiImportChoice,
    type NewDocument,
    type Origin,
    type NoteheadShape,
    type NoteValue,
    type PartEdit,
    type PartRefusal,
    type PartRow,
    type PartsDone,
    type PartView,
    type QuantiseSettings,
    type Reading,
    type RhythmAnswer,
    type RhythmRefusal,
    type ScoreInfo,
    type StaffMapping,
    type StaffText,
    type TextKind,
    type TempoText,
    type TimeSignature,
    type TypePlace,
    type TypeSpot,
    type TypedAnswer,
    type View,
  } from './lib/commands';

  /// One measure of one staff as the engine draws it (`Session::bar_at`).
  type Bar = {
    part: number;
    staff: number;
    measure: number;
    number: number;
    left: number;
    right: number;
    top: number;
    bottom: number;
    line: number;
  };
  /// A selected block of bars, with its printed numbers, the notes and rests
  /// in it as the score stands, and the staves of the range's two ends.
  type PickedBars = {
    range: BarRange;
    first: number;
    last: number;
    ids: number[];
    staves: [number, number];
  };
  /// One thing the selection holds: the ink it colours, the id it was read
  /// from, what was clicked on, and what the engine says it is. `nth` says which
  /// of an id's marks it is, so that Delete can tell them apart.
  ///
  /// `bars` is set where a click on a staff line selected bars: the line runs
  /// the width of its system, so its source names the whole staff. A pick with
  /// bars is the only one held.
  type Picked = {
    key: string;
    id: number;
    nth: number;
    role: string;
    reading: Reading | null;
    bars?: PickedBars;
  };

  /// Where the next key of a MIDI keyboard goes, as drawn (`CaretLine`).
  type CaretLine = { page: number; x: number; top: number; bottom: number };
  /// What a message of the keyboard, or the rest key, did (`Pressed`).
  type Pressed =
    | 'Ignored'
    | 'Refused'
    | { Entered: { changed: Changed; entered: number[]; onset: Entry['onset'] } };
  /// What an undo or redo did, and what it leaves to select (`History`).
  type Undone = { changed: Changed; gone: number[]; select: number[]; waiting: boolean };

  type Box = { left: number; top: number; right: number; bottom: number };

  let engine: Otofu | null = $state(null);
  let fonts: FontSpec[] = $state([]);
  let partViews: PartView[] = $state([]);
  let view = $state<View>('Score');
  /// The parts as the panel of instruments lists them, read again after every
  /// change. A copy, for the same reason as `caret`.
  let partRows: PartRow[] = $state([]);
  let partsOpen = $state(false);
  /// The setting, held here too for a browser that keeps none.
  let names: NamesChoice = $state(recallNames());
  /// Handed to every engine, which keeps it outside the document.
  let quarterForm: QuarterForm = $state(recallQuarterForm());
  /// The part of the row last touched in that panel.
  let touched: number | null = $state(null);
  let family = $state('serif');
  let capHeight = $state(0.7);
  let page: Page | null = $state(null);
  let index = $state(0);
  let pages = $state(0);
  let zoom = $state(4);
  let opened = $state('score.otofu');
  // A selection is view state, so it lives here rather than in the engine. It
  // is a list rather than a set of keys because what each entry is has to be
  // asked of the engine, and a set would have nowhere to keep the answers.
  let picks: Picked[] = $state([]);
  /// The notes a drag is moving, by id; empty outside a drag. `PageView`
  /// reads it to draw the preview, and `ondrop` reads it to send the move.
  let dragged: number[] = $state([]);
  /// The live step offset a drag preview stands at.
  let dragSteps = $state(0);
  /// What a press found, kept between `ongrab` and the drag actually
  /// starting: a click that never passes `SLIP` never needs it.
  let grabbedHit: Hit | null = null;
  /// An end of a line a press took hold of instead: what the engine names it,
  /// the page it was taken up on, since a drag does not go to another, whether
  /// the pointer has gone past the slip, and where it has it now.
  let endDrag: {
    grip: string;
    page: number;
    moved: boolean;
    stop: LineStop['drawn'] | null;
  } | null = $state(null);
  /// Whether the pointer rests where a press would take hold of an end.
  let overEnd = $state(false);
  let hovered: string | undefined = $state(undefined);
  /// The bar under the pointer where it rests on a staff line.
  let hoveredBar: Bar | undefined = $state(undefined);
  /// Where a right-click landed, in page units, kept so "Edit Text" can open
  /// the editor at the same point a double-click there would.
  let contextPoint: { x: number; y: number } | null = $state(null);
  /// Whether the point a right-click landed on is something `wording` answers
  /// for, which is what the context menu's "Edit Text" item is gated on.
  let contextTextHit = $state(false);
  /// The piece of text being typed into, or nothing. Held here rather than in
  /// the engine: until it is committed it is not part of the score.
  type Typing = {
    id: number;
    nth: number;
    role: string;
    /// The ink it stands over, which is hidden while the editor is up.
    key: string;
    text: string;
    /// Where and how to draw it, taken from the ink it replaces so that the
    /// letters do not move as they are typed. `left` is the anchor rather than
    /// the left edge and `top` the ink's middle, and `shift` moves the field
    /// onto them, so a centred title stays centred as it grows.
    left: number;
    top: number;
    shift: string;
    font: string;
    align: string;
  };
  let typing: Typing | null = $state(null);
  /// The field that goes along the notes. Its element holds its text, which is
  /// written there at once when the field moves, so that keys already queued
  /// find it; `text` here follows for the field's width.
  type Along = {
    /// Which typing this is: one element lasts for all of it.
    run: number;
    at: TypePlace;
    spot: TypeSpot;
    text: string;
    /// The field's text at the last call to the engine, or as it set it.
    was: string;
    /// What the field was given here, which its Undo goes back to, and whether
    /// that was selected whole.
    given: string;
    whole: boolean;
    /// What `Join` is told in place of `was`: the text given, or nothing where
    /// that is the rest of a text that was cut, since what is written here has
    /// not been opened.
    opened: string;
    /// What its Undo took back, for Redo.
    undone: string | null;
  };
  let along: Along | null = $state(null);
  let field: HTMLInputElement | null = $state(null);
  let runs = 0;
  let undoable = $state(false);
  let redoable = $state(false);
  // Whether a click puts a note in rather than selecting. Entering notes is a
  // mode because the two gestures are the same gesture: a click on an empty
  // space cannot both select what is not there and leave the score alone.
  let entering = $state(false);
  /// The value a click enters, kept while selecting so the mode comes back
  /// where it was left.
  let value: Enterable = $state('Quarter');
  /// What a click does to the music it lands on, kept while selecting for the
  /// same reason as `value`.
  let entryMode: EntryMode = $state('Insert');
  /// Whether a click enters a rest; off outside entry. Keys are not affected.
  let rests = $state(false);
  /// Whether a click enters a grace note; off outside entry, and never on with
  /// `rests`.
  let gracing = $state(false);
  /// The value in force while `gracing`, so that switching it off gives `value`
  /// back.
  let graceValue: Enterable = $state('Eighth');
  /// The value the palette shows, which is what goes in next.
  const shownValue = $derived(gracing ? graceValue : value);
  // Which voice a new note joins, or nothing to let the engine take the
  // measure's own — which is what a bar whose only voice is numbered two
  // wants, and what a single-voice score wants everywhere.
  let voice: number | null = $state(null);
  let status: string = $state(m.status_start());
  /// Whether the lengths mode is on, never together with `entering`. The
  /// selection is its current note.
  let settingLengths = $state(false);
  /// What the lengths mode says of the selection: whether nothing but the
  /// current unit is in it, and the value that unit is written with. Read again
  /// with each description of the selection, since the engine does not tell
  /// when its state changes.
  let lengthsNow: { alone: boolean; value: NoteValue | null } = $state.raw({
    alone: true,
    value: null,
  });

  const keyboardOffered = offered(navigator);
  /// Whether the menu item is checked, which it is from the moment it is
  /// chosen, while the browser may still be asking.
  let keyboardOn = $state(false);
  let keyboard: MidiInput | null = null;
  /// The engine's caret while entering, or at the current note of the lengths
  /// mode. A copy, read again wherever it can have moved, since nothing tells
  /// when the engine's state changes.
  let caret: CaretLine | null = $state(null);
  /// Counts the openings and closings, so that access granted late to one
  /// since given up is closed rather than kept.
  let keyboardAttempt = 0;

  /// The formats this build of the engine reads, which decide what the file
  /// pickers accept, what a chosen file is read as, and which menus exist.
  /// Empty until the engine has been asked.
  let formatList: FormatInfo[] = $state([]);
  const readable = $derived(formatList.flatMap((format) => format.reads));
  const musicxml = $derived(formatList.find((format) => format.id === 'musicxml'));
  const midi = $derived(formatList.find((format) => format.id === 'midi'));
  /// The tab's recovery copy, or nothing where the browser keeps none.
  let autosave: Autosave | null = null;
  /// The engine's revision when the document was last downloaded or opened,
  /// so a changed revision means unsaved changes.
  let savedRevision = 0;
  /// The copy offered back at start, kept locked until it is answered.
  let recovering: Orphan | null = $state(null);
  let recoverOpen = $state(false);

  onMount(() => {
    const hidden = () => {
      if (document.visibilityState === 'hidden') void autosave?.flush();
    };
    document.addEventListener('visibilitychange', hidden);
    void (async () => {
      formatList = await formats();
      const slot = await claimSlot();
      if (slot) {
        autosave = new Autosave(slot, () =>
          engine && engine.revision() !== savedRevision ? { bytes: engine.save(), name: opened } : null,
        );
      }
      await offer();
    })();
    void (async () => {
      // Where permission was already given, so that nothing is asked for.
      if (recallWanted() && (await allowed(navigator)) && !keyboardOn) await openKeyboard();
    })();
    return () => {
      document.removeEventListener('visibilitychange', hidden);
      closeKeyboard();
    };
  });

  async function openKeyboard() {
    const attempt = ++keyboardAttempt;
    keyboardOn = true;
    try {
      const opened = await listen(navigator, {
        message: keyed,
        sources: () => {
          if (attempt !== keyboardAttempt) return;
          // The release of a held key may never come from an input now gone.
          engine?.keysReleased();
          engine?.lengthsReleased();
        },
      });
      if (attempt === keyboardAttempt) keyboard = opened;
      else opened.close();
    } catch {
      if (attempt !== keyboardAttempt) return;
      keyboardOn = false;
      keepWanted(false);
      status = m.status_midi_denied();
    }
  }

  function closeKeyboard() {
    keyboardAttempt += 1;
    keyboard?.close();
    keyboard = null;
    keyboardOn = false;
    engine?.keysReleased();
    engine?.lengthsReleased();
  }

  function toggleKeyboard() {
    keepWanted(!keyboardOn);
    if (keyboardOn) closeKeyboard();
    else void openKeyboard();
  }

  function readCaret() {
    let line: string | undefined;
    if (entering) {
      line = engine?.caretLine(voice ?? undefined);
    } else if (settingLengths && !heldBars && picks.length > 0 && engine?.lengthsHolds(pickedIds)) {
      line = engine.lengthsCaret();
    }
    caret = line ? JSON.parse(line) : null;
  }

  /// A message of the MIDI keyboard. A press enters a note while entering, or
  /// gives the current note its pitch in the lengths mode, only while the
  /// window has the focus and nothing else takes input; a release counts either
  /// way.
  function keyed(bytes: Uint8Array) {
    if (!engine || (!entering && !settingLengths)) return;
    // A MIDI message has no target, so the focused element says whether a menu
    // or a field is in use.
    const accept = takesInput(document.activeElement) && document.hasFocus();
    let answer: string;
    try {
      if (settingLengths) {
        // Nor where more than the current note is selected.
        const alone = !heldBars && engine.lengthsHolds(pickedIds);
        answer = engine.lengthsKey(bytes, pickedIds, accept && alone);
      } else {
        answer = engine.key(bytes, accept, shownValue, voice ?? undefined, entryMode);
      }
    } catch (error) {
      status = failed(error);
      return;
    }
    if (settingLengths) stepped(answer);
    else answered(answer, false);
  }

  /// The rest key: a rest of the chosen value goes in at the caret.
  function enterRest() {
    if (!engine) return;
    let answer: string;
    try {
      answer = engine.keysRest(shownValue, voice ?? undefined, entryMode);
    } catch (error) {
      status = failed(error);
      return;
    }
    answered(answer, true);
  }

  /// Selects and shows what a key entered, or says why it did not.
  function answered(answer: string, rest: boolean) {
    if (!engine) return;
    const pressed: Pressed = JSON.parse(answer);
    if (pressed === 'Ignored') return;
    if (pressed === 'Refused') {
      status = m.status_refused();
      return;
    }
    const { changed, entered, onset } = pressed.Entered;
    settle(changed);
    pickNotes(entered);
    status = m.status_entered({
      value: (rest ? restName : valueName)(shownValue),
      onset: fraction(onset),
      mode: modeName(entryMode),
    });
    followCaret(entered[0]);
  }

  /// Turns to the caret, which may have left the page of what it follows, and
  /// scrolls it into view. A caret on a staff that is not drawn leaves `note`
  /// to be shown.
  function followCaret(note: number) {
    if (!engine) return;
    const drawn = engine.drawnAt(note);
    const shown: { page: number } | null = caret ?? (drawn ? JSON.parse(drawn) : null);
    if (!shown) return;
    if (shown.page !== index) show(shown.page);
    tick().then(() => {
      const target =
        document.querySelector('svg .caret') ??
        document.querySelector(`[data-source="${note}.0"]`);
      target?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
  }

  async function offer() {
    recovering = await nextOrphan();
    recoverOpen = recovering !== null;
  }

  async function restore() {
    const orphan = recovering;
    if (!orphan) return;
    let opened = false;
    try {
      opened = await began(await documentText(orphan.bytes), orphan.name);
    } catch (error) {
      status = `${error}`;
    }
    // The old copy goes only once this tab's own holds the restored document;
    // otherwise it stays to be offered again.
    let kept = false;
    if (opened) {
      // Differs from every revision, so the restored document is written
      // under this tab's own slot.
      savedRevision = -1;
      kept = (await autosave?.flush()) === true;
    }
    if (kept) await orphan.discard();
    else orphan.release();
    recovering = null;
  }

  async function discardRecovered() {
    await recovering?.discard();
    await offer();
  }

  function keepRecovered() {
    recovering?.release();
    recovering = null;
  }

  let opening: HTMLInputElement | null = $state(null);
  /// The picker File › Import › MusicXML opens, limited to MusicXML files so
  /// it cannot be mistaken for the general Open dialog.
  let importing: HTMLInputElement | null = $state(null);
  /// The picker MIDI › Import MIDI File… opens; its `onchange` goes through
  /// `chooseMidiFromMenu`, which forces the dialog open even when "Don't
  /// show this during File Open" is on.
  let importingMidi: HTMLInputElement | null = $state(null);
  /// Set by `chooseMidiFromMenu` once the picker has a file, read and
  /// cleared at the top of `choose`. Not `$state`: nothing renders it. Set on
  /// `onchange` rather than the click that opens the picker, so a cancelled
  /// picker leaves no stale flag for the next File › Open.
  let forceMidiDialog = false;
  let creating = $state(false);
  let infoOpen = $state(false);
  /// The title block `FileInfoDialog` opens with, read fresh from the engine
  /// each time it is asked to open. Nothing while there is no engine to ask.
  let editingInfo: ScoreInfo | null = $state(null);
  /// The file `choose` found to be a MIDI file. Kept between opening the
  /// Import MIDI File Options dialog on it and that dialog's own OK; or, when
  /// "Don't show this during File Open" is on, set and consumed at once by
  /// `importMidiFile` without the dialog ever opening.
  let pendingMidi: File | null = $state(null);
  let midiOpen = $state(false);
  let pdfOpen = $state(false);
  let timeOpen = $state(false);
  /// What `TimeSignatureDialog` was opened on: the held range, and the metre
  /// in force at its first bar.
  let timeAsked: { range: string; time: TimeSignature } | null = $state(null);
  let instrumentOpen = $state(false);
  /// What `InstrumentDialog` was opened on: the held range, and what plays its
  /// first bar.
  let instrumentAsked: { range: string; current: Instrument | null } | null = $state(null);
  let endingOpen = $state(false);
  /// What `EndingDialog` was opened on: the held range, and the numbers of its
  /// ending.
  let endingAsked: { range: string; numbers: number[] } | null = $state(null);
  let keyOpen = $state(false);
  /// What `KeyDialog` was opened on: the held range, and the signs of its key.
  let keyAsked: { range: string; signs: string } | null = $state(null);
  let tupletOpen = $state(false);
  /// What `TupletDialog` was opened on: the selection, the entry mode in force,
  /// which says how room is made, and the ratio of the tuplet the selection was
  /// in, which OK changes, or null where OK makes one.
  let tupletAsked: {
    ids: string;
    entering: EntryMode | undefined;
    had: TupletNumbers | null;
  } | null = $state(null);
  let textOpen = $state(false);
  /// What `TextDialog` was opened on: the selection, and the words held there.
  let textAsked: { sources: string; held: StaffText } | null = $state(null);
  let tempoOpen = $state(false);
  /// The same, for `TempoDialog`.
  let tempoAsked: { sources: string; held: TempoText } | null = $state(null);
  let layoutOpen = $state(false);
  /// The settings `LayoutDialog` opens with, read fresh from the engine each
  /// time it is asked to open, the same as `editingInfo`.
  let editingLayout: EngraveOptions | null = $state(null);
  /// What `midiSummary` answered for the pending file, for the Track/Channel
  /// Mapping dialog's own summary list and its Reset. Null while the fetch
  /// failed or has not answered yet; the list layout still works then, since
  /// `toChoice` falls back to Tracks Become Staves when the rows are empty.
  let midiFileSummary: FileSummary | null = $state(null);
  let mappingRows: StaffMapping[] = $state([]);
  let mappingOpen = $state(false);
  let quantOpen = $state(false);
  let versionOpen = $state(false);
  let versionKind: 'newer' | 'older' = $state('newer');
  /// Whether the user already agreed to write the current format over a
  /// document read from an older one. The engine's origin describes the file
  /// and never changes, so asking once per opened document is tracked here.
  let olderConfirmed = false;
  /// The quantisation settings `QuantisationDialog` opens with, read fresh
  /// each time it is asked to open, the same as `editingInfo`. Nothing while
  /// nothing has fetched them from local storage or the engine yet.
  let quantSettings: QuantiseSettings | null = $state(null);
  let paper: Paper = $state(recallPaper());
  // Every piece of ink drawn for one thing carries the same source, so one
  // class colours all of them and nothing is drawn again.
  const selected = $derived(new Set(picks.map((pick) => pick.key)));
  /// The held block of bars, where that is what is selected.
  const heldBars: PickedBars | undefined = $derived(picks[0]?.bars);
  /// Its bars as the page shown draws them now: read again whenever the page
  /// is, so an edit that moves the bars moves their highlight.
  const pickedBars: Bar[] = $derived.by(() => {
    if (!heldBars || !engine || !page) return [];
    return JSON.parse(engine.bars_in(index, JSON.stringify(heldBars.range)));
  });
  /// The signs of the breaks on the page shown, only while bars are selected.
  /// Read again as their bars are: a break can leave the page drawn the same.
  const breakSigns: BreakSign[] = $derived.by(() => {
    if (!heldBars || !engine || !page) return [];
    return JSON.parse(engine.breaks_on(index));
  });
  // Every gesture below takes the ids of what is picked and lets the engine
  // resolve them. Selected bars are the notes and rests in them.
  const ids = $derived(heldBars?.ids ?? [...new Set(picks.map((pick) => pick.id))]);
  const pickedIds = $derived(JSON.stringify(ids));
  /// Whether the palette's value buttons are the digits of the lengths mode,
  /// rather than the choice of what goes in next.
  const valuesAreKeys = $derived(settingLengths && !heldBars && lengthsNow.alone);
  /// The value the palette marks: in the lengths mode the current note's, which
  /// is none where no one value writes it, else the one that goes in next.
  const markedValue: NoteValue | null = $derived(
    !valuesAreKeys ? shownValue : picks.length === 0 ? null : lengthsNow.value,
  );
  // What the picks resolve to — a note answers for its chord, and two notes of
  // one chord are one stem and one duration. A grace group is its own list
  // because its value is set by a different command: a grace takes no dots and
  // joins no tuplet.
  //
  // Reads `ids` rather than `pickedIds`: an undo can leave the same ids picked
  // and change what they name, a grace note turned back into a note, and an
  // unchanged string would not ask the engine again. `settle` assigns `picks`
  // after every edit.
  const holding: Held = $derived.by(() => {
    const answer = engine?.held(JSON.stringify(ids));
    return answer
      ? JSON.parse(answer)
      : { notes: [], chords: [], graces: [], rests: [], curves: [], lines: [] };
  });
  // Read like `holding`, for the same reason.
  const marked: Marked = $derived.by(() => {
    const answer = engine?.marked(JSON.stringify(ids));
    return answer ? JSON.parse(answer) : {
      breath: false,
      articulations: [],
      fermata: false,
      cue: false,
      hidden: false,
      double_dot: false,
      tuplet: false,
      fingering: null,
      dynamic: null,
      chord_marks: [],
      arpeggio: false,
      grace_slash: false,
      tremolo_pair: false,
      tremolo_pair_strokes: null,
      curves: [],
    };
  });
  /// Whether only ornaments are picked, which the accidental keys then put
  /// their sign over. The engine answers for no other selection, whichever
  /// the sign.
  const onlyOrnaments = $derived.by(() => engine?.ornamentSign(sources(), 'Sharp') !== undefined);
  /// What the page menu ticks under Text and Signs; null where it is not
  /// offered.
  const placeMarks: PlaceMarks | null = $derived.by(() => {
    const answer = engine?.placeMarks(sources());
    return answer ? JSON.parse(answer) : null;
  });
  /// What the page menu ticks for the held bars; null without any. Names `ids`
  /// so that it is read again after an edit that keeps the same bars.
  function nextEnding(number: number): string {
    if (number === 2) return m.ctx_second_ending();
    if (number === 3) return m.ctx_third_ending();
    if (number === 4) return m.ctx_fourth_ending();
    return m.ctx_later_ending();
  }
  const barMarks: BarMarks | null = $derived.by(() => {
    void ids;
    const answer = heldBars && engine?.bar_marks(JSON.stringify(heldBars.range));
    return answer ? JSON.parse(answer) : null;
  });
  const notes = $derived(holding.notes);
  const chords = $derived(holding.chords);
  const graces = $derived(holding.graces);
  /// The one note, chord, grace or rest held, with the clef in force there,
  /// which the page menu offers to change. Null with bars held, which have a
  /// Clef of their own.
  const clefHere: { id: number; clef: Clef } | null = $derived.by(() => {
    const events = [...holding.chords, ...holding.graces, ...holding.rests];
    if (heldBars || events.length !== 1) return null;
    const answer = engine?.clef_there(events[0]);
    return answer ? { id: events[0], clef: JSON.parse(answer) } : null;
  });
  /// Whether a held rest states a place to take back. Names `ids` so that it
  /// is read again after an edit.
  const canRestAuto = $derived.by(() => engine?.restAuto(JSON.stringify(ids)) !== undefined);
  /// `dragged`, as `PageView` wants it: a note's notehead and accidental are
  /// drawn under separate sources that share only the id.
  const draggedNotes = $derived(new Set(dragged));
  // What the context menu's "Delete" and "Note ↔ Rest" items are gated on —
  // the same kinds `hints` offers the keys for. A grace takes no rest, so it
  // is left out of the second.
  const canDelete = $derived(
    [notes, chords, graces, holding.rests, holding.curves, holding.lines].some(
      (each) => each.length > 0,
    ),
  );
  const canRestToggle = $derived(chords.length > 0 || holding.rests.length > 0);
  // Grace notes with no chord beside them, where the menu is short enough for
  // their two items to stand at its top level.
  const graceOnly = $derived(!heldBars && graces.length > 0 && chords.length === 0);
  const onlyCurves = $derived(
    holding.curves.length > 0 &&
      [notes, chords, graces, holding.rests].every((each) => each.length === 0),
  );
  // Dots go on rests where no chord is held.
  const canDot = $derived(chords.length > 0 || holding.rests.length > 0);
  /// The ratio of the one tuplet that holds all of the selection; null where
  /// there is none to change. Reads `ids` like `holding`, for the same reason.
  const tupletHeld: TupletNumbers | null = $derived.by(() => {
    const answer = engine?.tupletRatio(JSON.stringify(ids));
    return answer ? JSON.parse(answer) : null;
  });
  // Held in tuplets whose ratio cannot be changed, there is nothing to ask.
  const canTupletOther = $derived(canDot && !heldBars && (!marked.tuplet || tupletHeld !== null));
  /// The head the context menu's Notehead submenu marks as current: the first
  /// selected note's, since `setHead` sets every selected note to the one
  /// chosen regardless of what each started as.
  const currentHead = $derived.by(() => {
    const first = notes.length > 0 ? readingOf(notes[0]) : null;
    return first && isNote(first) ? first.Note.head : null;
  });

  const dynamicChoices = $derived([
    ['none', m.dynamic_none()],
    ['ppp', m.dynamic_ppp()],
    ['pp', m.dynamic_pp()],
    ['p', m.dynamic_p()],
    ['mp', m.dynamic_mp()],
    ['mf', m.dynamic_mf()],
    ['f', m.dynamic_f()],
    ['ff', m.dynamic_ff()],
    ['fff', m.dynamic_fff()],
    ['fp', m.dynamic_fp()],
    ['sf', m.dynamic_sf()],
    ['sfz', m.dynamic_sfz()],
  ]);
  const clefChoices: [keyof typeof PITCHED_CLEFS, string][] = $derived([
    ['treble', m.map_clef_treble()],
    ['bass', m.map_clef_bass()],
    ['alto', m.map_clef_alto()],
    ['tenor', m.map_clef_tenor()],
    ['treble_8vb', m.map_clef_treble_8vb()],
    ['bass_8vb', m.map_clef_bass_8vb()],
  ]);
  const keyChoices: [number, string][] = $derived(KEYS.map(([fifths, name]) => [fifths, name()]));
  /// The usual key the page menu ticks; none in a custom key, which ticks Custom… instead.
  const currentKey = $derived(barMarks?.key && 'Fifths' in barMarks.key ? barMarks.key.Fifths : null);
  const slashChoices: [BarStyle, string][] = $derived([
    ['Slashes', m.ctx_slash_beats()],
    ['Rhythm', m.ctx_slash_rhythm()],
  ]);
  const staffBracketChoices: [GroupSymbol, string][] = $derived([
    ['Bracket', m.staff_bracket_bracket()],
    ['Brace', m.staff_bracket_brace()],
    ['Line', m.staff_bracket_line()],
  ]);
  const barlineChoices: [BarlineStyle, string][] = $derived([
    ['Regular', m.barline_single()],
    ['Double', m.barline_double()],
    ['Final', m.barline_final()],
  ]);
  const perSystemChoices: [number, string][] = [1, 2, 3, 4, 5, 6, 7, 8].map((n) => [n, `${n}`]);
  const timesChoices: [number, string][] = $derived([
    [2, m.times_2()],
    [3, m.times_3()],
    [4, m.times_4()],
  ]);
  /// The pickups shorter than the held bar, each as the JSON of what the
  /// engine takes.
  const pickupChoices: [string, string][] = $derived.by(() => {
    const time = barMarks?.time;
    if (!time || time === 'Free') return [];
    const { groups, beat_type } = time.Measured;
    const beats = groups.reduce((sum, group) => sum + group, 0);
    const lengths: [NoteValue, number, number, string][] = [
      ['Eighth', 0, 1, m.pickup_eighth()],
      ['Quarter', 0, 2, m.pickup_quarter()],
      ['Quarter', 1, 3, m.pickup_dotted_quarter()],
      ['Half', 0, 4, m.pickup_half()],
      ['Half', 1, 6, m.pickup_dotted_half()],
    ];
    return [
      ['null', m.pickup_none()],
      ...lengths
        .filter(([, , eighths]) => eighths * beat_type < 8 * beats)
        .map(([value, dots, , name]): [string, string] => [JSON.stringify([value, dots]), name]),
    ];
  });
  const articulationChoices = $derived([
    ['Staccato', m.articulation_staccato()],
    ['Staccatissimo', m.articulation_staccatissimo()],
    ['Tenuto', m.articulation_tenuto()],
    ['Accent', m.articulation_accent()],
    ['Marcato', m.articulation_marcato()],
    ['UpBow', m.articulation_up_bow()],
    ['DownBow', m.articulation_down_bow()],
  ]);
  // The rest of the marks of Finale's library, grouped by who reads them. A
  // mark that only a file or a script gives has no row.
  const moreArticulationChoices: [Articulation, string][][] = $derived([
    [
      ['Harmonic', m.articulation_harmonic()],
      ['SnapPizzicato', m.articulation_snap_pizzicato()],
      ['Fingernails', m.articulation_fingernails()],
    ],
    [
      ['Stopped', m.articulation_stopped()],
      ['HalfStopped', m.articulation_half_stopped()],
      ['Open', m.articulation_open()],
    ],
    [
      ['DoubleTongue', m.articulation_double_tongue()],
      ['TripleTongue', m.articulation_triple_tongue()],
    ],
    [
      ['Stress', m.articulation_stress()],
      ['Unstress', m.articulation_unstress()],
    ],
    // The curves beside the head, put on short. Finale's library has no plop.
    [
      ['Scoop', m.articulation_scoop()],
      [{ Doit: 'Short' }, m.articulation_doit()],
      [{ Falloff: 'Short' }, m.articulation_falloff()],
    ],
  ]);
  const caesura: ChordMark = 'Caesura';
  const ornamentChoices: [ChordMark, string][] = $derived([
    [{ Ornament: 'Trill' }, m.ornament_trill()],
    [{ Ornament: 'InvertedMordent' }, m.ornament_short_trill()],
    [{ Ornament: 'Mordent' }, m.ornament_mordent()],
    [{ Ornament: 'Turn' }, m.ornament_turn()],
    [{ Ornament: 'InvertedTurn' }, m.ornament_inverted_turn()],
    [{ Ornament: 'DelayedTurn' }, m.ornament_delayed_turn()],
  ]);
  const arpeggioChoices: [ChordMark, string][] = $derived([
    [{ Arpeggio: { Rolled: { direction: null } } }, m.arpeggio_plain()],
    [{ Arpeggio: { Rolled: { direction: 'Up' } } }, m.arpeggio_up()],
    [{ Arpeggio: { Rolled: { direction: 'Down' } } }, m.arpeggio_down()],
    [{ Arpeggio: 'Together' }, m.arpeggio_together()],
  ]);
  const tremoloChoices: [ChordMark, string][] = $derived([
    [{ Tremolo: 1 }, m.tremolo_1()],
    [{ Tremolo: 2 }, m.tremolo_2()],
    [{ Tremolo: 3 }, m.tremolo_3()],
  ]);
  const tremoloPairChoices: [number, string][] = $derived([
    [1, m.tremolo_pair_1()],
    [2, m.tremolo_pair_2()],
    [3, m.tremolo_pair_3()],
  ]);
  // By the groups the Lines submenu draws.
  const lineChoices: [LineKind, string][][] = $derived([
    [
      ['OctaveUp', m.line_8va()],
      ['OctaveDown', m.line_8vb()],
      ['TwoOctavesUp', m.line_15ma()],
      ['TwoOctavesDown', m.line_15mb()],
    ],
    [['Trill', m.line_trill()]],
    [
      ['Pedal', m.line_pedal()],
      ['PedalLine', m.line_pedal_line()],
    ],
    [
      ['Glissando', m.line_glissando()],
      ['GlissandoWavy', m.line_glissando_wavy()],
    ],
    [['DashedSlur', m.line_dashed_slur()]],
    [
      ['Line', m.line_solid()],
      ['DashedLine', m.line_dashed()],
      ['Bracket', m.line_bracket()],
      ['DashedBracket', m.line_dashed_bracket()],
    ],
  ]);
  /// The lines that choosing would do something about for the selection, each
  /// with whether it would be taken off. Read only inside the open page menu,
  /// which is what makes it asked then: over a large selection the engine takes
  /// longer than a click may. Names `ids` as `barMarks` does.
  const lineRows: [LineKind, string, boolean][][] = $derived.by(() => {
    void ids;
    if (!engine) return [];
    const picked = sources();
    const ticked: LineKind[] = JSON.parse(engine.lineMarks(picked));
    return lineChoices
      .map((group) =>
        group
          .filter(([kind]) => engine?.lineToggle(picked, kind) !== undefined)
          .map(([kind, label]): [LineKind, string, boolean] => [kind, label, ticked.includes(kind)]),
      )
      .filter((group) => group.length > 0);
  });
  /// The marks to tick, as JSON: most are objects, which compare by content.
  const tickedMarks = $derived(new Set(marked.chord_marks.map((mark) => JSON.stringify(mark))));
  /// The same of More Articulations, a curve being ticked in whatever length
  /// it is held.
  const tickedMore = $derived(
    new Set([...marked.articulations, ...marked.curves].map((mark) => JSON.stringify(mark))),
  );
  const rehearsalChoices: [RehearsalStyle, string][] = $derived([
    ['Letter', m.ctx_rehearsal_letter()],
    ['Number', m.ctx_rehearsal_number()],
    ['Measure', m.ctx_rehearsal_measure()],
  ]);
  const repeatChoices: [RepeatSign, string][] = $derived([
    ['Segno', m.ctx_segno()],
    ['Coda', m.ctx_coda()],
    ['ToCoda', m.repeat_to_coda()],
    ['Fine', m.repeat_fine()],
    ['DcAlFine', m.repeat_dc_al_fine()],
    ['DcAlCoda', m.repeat_dc_al_coda()],
    ['DsAlFine', m.repeat_ds_al_fine()],
    ['DsAlCoda', m.repeat_ds_al_coda()],
  ]);
  const fingerChoices = $derived([
    ['none', m.fingering_none()],
    ['1', m.fingering_1()],
    ['2', m.fingering_2()],
    ['3', m.fingering_3()],
    ['4', m.fingering_4()],
    ['5', m.fingering_5()],
  ]);
  /// The choice the Fingering submenu ticks: "none" for no fingering, the
  /// digit when it is one of 1 to 5, and nothing for anything else ("12").
  const currentFinger = $derived(
    marked.fingering === null ? 'none' : fingerChoices.some(([value]) => value === marked.fingering) ? marked.fingering : '',
  );

  const hints: Hint[] = $derived.by(() => {
    const values = { keys: ENTERABLE.flatMap((each) => keysFor(`value:${each}`)), label: m.hint_value() };
    const del = { keys: keysFor('delete'), label: m.hint_delete() };
    const rest = { keys: keysFor('rest'), label: m.hint_rest() };
    // A grace note's head counts among the notes held, but takes no stem key,
    // dot or rest.
    const gracesAlone = chords.length === 0 && graces.length > 0;
    const nav = { keys: [...keysFor('next'), ...keysFor('previous')], label: m.hint_navigate() };
    // A field being typed in has the keys.
    if (settingLengths && !heldBars && !typing && !along) {
      const leave = { keys: keysFor('select'), label: m.hint_leave() };
      if (picks.length === 0) return [leave];
      if (lengthsNow.alone) {
        const dot = { keys: keysFor('dot'), label: m.hint_dot() };
        const before = { keys: keysFor('enterRest'), label: m.hint_rest_before() };
        return [values, dot, before, nav, leave];
      }
    }
    if (entering) {
      return [
        { keys: [], label: m.hint_place() },
        values,
        // Only shown once entry has left something selected: there is
        // nothing to delete or toggle the moment a click is about where to
        // put a note.
        ...(picks.length > 0 ? [del] : []),
        ...(picks.length > 0 && !gracesAlone ? [rest] : []),
        { keys: keysFor('select'), label: m.hint_leave() },
        // A grace click neither inserts nor overwrites.
        ...(gracing
          ? []
          : [
              {
                keys: [ALTERNATE_KEY],
                label: entryMode === 'Insert' ? m.hint_click_overwrite() : m.hint_click_insert(),
              },
            ]),
        { keys: ['Shift'], label: m.hint_click_chord() },
      ];
    }
    const stem = { keys: keysFor('stem'), label: m.hint_stem() };
    const dot = { keys: keysFor('dot'), label: m.hint_dot() };
    // `nav` is offered wherever a note, a chord or a rest stands selected:
    // every kind `Session::adjacent` answers for.
    // The plain arrows move selected bars.
    const pitchKeys: Action[] = heldBars ? ['pitchUp', 'pitchDown'] : ['up', 'down'];
    const pitch = { keys: pitchKeys.flatMap(keysFor), label: m.hint_pitch() };
    const accidental = {
      keys: (['sharp', 'flat', 'natural'] as Action[]).flatMap(keysFor),
      label: m.hint_accidental(),
    };
    if (gracesAlone) {
      // Only a head moves or takes a sign.
      return [...(notes.length > 0 ? [pitch, accidental] : []), values, nav, del];
    }
    if (notes.length > 0) {
      return [
        pitch,
        accidental,
        stem,
        values,
        dot,
        nav,
        del,
        rest,
      ];
    }
    if (chords.length > 0) return [stem, values, dot, nav, del, rest];
    // A rest carries no reading of its own, so it falls through every check
    // above; everything else that falls through the same way — a barline, a
    // staff line — is not a selection a deletion or a toggle touches, so the
    // keys are offered only where a rest is actually among what is held. A tie,
    // a slur or a line can only be deleted.
    if (holding.rests.length > 0) return [values, dot, nav, del, rest];
    if (holding.curves.length > 0 || holding.lines.length > 0) return [del];
    return [];
  });

  async function choose(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    if (!file) return;
    // Cleared so that opening the same file twice in a row still fires.
    input.value = '';
    // One-shot: only the click that opened this very picker forces the
    // dialog, not a later File › Open of another MIDI file.
    const forced = forceMidiDialog;
    forceMidiDialog = false;
    const extension = extensionOf(file.name);
    const format = formatList.find((candidate) => candidate.reads.includes(extension));
    if (format?.id === 'midi') {
      const stored = recallMidiImport();
      if (stored.skipDialog && !forced) {
        // Don't show this during File Open: import at once with the
        // remembered options. Mapping rows belong to a file and are never
        // stored, so a skipped import of the list layout falls back to one
        // staff per track, the same fallback `toChoice` gives for an empty
        // list.
        pendingMidi = file;
        await importMidiFile(toChoice(stored, []));
      } else {
        // Opens the Import MIDI File Options dialog rather than importing
        // straight away — unlike a saved document or a MusicXML file, a MIDI
        // file carries no notation of its own for the engine to read as is.
        pendingMidi = file;
        midiOpen = true;
        midiFileSummary = null;
        mappingRows = [];
        try {
          midiFileSummary = await midiSummary(new Uint8Array(await file.arrayBuffer()));
          mappingRows = defaultMapping(midiFileSummary);
        } catch {
          // The list radio is left usable: `toChoice` falls back to tracks
          // while the rows stay empty.
        }
      }
    } else if (format) {
      await importScore(file, extension);
    } else {
      status = m.status_opening({ name: file.name });
      await began(await documentText(new Uint8Array(await file.arrayBuffer())), file.name);
    }
  }

  /// `choose`, but first forces the Import MIDI File Options dialog open even
  /// when "Don't show this during File Open" is on — MIDI › Import MIDI
  /// File…'s own picker uses this instead of `choose` directly.
  function chooseMidiFromMenu(event: Event) {
    forceMidiDialog = true;
    choose(event);
  }

  /// The extension of a file name, lowercase and without the dot, or nothing
  /// when it has none.
  function extensionOf(name: string): string {
    const dot = name.lastIndexOf('.');
    return dot >= 0 ? name.slice(dot + 1).toLowerCase() : '';
  }

  /// Imports a file of one of the engine's formats other than MIDI and opens
  /// the document it converts to.
  ///
  /// A failure here happens before anything already open is touched, so it is
  /// reported without closing that document — unlike `began`'s own catch,
  /// which is reached only once a document was actually being opened.
  async function importScore(file: File, extension: string) {
    status = m.status_opening({ name: file.name });
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const document = await importFile(bytes, extension);
      await began(document, otofuName(file.name));
    } catch (error) {
      status = `${error}`;
    }
  }

  /// The name Save a copy offers for a document imported from `name`: the
  /// same base name, saved as `.otofu`.
  function otofuName(name: string): string {
    const dot = name.lastIndexOf('.');
    const base = dot > 0 ? name.slice(0, dot) : name;
    return `${base}.otofu`;
  }

  /// Imports the pending MIDI file with the given options and opens the
  /// document it converts to. Called either with what the Import MIDI File
  /// Options dialog's OK sent, or, when "Don't show this during File Open"
  /// skips that dialog, straight from `choose` with the remembered options.
  ///
  /// The quantisation half of those options comes from wherever the
  /// Quantization Settings dialog last left it — local storage, or the
  /// engine's own defaults where nothing was ever saved — rather than from
  /// this dialog, which never shows that half itself.
  async function importMidiFile(choice: MidiImportChoice) {
    const file = pendingMidi;
    pendingMidi = null;
    if (!file) return;
    status = m.status_opening({ name: file.name });
    try {
      const bytes = new Uint8Array(await file.arrayBuffer());
      const document = await importMidi(bytes, {
        ...choice,
        quantisation: recallQuantisation() ?? undefined,
      });
      await began(document, otofuName(file.name));
    } catch (error) {
      status = `${error}`;
    }
  }

  /// Opens the Quantization Settings dialog on the settings last saved, or
  /// the engine's own defaults where nothing was ever saved. Merged over the
  /// defaults rather than used outright, so a settings object saved before a
  /// field existed shows that field's default instead of `undefined`.
  async function openQuantisation() {
    quantSettings = { ...(await quantisationDefaults()), ...(recallQuantisation() ?? {}) };
    quantOpen = true;
  }

  /// What the Quantization Settings dialog's OK sends: the whole settings
  /// object, saved for both dialogs' next opening and for the next MIDI file
  /// imported.
  function applyQuantisation(settings: QuantiseSettings) {
    keepQuantisation(settings);
  }

  /// Opens a document, however it was come by: read off disk, or just made.
  /// One path, so the fonts are handed over in one place. Answers whether it
  /// opened.
  async function began(document: string, name: string): Promise<boolean> {
    try {
      const started = await open(document);
      // A field opened while this one was loading belongs to the old document.
      commit();
      engine = started.engine;
      engine.setQuarterForm(quarterForm);
      savedRevision = engine.revision();
      void autosave?.clear();
      family = started.family;
      capHeight = started.capHeight;
      opened = name;
      fonts = JSON.parse(engine.fonts());
      partViews = JSON.parse(engine.partViews());
      partRows = JSON.parse(engine.partRows());
      touched = null;
      view = 'Score';
      pages = engine.pageCount();
      picks = [];
      settingLengths = false;
      index = 0;
      show(0);
      // Entry mode outlasts the document, and the new engine's keys have no
      // place to go yet.
      if (entering) engine.keysStart('[]', undefined, index);
      readCaret();
      fit = 'width';
      undoable = false;
      redoable = false;
      status = m.status_opened({ name, count: pages });
      olderConfirmed = false;
      const origin: Origin = JSON.parse(engine.origin());
      if (typeof origin === 'object' && 'Newer' in origin) {
        versionKind = 'newer';
        versionOpen = true;
      }
      return true;
    } catch (error) {
      commit();
      engine = null;
      page = null;
      status = `${error}`;
      return false;
    }
  }

  function chooseNames(chosen: NamesChoice) {
    names = chosen;
    keepNames(chosen);
  }

  /// Changes no score, only the signs written from now on.
  function chooseQuarterForm(chosen: QuarterForm) {
    quarterForm = chosen;
    keepQuarterForm(chosen);
    engine?.setQuarterForm(chosen);
  }

  /// Makes the document the dialog describes and opens it. The language of
  /// names chosen there is the setting from then on.
  async function create(settings: NewDocument, chosen: NamesChoice) {
    entering = false;
    rests = false;
    gracing = false;
    try {
      if (await began(await blank(settings), 'untitled.otofu')) chooseNames(chosen);
    } catch (error) {
      status = `${error}`;
    }
  }

  /// Pixels per staff space at which the page is its printed size on a
  /// screen of the CSS reference density.
  function actualSize(shown: Page): number {
    return (shown.staff_space_mm * 96) / 25.4;
  }

  const percent = $derived(page ? Math.round((zoom / actualSize(page)) * 100) : 100);

  /// What the zoom follows as the window changes, or nothing where it was set
  /// by hand. A browser cannot know the screen's real density, so "printed
  /// size" is only nominal, and fitting is what a document opens at.
  let fit: Fit | null = $state('width');
  let workspace: HTMLElement | null = $state(null);
  let room = $state({ width: 0, height: 0 });

  /// The widest a fitted page is drawn, against its printed size: past this a
  /// wide window spends its width on a page too large to read whole.
  const FIT_MOST = 2;
  // The padding `main` keeps around the sheet, widened on both sides by the
  // palette's reach so a page fitted to the width does not run under it.
  const GUTTER = { width: 160, height: 76 };

  $effect(() => {
    if (!workspace) return;
    // Measured once now as well: an observer reports only when a frame is
    // painted, and a tab nobody is looking at paints none.
    room = { width: workspace.clientWidth, height: workspace.clientHeight };
    const watching = new ResizeObserver(([entry]) => {
      room = { width: entry.contentRect.width, height: entry.contentRect.height };
    });
    watching.observe(workspace);
    return () => watching.disconnect();
  });

  $effect(() => {
    if (!fit || !page || room.width === 0) return;
    const across = (room.width - GUTTER.width) / (page.size.width_mm / page.staff_space_mm);
    const down = (room.height - GUTTER.height) / (page.size.height_mm / page.staff_space_mm);
    const wanted = fit === 'width' ? across : Math.min(across, down);
    zoom = Math.max(actualSize(page) / 4, Math.min(actualSize(page) * FIT_MOST, wanted));
  });

  /// Steps the zoom by a quarter either way, which stops it following the
  /// window.
  function zoomBy(direction: -1 | 1) {
    if (!page) return;
    const actual = actualSize(page);
    fit = null;
    zoom = Math.min(actual * 4, Math.max(actual / 4, zoom * (direction > 0 ? 1.25 : 0.8)));
  }

  /// Sets the zoom to a fit, or to a percentage of the printed size.
  function zoomTo(to: Fit | number) {
    if (!page) return;
    if (typeof to === 'number') {
      fit = null;
      zoom = (actualSize(page) * to) / 100;
    } else {
      fit = to;
    }
  }

  /// Whether a pick is of a note or rest itself, not of a mark written on it.
  function isNoteInk(pick: Picked): boolean {
    const ink = [
      'Notehead',
      'Rest',
      'Accidental',
      'AugmentationDot',
      'Stem',
      'Flag',
      'Beam',
      'LedgerLine',
    ];
    return !engine?.attached(pick.nth) && ink.includes(pick.role);
  }

  /// Selects the notes or rests the lengths mode names.
  function selectUnit(select: number[]) {
    // Left as they are where they are these already: a grace chosen by its
    // stem is picked no other way.
    if (!heldBars && select.length === ids.length && select.every((id) => ids.includes(id))) return;
    picks = select.map((id): Picked => {
      const reading = readingOf(id);
      const role = !reading ? 'Rest' : isGrace(reading) ? 'Stem' : 'Notehead';
      return { key: `${id}.0`, id, nth: 0, role, reading };
    });
  }

  /// In the lengths mode, makes what has just been selected the current note,
  /// so that the caret, the status and the palette show it before a key comes.
  function followSelection() {
    if (!engine || !settingLengths) return;
    // A click on one piece of a note cut at a barline is a click on the note.
    if (!heldBars && engine.lengthsFollow(pickedIds) && picks.length === 1 && isNoteInk(picks[0])) {
      const current = engine.lengthsCurrent();
      const unit: Held = JSON.parse(engine.held(current));
      if (unit.chords.length + unit.rests.length > 1) selectUnit(JSON.parse(current));
    }
    const answer = engine.lengthsDuration();
    const duration: Duration | undefined = answer ? JSON.parse(answer) : undefined;
    lengthsNow = {
      alone: engine.lengthsHolds(pickedIds),
      value: typeof duration === 'object' && 'Written' in duration ? duration.Written.value : null,
    };
    readCaret();
  }

  /// The status line of the lengths mode: the note it is at, or that none is
  /// selected. Nothing outside the mode, and where something else or more is
  /// selected, which is described as while selecting.
  function lengthStatus(): string | undefined {
    if (!engine || !settingLengths) return;
    if (picks.length === 0) return m.status_lengths_none();
    if (!picks.every(isNoteInk) || !engine.lengthsHolds(pickedIds)) return;
    const current = engine.lengthsCurrent();
    // Once for all the pieces of a tied note.
    const pitches = new Set(
      (JSON.parse(current) as number[]).flatMap((id) => {
        const reading = readingOf(id);
        return reading && isNote(reading) ? [spelled(reading.Note.placement)] : [];
      }),
    );
    let what = [...pitches].join(' ');
    if (!what) {
      const unit: Held = JSON.parse(engine.held(current));
      // A grace chosen by its stem has no pitch to name, and is no rest.
      if (unit.rests.length === 0 || unit.chords.length > 0) return;
      what = m.role_Rest();
    }
    const duration = engine.lengthsDuration();
    if (!duration) return;
    return m.status_lengths({ what, value: durationName(JSON.parse(duration)) });
  }

  /// The key of the lengths mode `action` is, where it goes to the mode: it is
  /// on, no bars are selected, and nothing but the current unit, or nothing at
  /// all, is selected. The arrows go to it from several notes too, to one of
  /// which they lead. A mark is acted on as while selecting.
  function lengthKey(action: Action): LengthKey | undefined {
    if (!engine || !settingLengths || heldBars) return;
    const arrow = action === 'next' || action === 'previous';
    const noted = chords.length > 0 || graces.length > 0 || holding.rests.length > 0;
    if (!(arrow ? picks.length === 0 || noted : engine.lengthsHolds(pickedIds))) return;
    const value = valueOf(action);
    if (value !== undefined) return { Value: value };
    // A selected mark comes off by itself, as while selecting.
    if (action === 'delete') return engine.erasure(pickedMarks()) ? undefined : 'Delete';
    return LENGTH_KEYS[action];
  }

  const LENGTH_KEYS: Partial<Record<Action, LengthKey>> = {
    dot: 'Dot',
    tie: 'Tie',
    tuplet: 'Tuplet',
    enterRest: 'Rest',
    next: 'Next',
    previous: 'Previous',
  };

  /// What the status line says of an edit the engine threw back. The one it
  /// refuses on purpose has a message of ours, and is known by its words.
  function failed(error: unknown): string {
    const said = `${error}`;
    return said.includes('between bars of drums') ? m.status_switch_drums() : said;
  }

  /// Gives the lengths mode `action`, and says whether it took it.
  function toLengths(action: Action): boolean {
    const wanted = lengthKey(action);
    if (!engine || wanted === undefined) return false;
    let answer: string;
    try {
      answer = engine.lengthsAct(pickedIds, JSON.stringify(wanted));
    } catch (error) {
      status = failed(error);
      return true;
    }
    stepped(answer);
    return true;
  }

  const LENGTH_REFUSALS: Record<Extract<LengthRefusal, string>, () => string> = {
    NoRoom: m.status_lengths_no_room,
    NoRoomInTuplet: m.status_no_room_in_tuplet,
    NotATuplet: m.status_not_a_tuplet,
    NoTie: m.status_lengths_no_tie,
    LastNote: () => m.status_lengths_last({ key: keysFor('enter').join('+') }),
    NoPlace: m.status_refused,
  };

  /// Selects and shows what a key of the lengths mode did, or says why it did
  /// nothing.
  function stepped(answer: string) {
    const step: LengthStep = JSON.parse(answer);
    // The status stays: it may still say why the key before was refused.
    if (step === 'Ignored') return;
    if ('Refused' in step) {
      status =
        typeof step.Refused === 'object'
          ? m.status_bars_crossing({ number: step.Refused.Crosses.number })
          : LENGTH_REFUSALS[step.Refused]();
      return;
    }
    const { changed, select } = step.Done;
    // Before `settle`, which follows the selection.
    selectUnit(select);
    if (changed) settle(changed);
    else describe();
    followCaret(select[0]);
  }

  /// Starts the lengths mode, or starts it anew where it is on with no note or
  /// rest selected.
  function startLengths() {
    commit();
    if (!engine) return;
    const noted = chords.length > 0 || graces.length > 0 || holding.rests.length > 0;
    if (settingLengths && !heldBars && noted) return;
    const range = heldBars && JSON.stringify(heldBars.range);
    // Before entry is left, which is what says where playing began.
    if (!engine.lengthsStart(pickedIds, range, voice ?? undefined, index)) {
      status = m.status_lengths_none();
      return;
    }
    if (entering) mode(false);
    settingLengths = true;
    const current: number[] = JSON.parse(engine.lengthsCurrent());
    selectUnit(current);
    describe();
    followCaret(current[0]);
  }

  /// Switches between entering and selecting, either of which ends the lengths
  /// mode. Entering starts with nothing held, since a click is about to mean
  /// something else.
  function mode(enter: boolean) {
    settingLengths = false;
    if (enter) {
      // Only on switching on: asking again, with nothing held, would send the
      // caret back to the start of the page. Read before the selection is
      // cleared, since that says where to start.
      if (!entering) {
        engine?.keysStart(pickedIds, heldBars && JSON.stringify(heldBars.range), index);
      }
      entering = true;
      picks = [];
      announce();
    } else {
      engine?.keysReleased();
      entering = false;
      rests = false;
      gracing = false;
      describe();
    }
    readCaret();
  }

  function chooseValue(chosen: Enterable) {
    if (gracing) graceValue = chosen;
    else value = chosen;
    if (entering) announce();
  }

  /// A press on one of the palette's values.
  function paletteValue(chosen: Enterable) {
    if (valuesAreKeys) toLengths(`value:${chosen}`);
    else chooseValue(chosen);
  }

  function chooseEntryMode(chosen: EntryMode) {
    entryMode = chosen;
    if (entering) announce();
  }

  function chooseRests(chosen: boolean) {
    rests = chosen;
    if (chosen) gracing = false;
    if (entering) announce();
  }

  function chooseGracing(chosen: boolean) {
    gracing = chosen;
    if (chosen) rests = false;
    if (entering) announce();
  }

  function chooseVoice(chosen: number | null) {
    voice = chosen;
    readCaret();
    if (entering) announce();
  }

  /// What the status line says while entering.
  function announce() {
    // A waiting grace note is what the next note entered leads to, unless the
    // click is set to enter something else.
    if (!rests && !gracing && engine?.graceWaits(voice ?? undefined)) {
      status = m.status_grace_waiting();
      return;
    }
    const named = (rests ? restName : valueName)(shownValue);
    status = m.status_entering({
      value: gracing ? m.value_as_grace({ value: named }) : named,
      voice: voice ?? m.voice_auto(),
      mode: modeName(entryMode),
    });
  }

  function modeName(chosen: EntryMode): string {
    return chosen === 'Insert' ? m.entry_insert() : m.entry_overwrite();
  }

  function show(wanted: number) {
    if (!engine || wanted < 0 || wanted >= pages) return;
    const drawn = engine.draw(wanted);
    if (!drawn) return;
    index = wanted;
    page = JSON.parse(drawn);
  }

  /// What the engine says a source is, gathered with what named it.
  function held(source: Source, role: string): Picked {
    return {
      key: key(source) ?? `${source.id}.${source.nth}`,
      id: source.id,
      nth: source.nth,
      role,
      reading: readingOf(source.id),
    };
  }

  /// The pick of a block of bars, made from the staff line that was clicked, or
  /// nothing where the pages draw none of it.
  function heldBarsOf(source: Source, range: BarRange): Picked | undefined {
    const answer = engine?.bars_held(JSON.stringify(range));
    if (!answer) return undefined;
    return { ...held(source, 'StaffLine'), key: 'bars', bars: { range, ...JSON.parse(answer) } };
  }

  /// The pick a hit makes: on a staff line, the bar under the point, or
  /// nothing where the point names no bar.
  function heldAt(hit: Hit, x: number, y: number): Picked | undefined {
    if (hit.role !== 'StaffLine') return held(hit.source, hit.role);
    const answer = engine?.bar_at(index, x, y);
    if (!answer) return undefined;
    const { part, staff, measure }: Bar = JSON.parse(answer);
    const at = { part, staff, measure };
    return heldBarsOf(hit.source, { from: at, to: at, stack: false });
  }

  function readingOf(id: number): Reading | null {
    const what = engine?.read(id);
    return what ? JSON.parse(what) : null;
  }

  // A click goes to the engine rather than to whatever the DOM has on top: a
  // slur drawn over a note would otherwise answer for the note. The boxes the
  // engine keeps are ink, so the padding is added here, where the zoom is
  // known: three screen pixels, whatever the page is drawn at.
  function pickAt(x: number, y: number, additive: boolean, alternate: boolean) {
    if (!engine) return;
    if (entering) {
      // Before the others: with the Grace button on, Shift makes a grace chord
      // and the other entry mode says nothing.
      if (gracing) graceAt(x, y, additive);
      else if (additive) addToChord(x, y);
      else place(x, y, value, alternate);
      return;
    }
    engine.lengthsTouched();
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) {
      // A miss with shift down is a miss, not a reason to drop what is held.
      if (!additive) picks = [];
      followSelection();
      status = m.status_nothing();
      return;
    }
    const hit: Hit = JSON.parse(answer);
    const found = heldAt(hit, x, y);
    if (!found) {
      if (!additive) picks = [];
      followSelection();
      status = m.status_nothing();
      return;
    }
    const extended =
      additive && found.bars && heldBars
        ? heldBarsOf(hit.source, { ...heldBars.range, to: found.bars.range.to })
        : undefined;
    // Bars and notes are not held together: what a command would act on twice,
    // or not at all, could not be told from the page.
    if (!additive || found.bars || heldBars) {
      picks = [extended ?? found];
    } else if (selected.has(found.key)) {
      picks = picks.filter((pick) => pick.key !== found.key);
    } else {
      picks = [...picks, found];
    }
    describe();
  }

  /// Whether a press landed on a note's own drawing or an end of a line, which
  /// is what turns the gesture into a drag candidate rather than a marquee —
  /// the hit test uses the same slack a pick does, and asks in both modes,
  /// since what is under the pointer means the same thing to entry as to
  /// selecting. A mark written on the note (a fingering, an articulation) is no
  /// candidate: marks must not move notes.
  function ongrab(x: number, y: number): boolean {
    if (!engine) return false;
    grabbedHit = null;
    endDrag = null;
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) return false;
    const hit: Hit = JSON.parse(answer);
    const reading = readingOf(hit.source.id);
    // A gathered rest does not move, which only the engine knows.
    const rest = JSON.stringify([hit.source.id]);
    const movable =
      (reading && isNote(reading)) ||
      (hit.role === 'Rest' && (engine.restMoving(rest, 1) ?? engine.restMoving(rest, -1)) !== undefined);
    if (movable && !engine.attached(hit.source.nth)) {
      grabbedHit = hit;
      return true;
    }
    const grip = engine.lineGrip(index, x, y, 3 / zoom);
    if (grip === undefined) return false;
    endDrag = { grip, page: index, moved: false, stop: null };
    return true;
  }

  /// Drives the drag preview; no engine edit happens here. The first call
  /// after `SLIP` decides what moves — the selected notes if the pressed one
  /// was among them, likewise the selected rests for a rest, otherwise just
  /// what was pressed, replacing the selection the way a plain click would —
  /// and every call after just
  /// updates the step offset the preview is drawn at. An end of a line moves
  /// no ink: only where it would stop is shown.
  function ondrag(steps: number, x: number, y: number) {
    if (endDrag) {
      // Before the drag counts as under way, since this edit would end it.
      if (!endDrag.moved) leaveField();
      const answer =
        endDrag.page === index ? engine?.lineStop(endDrag.grip, index, x, y) : undefined;
      endDrag.moved = true;
      endDrag.stop = answer ? (JSON.parse(answer) as LineStop).drawn : null;
      return;
    }
    if (dragged.length === 0) {
      if (grabbedHit === null) return;
      leaveField();
      const id = grabbedHit.source.id;
      const alike = grabbedHit.role === 'Rest' ? holding.rests : notes;
      if (alike.includes(id)) {
        dragged = [...alike];
      } else {
        picks = [held(grabbedHit.source, grabbedHit.role)];
        dragged = [id];
        if (settingLengths) describe();
      }
    }
    dragSteps = steps;
  }

  /// Ends a drag: an actual move if the pointer travelled anywhere
  /// pitch-wise, one batch so one undo restores it; the preview clears
  /// either way.
  function ondrop(steps: number, x: number, y: number) {
    if (endDrag) {
      dropEnd(endDrag, x, y);
      return;
    }
    const ids = dragged;
    const rests = grabbedHit?.role === 'Rest';
    dragged = [];
    dragSteps = 0;
    grabbedHit = null;
    if (steps === 0) return;
    if (rests) carryOut(engine?.restMoving(JSON.stringify(ids), steps));
    else move(steps, ids);
  }

  /// The release of an end at a point: one batch, after which the line is
  /// selected. Nothing is sent where the end would stay where it was.
  function dropEnd(end: NonNullable<typeof endDrag>, x: number, y: number) {
    endDrag = null;
    if (!engine || end.page !== index) return;
    const stop = engine.lineStop(end.grip, index, x, y);
    const answer = stop && engine.lineMove(end.grip, stop);
    if (!answer) return;
    const { commands, line }: LineMove = JSON.parse(answer);
    if (!edit(commands)) return;
    // A pick needs the role of its ink, which only the pages know. The part of
    // a hairpin after a system break goes by another name, so the page shown
    // may not have it.
    for (const at of [index, ...Array(pages).keys()]) {
      const inks: Hit[] = JSON.parse(engine.within(at, -1e9, -1e9, 1e9, 1e9));
      const ink = inks.find(({ source }) => source.id === line.id && source.nth === line.nth);
      if (ink) {
        picks = [held(ink.source, ink.role)];
        describe();
        return;
      }
    }
  }

  /// Cancels a drag in progress without touching the engine: called by
  /// `PageView`'s own abort paths, and by Escape, which a drag hears too.
  function abortDrag() {
    endDrag = null;
    dragged = [];
    dragSteps = 0;
    grabbedHit = null;
  }

  /// A double-click, after the clicks it is made of: on a staff line, selects
  /// the bar on every staff; on text, opens it for typing.
  function doubleAt(x: number, y: number) {
    const answer = entering ? null : engine?.hit(index, x, y, 3 / zoom);
    const hit: Hit | null = answer ? JSON.parse(answer) : null;
    const stacked =
      hit?.role === 'StaffLine' && heldBars
        ? heldBarsOf(hit.source, { ...heldBars.range, stack: true })
        : undefined;
    if (!stacked) {
      openAt(x, y);
      return;
    }
    picks = [stacked];
    describe();
  }

  /// Opens the text at a point for typing.
  ///
  /// The engine says whether there is text there at all and what it says: a
  /// measure number and a dynamic are drawn from something other than plain
  /// letters, and a source alone cannot tell a chord's lyric from its words.
  function openAt(x: number, y: number) {
    if (!engine || entering) return;
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) return;
    const hit: Hit = JSON.parse(answer);
    const place = placeAt(hit);
    if (place) {
      typeAlong(place);
      return;
    }
    const text = engine.wording(hit.source.id, hit.source.nth, hit.role);
    if (text === undefined) {
      // No words to type over: a metronome mark is drawn from a value and a
      // rate, a dynamic partly in the music font.
      if (picks[0]?.key !== key(hit.source)) return;
      if (placeMarks?.metronome) openTempo();
      else if (placeMarks?.dynamic) openText();
      return;
    }

    // Measured off the ink itself rather than worked out again, so the editor
    // sits exactly where the letters were and in the same face.
    const found = key(hit.source);
    const drawn = [...document.querySelectorAll<SVGTextElement>(`[data-source="${found}"]`)];
    // A lyric draws its hyphen under the same source, so the one to stand over
    // is the one that says what the engine says.
    const over = drawn.find((element) => element.textContent === text) ?? drawn[0];
    if (!over) return;
    const svg = over.ownerSVGElement;
    if (!svg) return;
    const sheet = svg.getBoundingClientRect();
    const box = over.getBoundingClientRect();
    const style = getComputedStyle(over);

    // The page is drawn in staff spaces and the viewBox scales them, so a size
    // written on the ink is in page units and the editor wants screen pixels.
    const scale = sheet.width / (svg.viewBox.baseVal.width || 1);
    const size = parseFloat(over.getAttribute('font-size') ?? '0') * scale;
    // A title is centred on its own middle, so the field is anchored there too
    // and grows either way rather than off to the right.
    const anchor = style.textAnchor;
    const along = anchor === 'middle' ? 0.5 : anchor === 'end' ? 1 : 0;

    typing = {
      id: hit.source.id,
      nth: hit.source.nth,
      role: hit.role,
      key: found ?? '',
      text,
      left: box.left - sheet.left + box.width * along,
      // Centred on the ink rather than lifted by the em: an input is never
      // shorter than its font's own line, whatever line height it is given,
      // and that line is the box the ink was measured as.
      top: box.top - sheet.top + box.height / 2,
      shift: `translate(${-100 * along}%, -50%)`,
      font: `${style.fontStyle} ${style.fontWeight} ${size}px ${style.fontFamily}`,
      align: anchor === 'middle' ? 'center' : anchor === 'end' ? 'right' : 'left',
    };
    picks = [];
    followSelection();
    status = m.status_typing({ role: roleName(hit.role) });
    // Focused once the field exists, and selected whole: a double-click on a
    // title means replacing it more often than adding to it. After `tick`
    // rather than a frame, since a tab nobody is looking at paints none.
    tick().then(() => {
      const field = document.querySelector<HTMLInputElement>('input.typing');
      field?.focus();
      field?.select();
    });
  }

  /// Settles the selection for a right-click before the context menu's own
  /// items are worked out from it. A hit already held is left as it is —
  /// a menu over a multi-selection should act on all of it — and a miss
  /// leaves the selection alone too, since there is nothing there to pick.
  /// Runs from `PageView`'s own `contextmenu` handler, which fires before
  /// the `ContextMenu.Trigger` wrapped around it opens the menu.
  function contextAt(x: number, y: number) {
    if (!engine) return;
    engine.lengthsTouched();
    contextPoint = { x, y };
    const answer = engine.hit(index, x, y, 3 / zoom);
    if (!answer) {
      contextTextHit = false;
      return;
    }
    const hit: Hit = JSON.parse(answer);
    // The same check `openAt` makes, and the same guard: a click that would
    // place a note is not a click that would open one for typing.
    contextTextHit =
      !entering &&
      (placeAt(hit) !== null || engine.wording(hit.source.id, hit.source.nth, hit.role) !== undefined);
    const found = heldAt(hit, x, y);
    if (found && !holds(found, hit)) {
      picks = [found];
      if (entering) announce();
      else describe();
    }
  }

  /// Whether what a right-click found is part of the selection: for selected
  /// bars, their staff lines and the notes and rests in them.
  function holds(found: Picked, hit: Hit): boolean {
    if (!heldBars) return selected.has(found.key);
    if (found.bars) {
      const { part, staff, measure } = found.bars.range.to;
      return pickedBars.some(
        (bar) => bar.part === part && bar.staff === staff && bar.measure === measure,
      );
    }
    return (
      !engine?.attached(hit.source.nth) &&
      [notes, chords, graces, holding.rests, holding.curves].some((each) =>
        each.includes(found.id),
      )
    );
  }

  /// Ends typing, putting in what was typed, or nothing where it is unchanged.
  /// The field is taken down first, so that nothing ends it twice.
  function commit() {
    if (along) {
      typeOn('End');
      // Refused text has nowhere to go once the field is left.
      if (along) {
        abandon();
        status = m.status_not_chord();
      }
      return;
    }
    const at = typing;
    typing = null;
    if (!engine || !at) return;
    const answer = engine.rewording(at.id, at.nth, at.role, at.text);
    if (!answer) return;
    const commands = JSON.parse(answer);
    // Nothing to set: the text is what was there.
    if (commands.length === 0) {
      describe();
      return;
    }
    edit(commands);
    // Emptying a credit or a name takes it off the page, so what was selected
    // may no longer be drawn. Nothing is held afterwards either way: the
    // gesture was about the text, not about the ink.
    picks = [];
    followSelection();
    status = at.text === '' ? m.status_cleared() : m.status_retyped({ text: at.text });
  }

  /// A shortcut of the window pressed in a field: typing ends first, as it
  /// does before the menu row, where the browser would otherwise act itself.
  function accelerator(event: KeyboardEvent): boolean {
    const action = actionFor(event);
    if (action !== 'save' && action !== 'print' && action !== 'fileInfo') return false;
    event.preventDefault();
    commit();
    if (action === 'save') save();
    else if (action === 'print') void print();
    else openInfo();
    return true;
  }

  /// A key inside the editor of a title or another text.
  function typing_key(event: KeyboardEvent) {
    // The input method's: Enter accepts a candidate with a keydown like any
    // other, which Safari sends after the composition has ended, and
    // committing on it would end the edit half way through a word.
    if (event.isComposing || event.keyCode === 229) return;
    if (accelerator(event)) return;
    if (event.key === 'Escape') {
      event.preventDefault();
      typing = null;
      describe();
      return;
    }
    if (event.key === 'Enter') {
      event.preventDefault();
      commit();
    }
  }

  /// Where a hit on a syllable or a chord name opens the field.
  function placeAt(hit: Hit): TypePlace | null {
    const answer = engine?.typeAt(JSON.stringify(hit.source), hit.role);
    return answer ? JSON.parse(answer) : null;
  }

  /// Where the page menu's Lyrics would start, or nothing where it is not
  /// offered.
  const lyricsStart: TypePlace | null = $derived.by(() => {
    const answer = engine?.typeStart(sources(), 'Lyrics');
    return answer ? JSON.parse(answer) : null;
  });

  /// The same, for Chord Names.
  const chordNamesStart: TypePlace | null = $derived.by(() => {
    const answer = engine?.typeStart(sources(), 'ChordNames');
    return answer ? JSON.parse(answer) : null;
  });

  /// Stands the field of typing `run` at `at`, with `text` in it, or what is
  /// written there, selected whole. Whether `at` is drawn. The element's own
  /// text is the caller's to set.
  function stand(run: number, at: TypePlace, text: string | null): boolean {
    const answer = engine?.typeSpot(JSON.stringify(at));
    if (!answer) return false;
    const spot: TypeSpot = JSON.parse(answer);
    const given = text ?? spot.text;
    along = { run, at, spot, text: given, was: given, given, whole: text === null, opened: given, undone: null };
    follow(spot.page);
    return true;
  }

  /// Writes the field's text, with the cursor at its end or all of it selected.
  function put(text: string, whole: boolean) {
    if (!field) return;
    field.value = text;
    field.setSelectionRange(whole ? 0 : text.length, text.length);
  }

  /// Turns to the field's page and scrolls the field into view.
  function follow(wanted: number) {
    if (wanted !== index) show(wanted);
    tick().then(() => field?.scrollIntoView({ block: 'nearest', inline: 'nearest' }));
  }

  /// Opens the field that goes along the notes at `at`.
  function typeAlong(at: TypePlace) {
    if (!stand(++runs, at, null) || !along) return;
    // While entering, the selection is not typing's to change.
    if (!entering) picks = [];
    describe();
    flushSync();
    field?.focus({ preventScroll: true });
    put(along.text, true);
  }

  /// Gives the engine what the field along the notes holds and how it is left,
  /// applies what it answers and puts the field where it says.
  function typeOn(leave: Leave) {
    if (!engine || !along || !field) return;
    const { run, at, was, spot } = along;
    const text = field.value;
    const before = leave === 'Join' ? along.opened : was;
    const answer: TypedAnswer = JSON.parse(engine.typed(JSON.stringify(at), before, text, leave));
    // Refused, the text stays in the field.
    if ('Err' in answer) {
      along.was = text;
      status = m.status_not_chord();
      return;
    }
    const { commands, to, text: given, left_over } = answer.Ok;
    // An empty batch would still be a step to undo.
    if (commands.length > 0 && !remark(JSON.stringify(commands))) {
      along = null;
      return;
    }
    if (!to) {
      endTyping(spot.owner);
      return;
    }
    // Left where it was, the field keeps its cursor and its own Undo.
    if (along && JSON.stringify(to) === JSON.stringify(at) && given === text) {
      along.was = text;
      // A changed text is no longer the one that was refused.
      if (leave === 'Stay') describe();
    } else if (stand(run, to, given) && along) {
      if (leave !== 'Join' && given !== null) along.opened = '';
      if (left_over !== null) along.whole = false;
      put(along.text, along.whole);
      describe();
      if (left_over) status = m.status_left_over({ count: left_over });
      // Past a piece that is no chord name the field stays at it, holding the
      // text from it on, which the engine would refuse as it stands.
      if (
        'ChordName' in to &&
        given !== null &&
        'Err' in JSON.parse(engine.typed(JSON.stringify(to), given, given, 'End'))
      ) {
        status = m.status_not_chord();
      }
    } else {
      endTyping(spot.owner);
    }
  }

  /// Closes the field along the notes and selects `owner`, the note it was at,
  /// unless a click elsewhere has picked something or notes are being entered.
  function endTyping(owner: number) {
    along = null;
    if (!entering && picks.length === 0) pickNotes([owner]);
    if (entering) announce();
    else describe();
  }

  /// Gives up what is in the field along the notes. What was left before stays.
  function abandon() {
    if (along) endTyping(along.spot.owner);
  }

  /// Ends typing along the notes for a click, as leaving the field would.
  function leaveField() {
    if (!along) return;
    // Which ends a composition first, where one is under way.
    field?.blur();
    commit();
  }

  function alongBlurred(event: FocusEvent) {
    // A window that loses the focus leaves the field the active element, so
    // that typing is still there on return, with a text copied elsewhere say.
    if (event.target !== field || document.activeElement === field) return;
    commit();
  }

  /// The character a press puts inside a syllable, where typing the key alone
  /// would cut the text there.
  function insideSyllable(event: KeyboardEvent): string | null {
    if (event.shiftKey || event.metaKey) return null;
    // Option+Space on a Mac, Alt+Space or Ctrl+Space elsewhere.
    if (event.code === 'Space') return event.altKey !== event.ctrlKey ? '\u00a0' : null;
    // Ctrl with Alt is AltGr, which types characters of its own.
    if (!event.altKey || event.ctrlKey) return null;
    // Layouts have "-" on different keys, so the text tells which was pressed.
    const dash =
      event.key.length === 1
        ? event.key === '-' || event.key === '\u2013'
        : event.code === 'Minus';
    return dash ? '\u2013' : null;
  }

  function alongKey(event: KeyboardEvent) {
    // The input method's, as in `typing_key`. One that passes Tab on would
    // take the focus off the field in the middle of a word.
    if (event.isComposing || event.keyCode === 229) {
      if (event.key === 'Tab') event.preventDefault();
      return;
    }
    if (!field) return;
    if (accelerator(event)) return;
    const action = actionFor(event);
    if (action === 'undo' || action === 'redo') {
      event.preventDefault();
      fieldHistory(action === 'undo');
      return;
    }
    const inside = insideSyllable(event);
    if (inside) {
      event.preventDefault();
      // Through the field, so that it is typed as any text is. A chord name
      // has nothing to keep together.
      if (along && 'Syllable' in along.at) document.execCommand('insertText', false, inside);
      return;
    }
    if (event.key === 'Escape') {
      event.preventDefault();
      abandon();
      return;
    }
    const bare = !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
    const shifted = event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
    const cursor = field.selectionStart === field.selectionEnd ? field.selectionStart : null;
    let leave: Leave | null = null;
    if (event.key === 'Enter') leave = 'End';
    else if (event.key === 'Tab' && bare) leave = 'NextBar';
    else if (event.key === 'Tab' && shifted) leave = 'PreviousBar';
    else if (event.code === 'Space' && shifted) leave = 'Previous';
    else if (!bare) return;
    else if (event.key === 'ArrowDown') leave = 'VerseDown';
    else if (event.key === 'ArrowUp') leave = 'VerseUp';
    else if (event.key === 'ArrowLeft' && cursor === 0) leave = 'Previous';
    else if (event.key === 'ArrowRight' && cursor === field.value.length) leave = 'Next';
    // Held down to delete, it stops at the start rather than go on into the
    // notes before.
    else if (event.key === 'Backspace' && !event.repeat && cursor === 0) leave = 'Join';
    if (!leave) return;
    event.preventDefault();
    typeOn(leave);
  }

  /// The field's own Undo and Redo. The browser keeps its history when the
  /// text is replaced, and would put another note's text back into this one.
  function fieldHistory(undo: boolean) {
    if (!along || !field) return;
    const text = undo ? (field.value === along.given ? null : along.given) : along.undone;
    if (text === null) return;
    along.undone = undo ? field.value : null;
    along.text = along.was = text;
    put(text, undo && along.whole);
    describe();
  }

  /// The browser's Undo and Redo asked for other than by their keys.
  function alongHistory(event: InputEvent) {
    if (event.inputType !== 'historyUndo' && event.inputType !== 'historyRedo') return;
    event.preventDefault();
    fieldHistory(event.inputType === 'historyUndo');
  }

  /// Cuts and applies what the field holds, unless it has been seen: after a
  /// composition, browsers differ in which of `input` and `compositionend`
  /// comes last.
  function alongChanged() {
    if (along && field && field.value !== along.was) typeOn('Stay');
  }

  function alongInput(event: Event) {
    if (!along || !field) return;
    along.text = field.value;
    along.undone = null;
    if (!(event as InputEvent).isComposing) alongChanged();
  }

  function alongPaste(event: ClipboardEvent) {
    event.preventDefault();
    if (!field) return;
    const pasted = event.clipboardData?.getData('text/plain') ?? '';
    const replacesAll = field.selectionStart === 0 && field.selectionEnd === field.value.length;
    const paste = along && 'ChordName' in along.at ? chordNamePaste : lyricPaste;
    const text = paste(pasted, replacesAll);
    if (text) document.execCommand('insertText', false, text);
  }

  /// A press on the page leaves the field the focus, so that what is under it
  /// is found before the last syllable moves the notes. Other buttons take the
  /// focus as usual.
  function pressed(event: PointerEvent) {
    if (along && event.button === 0 && event.target instanceof SVGElement) event.preventDefault();
  }

  /// A click on the page, which ends typing along the notes.
  function clickedAt(x: number, y: number, additive: boolean, alternate: boolean) {
    // Before the click enters anything, since an overwrite can take away the
    // note being typed on.
    if (entering) leaveField();
    pickAt(x, y, additive, alternate);
    leaveField();
  }

  /// A sweep over the page, which ends typing as a click does.
  function swept(box: Box, additive: boolean) {
    sweepIn(box, additive);
    leaveField();
  }

  /// What measures the field's text.
  const ruler = document.createElement('canvas').getContext('2d')!;

  /// Where the field along the notes stands on the sheet, in screen pixels: as
  /// tall as its font's line, with its baseline where the ink's is, and as wide
  /// as its text, growing from the ink's anchor.
  const fieldBox = $derived.by(() => {
    if (!along) return null;
    const { spot, text } = along;
    const size = (spot.size / capHeight) * zoom;
    const font = `${size}px ${spot.family ? `"${spot.family}", ${family}` : family}`;
    ruler.font = font;
    const metrics = ruler.measureText(text);
    // Room left after the last letter for the cursor to stand in.
    const width = Math.max(metrics.width, size * 2) + 2;
    const anchor = spot.align === 'Start' ? 0 : spot.align === 'End' ? 1 : 0.5;
    return {
      font,
      width,
      height: metrics.fontBoundingBoxAscent + metrics.fontBoundingBoxDescent,
      left: spot.x * zoom - width * anchor,
      top: spot.baseline * zoom - metrics.fontBoundingBoxAscent,
      align: spot.align === 'Start' ? 'left' : spot.align === 'End' ? 'right' : 'center',
    };
  });

  /// What a sweep gathered.
  ///
  /// Every piece of ink the box holds whole is asked about, so a box over two
  /// chords answers their notes and the chords alike. That is what makes an
  /// accidental and a stem both reachable from the one gesture.
  function sweepIn(box: Box, additive: boolean) {
    if (!engine || entering) return;
    engine.lengthsTouched();
    const gathered: Hit[] = JSON.parse(
      engine.within(index, box.left, box.top, box.right, box.bottom),
    );
    const gathering = additive && !heldBars ? [...picks] : [];
    const seen = new Set(gathering.map((pick) => pick.key));
    for (const hit of gathered) {
      const found = held(hit.source, hit.role);
      if (seen.has(found.key)) continue;
      seen.add(found.key);
      gathering.push(found);
    }
    picks = gathering;
    describe();
  }

  // A hover is a call for every pointer move, so it is held to one a frame.
  // Nothing is drawn again either way: the colour is a class on ink already
  // there.
  let pending = 0;
  function hoverAt(x: number, y: number) {
    if (!engine || pending) return;
    pending = requestAnimationFrame(() => {
      pending = 0;
      const answer = x < 0 ? null : engine?.hit(index, x, y, 3 / zoom);
      const hit: Hit | null = answer ? JSON.parse(answer) : null;
      // Only over a line, to spare every other frame a second hit test.
      overEnd =
        !!hit &&
        ['Hairpin', 'Slur', 'OctaveLine', 'TrillLine', 'Pedal'].includes(hit.role) &&
        engine?.lineGrip(index, x, y, 3 / zoom) !== undefined;
      // On a staff line the bar under the pointer, not the staff, whose lines
      // run the width of every system; none while entering, where a click
      // there enters a note.
      if (hit?.role === 'StaffLine') {
        hovered = undefined;
        const bar = entering ? undefined : engine?.bar_at(index, x, y);
        hoveredBar = bar ? JSON.parse(bar) : undefined;
      } else {
        hovered = hit ? key(hit.source) : undefined;
        hoveredBar = undefined;
      }
    });
  }

  /// What the status line says about the selection.
  function describe() {
    followSelection();
    if (along) {
      status =
        'Syllable' in along.at
          ? m.status_verse({ number: along.at.Syllable.verse })
          : m.status_typing({ role: roleName('ChordSymbol') });
      return;
    }
    const lengths = lengthStatus();
    if (lengths !== undefined) {
      status = lengths;
      return;
    }
    if (picks.length === 0) {
      status = m.status_nothing();
      return;
    }
    if (picks.length > 1) {
      status = m.status_selected({ count: picks.length });
      return;
    }
    const only = picks[0];
    if (only.bars) {
      const { first, last } = only.bars;
      status = first === last ? m.status_bar({ number: first }) : m.status_bars({ first, last });
      return;
    }
    // A grace note's head is drawn as any other, but is not read as one; its
    // slur is part of it, not a slur of the score.
    const graceHead =
      (only.role === 'Notehead' || only.role === 'Slur') &&
      only.reading &&
      isNote(only.reading) &&
      only.reading.Note.grace !== null;
    const role = roleName(graceHead ? 'GraceNote' : only.role);
    if (!only.reading) {
      status = role;
      return;
    }
    let what: string;
    if (isNote(only.reading)) {
      what = spelled(only.reading.Note.placement);
    } else if (isGrace(only.reading)) {
      const grace = only.reading.Grace;
      const named = valueName(grace.value);
      what = grace.slash
        ? m.describe_grace_slashed({ value: named })
        : m.describe_grace({ value: named });
    } else {
      what = m.describe_chord({
        duration: durationName(only.reading.Chord.duration),
        stem: stemName(only.reading.Chord.stem),
      });
    }
    status = m.describe_pick({ role, what });
  }

  /// The mode one click enters in: the chosen one, or with `alternate` the
  /// other.
  function clickMode(alternate: boolean): EntryMode {
    const other: EntryMode = entryMode === 'Insert' ? 'Overwrite' : 'Insert';
    return alternate ? other : entryMode;
  }

  /// Where the mouse rests over the page, and how many edits there have been,
  /// either of which changes what a click there would enter.
  let resting: Rest | null = $state.raw(null);
  let edits = $state(0);

  /// The ink of what a click where the mouse rests would enter, drawn faint.
  const preview = $derived.by((): DrawItem[] => {
    if (!engine || !entering || !resting || along || typing) return [];
    // The engine is asked again after anything that may have changed its
    // answer: an edit, another page or view, and a note that starts or stops
    // waiting to be a grace note, which the status line tells.
    void [page, edits, status];
    return JSON.parse(
      engine.preview(
        index,
        resting.x,
        resting.y,
        shownValue,
        voice ?? undefined,
        clickMode(resting.alt),
        rests,
        gracing,
        resting.shift,
      ),
    );
  });

  /// Puts a note or rest where the click fell.
  ///
  /// Nothing is picked: in this mode the click is about where the point is
  /// rather than about what is drawn there, which is the other half of what a
  /// click means and the reason the engine answers both separately.
  ///
  /// `alternate` uses the other entry mode for this click only.
  function place(x: number, y: number, value: Enterable, alternate: boolean) {
    if (!engine) return;
    // Where it lands and what putting it there takes are the engine's, not
    // this end's: entering into silence rewrites the rests around the note,
    // which is several commands and one thing the user did.
    const used = clickMode(alternate);
    const going = engine.placing(index, x, y, value, voice ?? undefined, used, rests);
    if (!going) {
      status = engine.spot(index, x, y) ? m.status_refused() : m.status_nothing();
      return;
    }
    const at: Entry = JSON.parse(going);
    const changed = edit(at.commands);
    if (!changed) return;
    engine.keysEntered(JSON.stringify(at.entered));
    readCaret();
    // `changed.added` would also name the music an insert moved on, so the
    // entry's own list is used.
    pickNotes(at.entered);
    status = m.status_entered({
      value: (rests ? restName : valueName)(value),
      onset: fraction(at.onset),
      mode: modeName(used),
    });
  }

  /// Puts a grace note before the note at or right of a point, or with `join`
  /// adds its note to the grace nearest there.
  function graceAt(x: number, y: number, join: boolean) {
    if (!engine) return;
    const planned: Gracing = JSON.parse(
      engine.gracing(index, x, y, shownValue, voice ?? undefined, join),
    );
    if ('Err' in planned) {
      // A click off every staff is refused as having no place; it says what
      // any entry click there does.
      if (!engine.spot(index, x, y)) status = m.status_nothing();
      else status = planned.Err === 'NoNote' ? m.status_grace_no_note() : m.status_refused();
      return;
    }
    const at = planned.Ok;
    if (!edit(at.commands)) return;
    engine.keysEntered(JSON.stringify(at.entered));
    readCaret();
    pickNotes(at.entered);
    describe();
  }

  /// Adds the note at a point to the chord nearest it.
  function addToChord(x: number, y: number) {
    if (!engine) return;
    const going = engine.chording(index, x, y, voice ?? undefined);
    if (!going) {
      status = engine.spot(index, x, y) ? m.status_refused() : m.status_nothing();
      return;
    }
    const at: Entry = JSON.parse(going);
    if (!edit(at.commands)) return;
    engine.keysEntered(JSON.stringify(at.entered));
    readCaret();
    pickNotes(at.entered);
    // The value chosen says nothing about a note that takes the chord's.
    describe();
  }

  /// Selects the notes and rests just entered: they are what the next gesture
  /// is about, so a run of notes can be stepped or respelled without clicking
  /// each one again. Every piece of a note's ink carries the note itself, and a
  /// notehead is the first of them.
  function pickNotes(entered: number[]) {
    picks = entered.flatMap((id): Picked[] => {
      const reading = readingOf(id);
      if (reading && isNote(reading)) {
        return [{ key: `${id}.0`, id, nth: 0, role: 'Notehead', reading }];
      }
      // A chord's own id and its rest's answer no reading a note does; the
      // rest's is the only one of those worth picking up again.
      if (!reading) {
        return [{ key: `${id}.0`, id, nth: 0, role: 'Rest', reading: null }];
      }
      return [];
    });
  }

  /// Sends a batch and draws again only what it says differs.
  ///
  /// A gesture over a selection is one batch, so one undo puts all of it back.
  ///
  /// `select` replaces the range of the held bars, or drops them for `null`,
  /// before `settle` reads the old range against the changed score.
  function edit(commands: Command[], select?: BarRange | null): Changed | null {
    if (!engine || commands.length === 0) return null;
    try {
      const changed: Changed = JSON.parse(engine.apply(JSON.stringify(commands)));
      settle(changed, select);
      return changed;
    } catch (error) {
      status = failed(error);
      return null;
    }
  }

  function settle(changed: Changed, select?: BarRange | null) {
    edits += 1;
    // An edit under a drag can change which ink the grip names.
    if (endDrag?.moved) endDrag = null;
    // A re-engraving can reorder the text fonts, and a part can be renamed
    // through its header or by an undo, so both lists are read again.
    if (engine) {
      fonts = JSON.parse(engine.fonts());
      partViews = JSON.parse(engine.partViews());
      partRows = JSON.parse(engine.partRows());
      // The part shown can be gone, which leaves the score shown.
      view = JSON.parse(engine.view());
    }
    // Both modes hold their places by where the parts stood, so they end before
    // anything is asked of them.
    if (changed.parts) {
      settingLengths = false;
      entering = false;
      rests = false;
      gracing = false;
      engine?.keysReleased();
      engine?.lengthsReleased();
      hovered = undefined;
    }
    pages = changed.pages;
    // Its box is where the bar stood before the edit; the next move of the
    // pointer finds what is under it now.
    hoveredBar = undefined;
    const past = index >= pages;
    if (past) {
      index = pages - 1;
    }
    // Parts that trade places can draw the same ink under other ids.
    if (past || changed.parts || changed.redraw.includes(index)) {
      show(index);
    }
    engine?.keysRefresh(index);
    readCaret();
    undoable = engine?.canUndo() ?? false;
    redoable = engine?.canRedo() ?? false;
    // The numbers and ids of the bars are read below, once the range is the
    // new one.
    if (select !== undefined && heldBars) {
      picks = select ? [{ ...picks[0], bars: { ...heldBars, range: select } }] : [];
    }
    // What is still there stays picked, `history` having dropped what an undo
    // removed, but may now read as something else, and an undone step has to
    // say so.
    picks = picks.flatMap((pick) => {
      if (!pick.bars) {
        // A part that went took what was written in it.
        if (changed.parts && engine?.locate(pick.id) === undefined) return [];
        return [{ ...pick, reading: readingOf(pick.id) }];
      }
      let range = pick.bars.range;
      // Only where the parts changed: a command on bars names its own staves,
      // which may be more than were held.
      if (changed.parts) {
        const moved = engine?.rangeOn(JSON.stringify(range), JSON.stringify(pick.bars.staves));
        if (!moved) return [];
        range = JSON.parse(moved);
      }
      // An undo can take away the bars an entry appended.
      const answer = engine?.bars_held(JSON.stringify(range));
      return answer ? [{ ...pick, bars: { ...pick.bars, range, ...JSON.parse(answer) } }] : [];
    });
    // The edit may have moved what the field along the notes stands on.
    if (along) {
      const answer = engine?.typeSpot(JSON.stringify(along.at));
      if (answer) {
        along.spot = JSON.parse(answer);
        follow(along.spot.page);
      } else {
        along = null;
      }
    }
    describe();
    if (engine && engine.revision() !== savedRevision) autosave?.edited();
  }

  /// Removes what is selected — notes, chords and rests in any mix — as one
  /// batch, so one undo restores all of it. Leaves the score untouched where
  /// the engine answers nothing: a selection that resolves to no change is
  /// left exactly as it was, the same as any other no-op gesture.
  ///
  /// A selection of marks alone takes them off and selects what they were
  /// written on, so that a second Delete removes that; one the engine cannot
  /// take off does nothing and stays selected. A tie, a slur or a line leaves
  /// nothing selected.
  ///
  /// Otherwise the selection is cleared afterwards rather than moved onto
  /// whatever the batch put back in its place. `settle`, called through `edit`, does get
  /// the refill rests among `Changed.added` — it just never selects from
  /// them, unlike `place`, which is what keeps entry free to choose what it
  /// selects next.
  function erase() {
    if (toLengths('delete')) return;
    if (!engine || picks.length === 0) return;
    // The bars stay selected, as places rather than what filled them.
    if (heldBars) {
      carryOut(engine.deletion(pickedIds));
      return;
    }
    const marks = engine.erasure(pickedMarks());
    if (marks) {
      const erasure: Erasure = JSON.parse(marks);
      if (!edit(erasure.commands)) return;
      // An owner is a note or a rest.
      picks = erasure.owners.map((id): Picked => {
        const reading = readingOf(id);
        return reading
          ? { key: `${id}.0`, id, nth: 0, role: 'Notehead', reading }
          : { key: `${id}.0`, id, nth: 0, role: 'Rest', reading: null };
      });
      if (entering) announce();
      else describe();
      return;
    }
    const answer = engine.deletion(pickedIds);
    if (!answer) return;
    edit(JSON.parse(answer));
    picks = [];
    if (entering) announce();
    else describe();
  }

  /// The picks as `erasure` reads them, which tells a mark from what it is
  /// written on.
  function pickedMarks(): string {
    return JSON.stringify(picks.map((pick) => [{ id: pick.id, nth: pick.nth }, pick.role]));
  }

  /// Puts empty bars beside the held ones, or takes them out of the score,
  /// where Delete only empties them. The engine answers a refusal as data.
  function editBars(what: 'before' | 'after' | 'remove') {
    if (!engine || !heldBars || entering) return;
    const range = JSON.stringify(heldBars.range);
    barsDone(
      JSON.parse(
        what === 'remove' ? engine.remove_bars(range) : engine.insert_bars(range, what === 'after'),
      ),
    );
  }

  /// Whether the change was not refused.
  function changeBars(change: BarChange): boolean {
    if (!engine || !heldBars || entering) return false;
    const range = JSON.stringify(heldBars.range);
    const answer: BarAnswer = JSON.parse(engine.change_bars(range, JSON.stringify(change)));
    barsDone(answer);
    return 'Ok' in answer;
  }

  /// A command of the Layout submenu or its keys, which can take the held bars
  /// off the page or out of the window.
  function layOut(change: BarChange) {
    if (changeBars(change)) showHeld();
  }

  /// Turns to the held bars where the page shown has none of them, and scrolls
  /// to the first where none is whole in the window.
  function showHeld() {
    if (!engine || !heldBars) return;
    if (pickedBars.length === 0) {
      const range = JSON.stringify(heldBars.range);
      for (let at = 0; at < pages; at++) {
        if (JSON.parse(engine.bars_in(at, range)).length === 0) continue;
        show(at);
        break;
      }
    }
    tick().then(() => {
      if (!workspace) return;
      const room = workspace.getBoundingClientRect();
      const bars = [...document.querySelectorAll('svg rect.bar')];
      const seen = bars.some((bar) => {
        const box = bar.getBoundingClientRect();
        return (
          box.top >= room.top &&
          box.bottom <= room.bottom &&
          box.left >= room.left &&
          box.right <= room.right
        );
      });
      if (!seen) bars[0]?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
  }

  /// Selects every bar on every staff of the view shown. No gesture selects
  /// while entering, and neither does this.
  function selectAll() {
    if (!engine || entering) return;
    const all = engine.all_bars();
    const answer = all && engine.bars_held(all);
    if (!all || !answer) return;
    engine.lengthsTouched();
    // A pick of bars comes from no ink, so it names no source.
    const bars = { range: JSON.parse(all), ...JSON.parse(answer) };
    picks = [{ key: 'bars', id: 0, nth: 0, role: 'StaffLine', reading: null, bars }];
    describe();
  }

  /// Opens the Time Signature dialog for the held bars.
  function openTime() {
    if (!heldBars || !barMarks || entering) return;
    timeAsked = { range: JSON.stringify(heldBars.range), time: barMarks.time };
    timeOpen = true;
  }

  /// What the Time Signature dialog sends on OK.
  function applyTime(time: TimeSignature) {
    // A file that finished loading behind the dialog holds other bars, or none.
    if (!engine || entering || !timeAsked || JSON.stringify(heldBars?.range) !== timeAsked.range) return;
    barsDone(JSON.parse(engine.changeMetre(timeAsked.range, JSON.stringify(time))));
  }

  /// Opens the Ending Numbers dialog for the held bars.
  function openEnding() {
    if (!heldBars || !barMarks?.ending || entering) return;
    endingAsked = { range: JSON.stringify(heldBars.range), numbers: barMarks.ending };
    endingOpen = true;
  }

  /// What the Ending Numbers dialog sends on OK.
  function applyEnding(numbers: Uint8Array) {
    // A file that finished loading behind the dialog holds other bars, or none.
    if (!engine || entering || !endingAsked || JSON.stringify(heldBars?.range) !== endingAsked.range) return;
    barsDone(JSON.parse(engine.numberEnding(endingAsked.range, numbers)));
  }

  /// Opens the Custom Key dialog for the held bars.
  function openKey() {
    if (!heldBars || !barMarks?.key || entering) return;
    const signs = keySigns(JSON.stringify(barMarks.key)) ?? '';
    keyAsked = { range: JSON.stringify(heldBars.range), signs };
    keyOpen = true;
  }

  /// What the Custom Key dialog sends on OK.
  function applyKey(key: string) {
    // A file that finished loading behind the dialog holds other bars, or none.
    if (!engine || entering || !keyAsked || JSON.stringify(heldBars?.range) !== keyAsked.range) return;
    barsDone(JSON.parse(engine.changeKey(keyAsked.range, key)));
  }

  /// Opens the Change Instrument dialog for the held bars.
  function openInstrument() {
    if (!heldBars || !barMarks?.takes_instrument) return;
    instrumentAsked = { range: JSON.stringify(heldBars.range), current: barMarks.instrument };
    instrumentOpen = true;
  }

  /// What the Change Instrument dialog sends when one is chosen.
  function applyInstrument(instrument: Instrument) {
    // A file that finished loading behind the dialog holds other bars, or none.
    if (!heldBars || JSON.stringify(heldBars.range) !== instrumentAsked?.range) return;
    editParts({ PlayBars: { bars: heldBars.range, instrument } });
  }

  /// Writes `clef` from the one note or rest held up to the next clef change.
  function changeClefHere(clef: Clef) {
    if (!clefHere) return;
    carryOut(engine?.change_clef_at(clefHere.id, JSON.stringify(clef)));
  }

  /// Applies what a command on bars answered and selects the bars it names,
  /// or says why there was nothing to apply.
  function barsDone(answer: BarAnswer) {
    if ('Ok' in answer) {
      edit(answer.Ok.commands, answer.Ok.select);
      return;
    }
    if (typeof answer.Err === 'object') {
      status =
        'Crosses' in answer.Err
          ? m.status_bars_crossing({ number: answer.Err.Crosses.number })
          : m.status_bars_no_room({ number: answer.Err.NoRoom.number });
      return;
    }
    switch (answer.Err) {
      case 'EveryBar':
        status = m.status_every_bar();
        break;
      case 'Uneven':
        status = m.status_uneven_bars();
        break;
      case 'NotBars':
        status = m.status_not_bars();
        break;
      case 'Metre':
        status = m.status_bars_metre();
        break;
      case 'Drums':
        status = m.status_switch_drums();
        break;
      case 'NoFirstEnding':
        status = m.status_no_first_ending();
        break;
      case 'EndingNumbers':
        status = m.status_ending_numbers();
        break;
      case 'HasNotes':
        status = m.status_has_notes();
        break;
      case 'Gone':
        break;
    }
  }

  /// What the held bars last put on the clipboard. The page menu falls back to
  /// it where the browser will not let the page read the clipboard.
  let lastCopied: string | undefined;

  /// Puts the bars `text` holds over the held ones. Reads what is held now,
  /// since the text can arrive after an await.
  function pasteBars(text: string) {
    if (!engine || !heldBars || entering || !takesInput(null)) return;
    barsDone(JSON.parse(engine.paste_bars(JSON.stringify(heldBars.range), text)));
  }

  /// The page's own clipboard events, fired by the browser for the keys.
  /// Anything but held bars is left to the browser, so a field still copies
  /// and pastes its own text.
  function clipped(event: ClipboardEvent) {
    if (!engine || !heldBars || entering || !event.clipboardData) return;
    // The target of a clipboard event falls back to the body, so the focused
    // element is asked as well: a menu or a control holding focus keeps it.
    if (!takesInput(event.target) || !takesInput(document.activeElement)) return;
    if (event.type === 'paste') {
      event.preventDefault();
      pasteBars(event.clipboardData.getData('text/plain'));
      return;
    }
    const text = engine.copy_bars(JSON.stringify(heldBars.range));
    if (!text) return;
    event.preventDefault();
    event.clipboardData.setData('text/plain', text);
    lastCopied = text;
    // Only what was copied is taken out, and the bars stay selected.
    if (event.type === 'cut') erase();
  }

  /// Copy and Cut of the page menu, which have no event to write to.
  async function copyBars(cut: boolean) {
    if (!engine || !heldBars || entering) return;
    const range = JSON.stringify(heldBars.range);
    const text = engine.copy_bars(range);
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      // A copy stays usable within this tab; a cut takes nothing out of the
      // score that is not on the clipboard.
      if (!cut) lastCopied = text;
      status = m.status_clipboard();
      return;
    }
    lastCopied = text;
    // The selection may have moved while the browser asked.
    if (cut && takesInput(null) && !entering && JSON.stringify(heldBars?.range) === range) erase();
  }

  /// Paste of the page menu: the system clipboard, or what this tab copied
  /// last where the browser refuses to let the page read it.
  async function pasteFromMenu() {
    const text = await (async () => {
      try {
        return await navigator.clipboard.readText();
      } catch {
        return lastCopied;
      }
    })();
    if (text === undefined) status = m.status_clipboard();
    else pasteBars(text);
  }

  /// Swaps every selected note, chord and rest for the other kind — a chord
  /// for a rest of the same length, a rest for a note — as one batch, so one
  /// undo puts all of it back.
  ///
  /// The replacements are selected afterwards, the way `place` selects what
  /// it just entered, so a second press of the key toggles back rather than
  /// leaving the gesture with nothing held.
  function restToggle() {
    if (!engine || picks.length === 0) return;
    if (heldBars) {
      const toggled = engine.restToggle(pickedIds);
      // A gathered rest made notes is drawn bar by bar.
      const spanned = engine.barsSpanned(JSON.stringify(heldBars.range));
      if (toggled) edit(JSON.parse(toggled), spanned ? JSON.parse(spanned) : undefined);
      return;
    }
    const answer = engine.restToggle(pickedIds);
    if (!answer) return;
    const changed = edit(JSON.parse(answer));
    if (!changed) return;
    pickNotes(changed.added);
    if (entering) {
      engine.keysRewritten(JSON.stringify(changed.added));
      readCaret();
      announce();
    } else {
      describe();
    }
  }

  /// Alt+G: turns what is selected into grace notes or back, or has the note
  /// just entered wait for the one it leads to.
  function grace() {
    if (!engine || heldBars || ids.length === 0) return;
    const first = ids[0];
    let graced: Graced;
    try {
      graced = JSON.parse(engine.keysGrace(pickedIds, entering));
    } catch (error) {
      status = failed(error);
      return;
    }
    if (typeof graced === 'string') {
      // Nothing is edited, but the caret moves between the start of the waiting
      // note and its end.
      readCaret();
      if (graced === 'Waiting') status = m.status_grace_waiting();
      else announce();
      followCaret(first);
    } else if ('Refused' in graced) {
      status = graced.Refused === 'NoNote' ? m.status_grace_no_note() : m.status_refused();
    } else {
      const { changed, entered } = graced.Entered;
      settle(changed);
      pickNotes(entered);
      describe();
      followCaret(entered[0]);
    }
  }

  /// Puts a stroke through the held grace notes, or takes it off.
  function slashGraces() {
    carryOut(engine?.graceSlash(pickedIds));
  }

  /// The engine's own name for each direction action asks to move in.
  const TOWARD: Partial<Record<Action, string>> = {
    next: 'Next',
    previous: 'Previous',
    nextMeasure: 'NextMeasure',
    previousMeasure: 'PreviousMeasure',
    navUp: 'Up',
    navDown: 'Down',
  };

  /// Moves the selection to the entry next to its last pick, the way
  /// Finale's own arrow keys do. Leaves everything as it is where the engine
  /// finds nowhere to go — past the end of the score, say. While entering, the
  /// caret moves too, and with nothing held the move starts from it.
  function navigate(toward: string) {
    if (!engine) return;
    engine.lengthsTouched();
    // From selected bars, the side the move leaves them by.
    const anchor = heldBars
      ? heldBars.ids.at(toward === 'Next' || toward === 'NextMeasure' ? -1 : 0)
      : picks.at(-1)?.id;
    let answer: string | undefined;
    if (entering) {
      answer = engine.keysStep(anchor, toward, voice ?? undefined);
      // Past the last event the caret moves and the selection does not.
      readCaret();
    } else if (anchor !== undefined) {
      answer = engine.adjacent(anchor, toward);
    }
    if (!answer) return;
    const id: number = JSON.parse(answer);
    const reading = readingOf(id);
    const found: Picked =
      reading && isNote(reading)
        ? { key: `${id}.0`, id, nth: 0, role: 'Notehead', reading }
        : { key: `${id}.0`, id, nth: 0, role: 'Rest', reading: null };
    picks = [found];
    describe();
    // After the DOM has redrawn the new selection, not a frame from now: a
    // hidden tab never paints one, and `tick` still resolves.
    tick().then(() => {
      document
        .querySelector(`[data-source="${found.key}"]`)
        ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
  }

  /// The picker's name for a view: the full score, or the part's name.
  function viewLabel(of: View): string {
    if (of === 'Score') return m.view_score();
    const at = partViews.findIndex((part) => part.id === of.Part);
    return partViews[at].name ?? m.view_part_unnamed({ number: at + 1 });
  }

  const views = $derived([
    { key: 'score', label: viewLabel('Score') },
    ...partViews.map((part) => ({ key: `${part.id}`, label: viewLabel({ Part: part.id }) })),
  ]);
  const viewKey = $derived(view === 'Score' ? 'score' : `${view.Part}`);

  /// The part of the page's selection, which the panel has selected where no
  /// row was touched.
  const pickedPart: number | null = $derived.by(() => {
    const pick = picks[0];
    if (!pick || !engine) return null;
    let at = pick.bars?.range.from.part;
    if (!pick.bars) {
      const answer = engine.locate(pick.id);
      if (!answer) return null;
      const [found] = Object.values(JSON.parse(answer)) as { part?: number; event?: { part: number } }[];
      at = found.part ?? found.event?.part;
    }
    return at === undefined ? null : (partRows[at]?.id ?? null);
  });
  const selectedPart = $derived(partRows.some((row) => row.id === touched) ? touched : pickedPart);

  /// Opens the panel of instruments, with no row touched, or closes it.
  function toggleParts() {
    partsOpen = !partsOpen;
    touched = null;
  }

  /// One change of the parts, as one step of Undo.
  function editParts(edit: PartEdit) {
    commit();
    if (!engine) return;
    // Read before the edit, after which a removed part has no row.
    const removed = 'Remove' in edit ? namedRow(edit.Remove.part) : undefined;
    let answer: { Ok: PartsDone | null } | { Err: PartRefusal };
    try {
      answer = JSON.parse(engine.editParts(JSON.stringify(edit), nameLanguage(names)));
    } catch (error) {
      status = `${error}`;
      return;
    }
    if ('Err' in answer) {
      // The only part's remove is off, and a part that is gone has no row.
      const bars = 'PlayBars' in edit || 'PlaySwitch' in edit || 'DropSwitch' in edit;
      if (answer.Err === 'Drums') {
        status = bars ? m.status_switch_drums() : m.status_parts_drums();
      }
      return;
    }
    const done = answer.Ok;
    if (!done) return;
    // Bars changed from the page touch no row of the panel, which goes on
    // following the selection.
    if (done.part !== null && !('PlayBars' in edit)) touched = done.part;
    settle(done.changed);
    // After `settle`, which words the status line from the selection.
    const part = removed ?? (done.part === null ? undefined : namedRow(done.part));
    const said: string[] = [];
    if (part !== undefined) {
      if ('Add' in edit) said.push(m.status_parts_added({ part }));
      else if ('Remove' in edit) said.push(m.status_parts_removed({ part }));
      else if ('Move' in edit) said.push(m.status_parts_moved({ part }));
      if (done.octaves !== 0) {
        const count = Math.abs(done.octaves);
        const down = done.octaves < 0;
        // Where only some bars may have moved, the part's name would say more
        // than happened.
        const moved = done.instrument
          ? instrumentName(done.instrument, getLocale() === 'ja' ? 1 : 0)
          : part;
        if (count === 1) {
          said.push((down ? m.status_parts_octave_down : m.status_parts_octave_up)({ part: moved }));
        } else {
          const message = down ? m.status_parts_octaves_down : m.status_parts_octaves_up;
          said.push(message({ part: moved, count }));
        }
      }
    }
    if (done.parted) said.push(m.status_parts_parted());
    if (done.homeless.length === 1) {
      said.push(m.status_parts_lost_bar({ bar: done.homeless[0] }));
    } else if (done.homeless.length > 1) {
      said.push(m.status_parts_lost_bars({ bars: done.homeless.join(', ') }));
    }
    // With nothing to say and nothing held, the line would read that nothing
    // is there, which after a change of the parts sounds like its failure.
    if (said.length > 0) status = said.join(' \u00b7 ');
    else if (!entering && picks.length === 0) status = '';
  }

  /// What a message calls the part with this id.
  function namedRow(part: number): string | undefined {
    const at = partRows.findIndex((row) => row.id === part);
    return at < 0 ? undefined : partRows[at].label || m.view_part_unnamed({ number: at + 1 });
  }

  /// Enters what one of a part's two fields reads, `short` for the short one;
  /// the other stays as the score has it.
  function renamePart(part: number, short: boolean, text: string) {
    // Before the row is read: a name being typed on the page would be put back
    // by what the row said before it.
    commit();
    const row = partRows.find((each) => each.id === part);
    if (!row) return;
    if (text === ((short ? row.short : row.name) ?? '')) {
      editParts({ Print: { part, short } });
      return;
    }
    const typed = text || null;
    editParts({
      Rename: { part, name: short ? row.name : typed, short: short ? typed : row.short },
    });
  }

  /// A key pressed in the panel of instruments or one of its lists, of which
  /// only Undo, Redo and Save go on to the score.
  function partsKey(event: KeyboardEvent) {
    const action = actionFor(event);
    if (action === 'undo' || action === 'redo') {
      // A name half typed has an undo of its own.
      const field = event.target as HTMLInputElement;
      if (field.dataset.shown !== undefined && field.value !== field.dataset.shown) return;
      event.preventDefault();
      history(action === 'redo');
    } else if (action === 'save') {
      event.preventDefault();
      // Which applies a name half typed.
      (document.activeElement as HTMLElement | null)?.blur();
      save();
    } else if (action === 'print' || action === 'fileInfo') {
      // The browser would act on these itself.
      event.preventDefault();
    }
  }

  /// Shows the score or one part. A switch is not an edit, so nothing is
  /// added to the undo history; the selection is dropped because it names ink
  /// of the view just left.
  function chooseView(key: string) {
    if (!engine) return;
    commit();
    const next: View = key === 'score' ? 'Score' : { Part: Number(key) };
    const answer = engine.setView(JSON.stringify(next));
    if (answer === undefined) return;
    const changed: Changed = JSON.parse(answer);
    view = next;
    picks = [];
    hovered = undefined;
    hoveredBar = undefined;
    pages = changed.pages;
    show(0);
    settle(changed);
  }

  function undo() {
    history(false);
  }

  function redo() {
    history(true);
  }

  /// Undoes or redoes, keeping the selection to what still exists. While
  /// entering, a note that waits again is selected, and so is the last entry
  /// standing where the whole selection went.
  function history(again: boolean) {
    commit();
    if (!engine) return;
    // Selected bars are a range, which `settle` reads again.
    const kept = heldBars ? '[]' : pickedIds;
    const answer = settingLengths
      ? engine.lengthsHistory(again, kept)
      : engine.keysHistory(again, kept, entering);
    if (!answer) return;
    const { changed, gone, select, waiting }: Undone = JSON.parse(answer);
    if (select.length === 0) {
      picks = picks.filter((pick) => pick.bars || !gone.includes(pick.id));
    } else if (settingLengths) {
      selectUnit(select);
    } else {
      pickNotes(select);
    }
    settle(changed);
    if (waiting) status = m.status_grace_waiting();
    else if (entering && gone.length > 0 && picks.length === 0) announce();
    if (select.length > 0) followCaret(select[0]);
  }

  /// Hands the document to the reader as a file.
  ///
  /// A browser cannot write over the file it opened, so this offers a download.
  function save() {
    if (!engine) return;
    const origin: Origin = JSON.parse(engine.origin());
    if (typeof origin === 'object' && 'Older' in origin && !olderConfirmed) {
      versionKind = 'older';
      versionOpen = true;
      return;
    }
    download(new Blob([engine.save().slice()], { type: 'application/octet-stream' }), opened);
    savedRevision = engine.revision();
    void autosave?.clear();
    status = m.status_saved({ name: opened });
  }

  function download(blob: Blob, name: string) {
    const url = URL.createObjectURL(blob);
    const link = document.createElement('a');
    link.href = url;
    link.download = name;
    link.click();
    URL.revokeObjectURL(url);
  }

  /// Hands the view shown to the reader as a MusicXML file: the whole score,
  /// or the one part alone in a part view.
  function exportMusicXml(extension: 'musicxml' | 'mxl') {
    if (!engine) return;
    const name = exportName(extension);
    // `slice` copies into a plain `ArrayBuffer`, which is what `BlobPart` accepts.
    download(
      new Blob([engine.export(extension).slice()], {
        type:
          extension === 'mxl'
            ? 'application/vnd.recordare.musicxml'
            : 'application/vnd.recordare.musicxml+xml',
      }),
      name,
    );
    status = m.status_exported({ name });
  }

  /// Asks what the PDF is for before writing it.
  function exportPdf() {
    if (!engine) return;
    pdfOpen = true;
  }

  /// The name an export of the shown view suggests: the opened file's name
  /// with the extension changed, and the part's picker label after it in a
  /// part view. The label loses what a file name cannot hold on some platform.
  function exportName(extension: string): string {
    const dot = opened.lastIndexOf('.');
    const base = dot > 0 ? opened.slice(0, dot) : opened;
    if (view === 'Score') return `${base}.${extension}`;
    const label = viewLabel(view).replace(/[/\\:*?"<>|\p{Cc}]/gu, '_');
    return `${base} - ${label}.${extension}`;
  }

  /// Hands the view shown, as it now stands, to the reader as a PDF.
  function writePdf(choice: PdfChoice) {
    if (!engine) return;
    const name = exportName('pdf');
    try {
      const bytes = engine.pdf(choice.forScreen, choice.bleedMm, choice.cropMarks);
      download(new Blob([bytes.slice()], { type: 'application/pdf' }), name);
      status = m.status_exported({ name });
    } catch (error) {
      status = `${error}`;
    }
  }

  /// Prints the view shown through the browser: the PDF File › Export › PDF…
  /// would write, with the options last chosen there.
  async function print() {
    if (!engine) return;
    const choice = recallPdf();
    try {
      const printed = await printPdf(engine.pdf(choice.forScreen, choice.bleedMm, choice.cropMarks));
      if (printed === 'blocked') status = m.status_print_blocked();
    } catch (error) {
      status = `${error}`;
    }
  }

  /// Opens the File Info dialog on the score's current title block.
  function openInfo() {
    if (!engine) return;
    editingInfo = JSON.parse(engine.info());
    infoOpen = true;
  }

  /// What the File Info dialog sends on OK: the whole title block, so one
  /// undo restores every credit at once.
  function applyInfo(info: ScoreInfo) {
    edit([{ SetInfo: { info } }]);
  }

  /// Opens the Page Layout dialog on the settings of the view shown.
  function openLayout() {
    if (!engine) return;
    editingLayout = JSON.parse(engine.options());
    layoutOpen = true;
  }

  /// What the Page Layout dialog sends on OK. The engine answers nothing where
  /// the settings are what the view already has, so an unchanged OK is no
  /// undo step.
  function applyLayout(next: EngraveOptions) {
    const answer = engine?.setOptions(JSON.stringify(next));
    if (answer) settle(JSON.parse(answer));
  }

  /// Whether the window may act on a key or a clipboard event aimed at
  /// `target`.
  function takesInput(target: EventTarget | null): boolean {
    // A dialog takes the whole window; it is not a moment to edit the music
    // behind it. Nor is an open text editor, whose own field the guard below
    // would let some keys past.
    if (creating || infoOpen || layoutOpen || versionOpen || recoverOpen || midiOpen || pdfOpen || quantOpen || mappingOpen || timeOpen || instrumentOpen || endingOpen || keyOpen || tupletOpen || textOpen || tempoOpen || typing || along) return false;
    if (!engine) return false;
    // The window hears every key, including the ones meant for the controls:
    // a field and an open menu take all of them. A selection can make a text
    // node the target of a clipboard event.
    const element = target instanceof Element ? target : (target as Node | null)?.parentElement;
    return !element?.closest('input, select, textarea, [role="menu"], [role="dialog"], [data-parts]');
  }

  function typed(event: KeyboardEvent) {
    // By the path the event was sent along: the panel may have taken the target
    // away since.
    if (event.composedPath().some((each) => each instanceof Element && each.hasAttribute('data-parts'))) {
      partsKey(event);
      return;
    }
    if (!takesInput(event.target)) return;
    const target = event.target as HTMLElement | null;

    const action = actionFor(event);
    if (!action) return;
    // The browser fires its own copy, cut and paste events, which the page
    // handles; preventing the key would stop them.
    if (action === 'cut' || action === 'copy' || action === 'paste') return;
    // Escape's other meaning, leaving entry mode, waits for a drag to give up
    // the pointer first: the two share a key, not a moment.
    if (action === 'select' && (dragged.length > 0 || endDrag?.moved)) {
      event.preventDefault();
      abortDrag();
      return;
    }
    // A toolbar with focus moves it with the arrows, and a note must not move
    // with it. Letters still reach the score.
    const roving = target?.closest('[role="toolbar"], [role="menubar"]');
    const vertical =
      action === 'up' ||
      action === 'down' ||
      action === 'navUp' ||
      action === 'navDown' ||
      action === 'pitchUp' ||
      action === 'pitchDown' ||
      action === 'octaveUp' ||
      action === 'octaveDown' ||
      action === 'staffUp' ||
      action === 'staffDown';
    if (
      roving &&
      (vertical ||
        action === 'next' ||
        action === 'previous' ||
        action === 'nextMeasure' ||
        action === 'previousMeasure')
    )
      return;
    // A menu's button opens it with Down, and the bars must not move as it does.
    if (vertical && target?.closest('[aria-haspopup]')) return;

    if (lengthKey(action) !== undefined) {
      event.preventDefault();
      // A key held a moment too long would put several rests in, or make a
      // triplet and take it off.
      if (!(event.repeat && (action === 'enterRest' || action === 'tuplet'))) toLengths(action);
      return;
    }
    if (action === 'lengths') {
      event.preventDefault();
      if (dragged.length === 0 && !endDrag?.moved) startLengths();
      return;
    }
    if (action === 'select' || action === 'enter') {
      if (action === 'select' && !entering && !settingLengths) return;
      event.preventDefault();
      mode(action === 'enter');
      return;
    }
    if (action === 'entryMode') {
      if (!entering) return;
      event.preventDefault();
      chooseEntryMode(entryMode === 'Insert' ? 'Overwrite' : 'Insert');
      return;
    }
    if (action === 'undo' || action === 'redo' || action === 'save') {
      event.preventDefault();
      ({ undo, redo, save })[action]();
      return;
    }
    if (action === 'print') {
      event.preventDefault();
      void print();
      return;
    }
    if (action === 'fileInfo') {
      event.preventDefault();
      openInfo();
      return;
    }
    if (action === 'selectAll') {
      // Or the browser selects the text of the page.
      event.preventDefault();
      selectAll();
      return;
    }
    if (action === 'deselect') {
      event.preventDefault();
      engine?.lengthsTouched();
      picks = [];
      if (entering) announce();
      else describe();
      return;
    }
    if (action === 'delete') {
      event.preventDefault();
      erase();
      return;
    }
    // Both keys mean something to the browser, so they are left alone where
    // there are no bars to act on.
    if (action === 'insertBars' || action === 'removeBars') {
      if (!heldBars || entering) return;
      event.preventDefault();
      editBars(action === 'insertBars' ? 'after' : 'remove');
      return;
    }
    if (action === 'rest') {
      event.preventDefault();
      restToggle();
      return;
    }
    if (action === 'hide' || action === 'restAuto') {
      event.preventDefault();
      if (action === 'hide') hide();
      else restAuto();
      return;
    }
    if (action === 'enterRest') {
      // There is no caret to act at outside entry, and a key held a moment too
      // long must not enter several.
      if (!entering) return;
      event.preventDefault();
      if (!event.repeat) enterRest();
      return;
    }
    if (action === 'grace') {
      // Option+G would type a character on a Mac.
      event.preventDefault();
      // A held key would make the grace note and take it back in turn.
      if (!event.repeat) grace();
      return;
    }
    if (action === 'tuplet') {
      if (heldBars || ids.length === 0) return;
      event.preventDefault();
      // A held key would make the tuplet and take it off in turn.
      if (!event.repeat) tuplet();
      return;
    }
    if (action === 'tupletOther') {
      if (!canTupletOther) return;
      // Option+9 would type a character on a Mac.
      event.preventDefault();
      if (!event.repeat) openTuplet();
      return;
    }
    if (action === 'lyrics' || action === 'chordNames') {
      const at = action === 'lyrics' ? lyricsStart : chordNamesStart;
      if (!placeMarks || !at) return;
      // Or the field would get the character.
      event.preventDefault();
      if (event.repeat) return;
      openingKey = event.code;
      typeAlong(at);
      return;
    }
    if (action === 'text' || action === 'tempo') {
      if (!placeMarks) return;
      // Or the dialog's field would get the character.
      event.preventDefault();
      // A held key would ask again once the dialog was dismissed.
      if (!event.repeat) (action === 'text' ? openText : openTempo)(event.code);
      return;
    }
    if (action === 'systemBreak' || action === 'pageBreak') {
      // Enter presses a focused control, and does nothing to the score
      // without bars.
      if (!heldBars || entering || target?.closest('button, a[href], summary, [role="button"]')) return;
      event.preventDefault();
      layOut(action === 'systemBreak' ? 'SystemBreak' : 'PageBreak');
      return;
    }
    if ((action === 'up' || action === 'down') && heldBars && !entering) {
      event.preventDefault();
      layOut(action === 'up' ? 'Previous' : 'Next');
      return;
    }
    const toward = TOWARD[action];
    if (toward) {
      event.preventDefault();
      navigate(toward);
      return;
    }

    const value = valueOf(action);
    // While entering, a digit chooses what the next click puts in rather than
    // changing the note just entered, which is still selected.
    if (value !== undefined && entering) {
      event.preventDefault();
      chooseValue(value as Enterable);
      return;
    }
    if (value !== undefined && (chords.length > 0 || graces.length > 0 || holding.rests.length > 0)) {
      event.preventDefault();
      rhythmDone(engine?.revaluing(pickedIds, value));
      return;
    }

    if (canDot && action === 'dot') {
      event.preventDefault();
      dot();
      return;
    }

    if (
      (chords.length > 0 || holding.curves.length > 0 || holding.rests.length > 0) &&
      (action === 'stem' || action === 'stemAuto')
    ) {
      event.preventDefault();
      if (action === 'stem') turn();
      else autoStem();
      return;
    }

    if (chords.length > 0 && (action === 'staffUp' || action === 'staffDown')) {
      event.preventDefault();
      crossStaff(action === 'staffDown');
      return;
    }

    if (chords.length > 0 && (action === 'beam' || action === 'beamAuto' || action === 'flatBeam')) {
      event.preventDefault();
      if (action === 'beam') beam();
      else if (action === 'flatBeam') flatBeam();
      else autoBeam();
      return;
    }

    if (chords.length > 0 && (action === 'tie' || action === 'slur')) {
      event.preventDefault();
      if (action === 'tie') tie();
      else slur();
      return;
    }

    if (
      (chords.length > 0 || holding.rests.length > 0) &&
      (action === 'crescendo' || action === 'diminuendo')
    ) {
      event.preventDefault();
      hairpin(action === 'crescendo' ? 'Crescendo' : 'Diminuendo');
      return;
    }

    const sign = ACCIDENTALS[action];
    if (sign !== undefined && (notes.length > 0 || onlyOrnaments)) {
      event.preventDefault();
      accidental(sign);
      return;
    }

    const quarters = QUARTERS[action];
    if (quarters !== undefined) {
      // Option with these keys would type a character on a Mac.
      event.preventDefault();
      const given = notes.length > 0 || onlyOrnaments ? quarterSign(quarters) : undefined;
      if (given) accidental(given);
      return;
    }

    const steps = ARROW_STEPS[action];
    if (notes.length === 0) {
      // With no note held the arrows move the rests, but not those of selected
      // bars, where the notes alone are meant, and not while entering.
      if (steps !== undefined && holding.rests.length > 0 && !heldBars && !entering) {
        event.preventDefault();
        carryOut(engine?.restMoving(pickedIds, steps));
      }
      return;
    }
    if (steps !== undefined) {
      event.preventDefault();
      move(steps);
      return;
    }
    if (action === 'head') {
      event.preventDefault();
      shape();
    }
  }

  /// What each accidental key or palette button sets, or takes off where
  /// every selected note already carries it — Finale's own toggle, so a
  /// misplaced sharp comes off with the key that put it there rather than a
  /// separate one. With only ornaments picked, the sign goes over them.
  function accidental(sign: Accidental) {
    const over = engine?.ornamentSign(sources(), sign);
    if (over) remark(over);
    else carryOut(engine?.accidentalToggle(pickedIds, sign));
  }

  /// How far each arrow action moves what is held, in lines and spaces.
  const ARROW_STEPS: Partial<Record<Action, number>> = {
    up: 1,
    down: -1,
    pitchUp: 1,
    pitchDown: -1,
    octaveUp: 7,
    octaveDown: -7,
  };

  /// What each accidental action sets, before the engine decides whether that
  /// means taking it off instead.
  const ACCIDENTALS: Partial<Record<Action, Accidental>> = {
    sharp: 'Sharp',
    flat: 'Flat',
    natural: 'Natural',
  };

  /// The quarter tones each quarter-tone key alters by.
  const QUARTERS: Partial<Record<Action, number>> = {
    quarterSharp: 1,
    quarterFlat: -1,
    threeQuarterSharp: 3,
    threeQuarterFlat: -3,
  };

  /// The signs of the page menu's Quarter Tones, the Stein-Zimmermann ones and
  /// then the arrowed ones, each with the key that alters by the same amount.
  const QUARTER_SIGNS: [Accidental, () => string, Action][][] = [
    [
      ['QuarterSharp', m.ctx_quarter_sharp, 'quarterSharp'],
      ['ThreeQuarterSharp', m.ctx_three_quarter_sharp, 'threeQuarterSharp'],
      ['QuarterFlat', m.ctx_quarter_flat, 'quarterFlat'],
      ['ThreeQuarterFlat', m.ctx_three_quarter_flat, 'threeQuarterFlat'],
    ],
    [
      ['NaturalUp', m.ctx_natural_up, 'quarterSharp'],
      ['NaturalDown', m.ctx_natural_down, 'quarterFlat'],
      ['SharpUp', m.ctx_sharp_up, 'threeQuarterSharp'],
      ['SharpDown', m.ctx_sharp_down, 'quarterSharp'],
      ['FlatUp', m.ctx_flat_up, 'quarterFlat'],
      ['FlatDown', m.ctx_flat_down, 'threeQuarterFlat'],
    ],
  ];

  /// The sign the key for `quarters` gives in this score. It reads every note,
  /// so it is asked at a key or for an open menu, not on every render.
  function quarterSign(quarters: number): Accidental | undefined {
    const answer = engine?.quarterSign(quarters);
    return answer ? JSON.parse(answer) : undefined;
  }

  /// The signs the four keys give in this score.
  function keyedSigns(): (Accidental | undefined)[] {
    return Object.values(QUARTERS).map(quarterSign);
  }

  /// Moves the given notes by lines and spaces — every selected one by
  /// default, which is what the arrow keys want, though a drag passes its
  /// own list instead. Where each lands is the engine's to spell, since the
  /// key in force may have been set several measures back and two notes may
  /// stand under different ones.
  ///
  /// What is printed beside a note does not follow it: a written sharp on a
  /// note now a step higher spells something nobody asked for, so it is
  /// cleared. A tie on a moved note goes with it too, unless the note it is
  /// tied to is moving the same distance in the same gesture, which keeps
  /// both ends the same pitch as each other.
  function move(steps: number, ids: number[] = notes) {
    if (!engine) return;
    const answer = engine.moving(JSON.stringify(ids), steps);
    if (!answer) return;
    edit(JSON.parse(answer));
  }

  /// Dots every selected chord, or every selected rest where no chord is, or
  /// takes the dots off where the first of them already has any — the same
  /// rule as the stem, for the same reason.
  ///
  /// The key does not cycle 0, 1, 2, which would make taking a dot off, the
  /// common case, cost two presses; two dots are a menu item of their own.
  function dot() {
    if (toLengths('dot')) return;
    if (entering && dotEntered()) return;
    rhythmDone(engine?.dotToggle(pickedIds, 1));
  }

  /// A dot on what was just entered, which enters it again in the mode in
  /// force. False where the dot is to act on the selection as it always does.
  function dotEntered(): boolean {
    if (!engine) return false;
    let pressed: Pressed;
    try {
      pressed = JSON.parse(engine.keysDot(pickedIds, entryMode));
    } catch (error) {
      status = `${error}`;
      return true;
    }
    if (pressed === 'Ignored') return false;
    if (pressed === 'Refused') {
      // Worded as for a dot on a selection, which tells a full tuplet from a
      // full measure.
      const answer: RhythmAnswer = JSON.parse(engine.dotToggle(pickedIds, 1));
      status = RHYTHM_REFUSALS['Err' in answer ? answer.Err : 'NoRoom']();
      return true;
    }
    const { changed, entered } = pressed.Entered;
    settle(changed);
    pickNotes(entered);
    describe();
    followCaret(entered[0]);
    return true;
  }

  /// Two dots on the same, or none where all have two.
  function doubleDot() {
    rhythmDone(engine?.dotToggle(pickedIds, 2));
  }

  /// Makes a triplet of what is selected, or takes its tuplet off.
  function tuplet() {
    if (!engine || toLengths('tuplet')) return;
    retupled(
      marked.tuplet
        ? engine.takeTuplet(pickedIds)
        : engine.makeTuplet(pickedIds, 3, 2, entering ? entryMode : undefined),
    );
  }

  /// Opens the Tuplet dialog on what is selected.
  function openTuplet() {
    tupletAsked = { ids: pickedIds, entering: entering ? entryMode : undefined, had: tupletHeld };
    tupletOpen = true;
  }

  /// What the Tuplet dialog sends on OK.
  function applyTuplet(actual: number, normal: number) {
    // A file that finished loading behind the dialog holds other notes, or none.
    if (!engine || tupletAsked?.ids !== pickedIds) return;
    retupled(
      tupletAsked.had
        ? engine.changeTuplet(tupletAsked.ids, actual, normal)
        : engine.makeTuplet(tupletAsked.ids, actual, normal, tupletAsked.entering),
    );
  }

  /// Applies a tuplet made, changed or taken off and moves entry on past it.
  function retupled(answer: string) {
    const applied = rhythmDone(answer);
    if (!engine || !applied) return;
    // Taking a tuplet off or changing it can take away rests that were held.
    const gone = new Set(applied.flatMap((c) => ('RemoveEvent' in c ? [c.RemoveEvent.id] : [])));
    picks = picks.filter((pick) => !gone.has(pick.id));
    if (!entering) {
      describe();
      return;
    }
    const left = picks.map((pick) => pick.id);
    // The next note goes to the tuplet's next place, and a MIDI key still held
    // starts no chord there.
    engine.keysRewritten(JSON.stringify(left));
    readCaret();
    announce();
    if (left.length > 0) followCaret(left[0]);
  }

  /// Flips every selected chord's stem to the direction opposite the first of
  /// them, all to the one that first leaves. Flipping each from its own would
  /// scatter a selection rather than settle it. With no chord selected, the
  /// selected slurs and ties turn the same way.
  function turn() {
    // A line's ink names the event it hangs on, so this comes before the stems.
    const flipped = engine?.lineFlip(sources());
    if (flipped !== undefined) remark(flipped);
    else if (chords.length > 0) carryOut(engine?.stemFlip(pickedIds));
    else remark(engine?.curveFlip(pickedIds));
  }

  /// Sets every selected chord's stem back to automatic, rather than round to
  /// whatever `turn()` would cycle to next, or the sides of the curves the same.
  function autoStem() {
    if (chords.length > 0) carryOut(engine?.stemAuto(pickedIds));
    else remark(engine?.curveAuto(pickedIds));
  }

  /// Draws the selected notes on the staff below, or above.
  function crossStaff(down: boolean) {
    carryOut(engine?.crossStaff(pickedIds, down));
  }

  /// Joins the selected notes under one beam, or breaks it where they are under
  /// one. A single note is joined to the one before it, or parted from it.
  function beam() {
    carryOut(engine?.beamToggle(pickedIds));
  }

  function autoBeam() {
    carryOut(engine?.beamAuto(pickedIds));
  }

  function secondaryBeam() {
    carryOut(engine?.secondaryBeamToggle(pickedIds));
  }

  function flatBeam() {
    carryOut(engine?.flatBeamToggle(pickedIds));
  }

  /// Ties the selected notes, or takes the ties off where all are there.
  function tie() {
    if (toLengths('tie')) return;
    carryOut(engine?.tieToggle(pickedIds));
  }

  /// Slurs the selected notes, or takes the slur off where it is there.
  function slur() {
    carryOut(engine?.slurToggle(pickedIds));
  }

  /// What is selected, for the gestures that tell a mark from the note, chord
  /// or rest it is written on. Selected bars hold no marks.
  function sources(): string {
    return JSON.stringify(
      heldBars ? ids.map((id) => ({ id, nth: 0 })) : picks.map(({ id, nth }) => ({ id, nth })),
    );
  }

  /// Draws a hairpin over the selection, or turns or takes off the one there.
  function hairpin(shape: 'Crescendo' | 'Diminuendo') {
    remark(engine?.hairpinToggle(sources(), shape));
  }

  /// Sets the dynamic to the one chosen from the context menu's Dynamic
  /// submenu, or takes it off for "none".
  function setDynamic(chosen: string) {
    remark(engine?.dynamicSet(sources(), chosen === 'none' ? undefined : chosen));
  }

  /// Puts words or a tempo mark on the selection, or a rehearsal mark or a
  /// repeat sign on the bar selected, or takes that off.
  function setMark(change: MarkChange) {
    remark(engine?.markSet(sources(), JSON.stringify(change)));
  }

  /// The code of the key that opened the Text or Tempo Mark dialog, or the field
  /// that goes along the notes, while it is still down. Held, it repeats into the
  /// field, over the words selected there.
  /// An input method may compose a repeat all the same; a field locked until
  /// the release would risk the input method staying off after every tap.
  let openingKey: string | null = null;

  function keyDownAfterOpening(event: KeyboardEvent) {
    if (event.code !== openingKey) return;
    if (event.repeat) event.preventDefault();
    // A fresh press means the release was lost, to another window say.
    else openingKey = null;
  }

  function keyUpAfterOpening(event: KeyboardEvent) {
    if (event.code === openingKey) openingKey = null;
  }

  /// Opens the Text dialog on what is selected. `code` is the key that asked,
  /// and `kind` the kind to open on where the request settles it.
  function openText(code: string | null = null, kind?: TextKind) {
    if (!placeMarks) return;
    openingKey = code;
    const held = placeMarks.text;
    textAsked = { sources: sources(), held: kind ? { ...held, kind } : held };
    textOpen = true;
  }

  /// What the Text dialog sends on OK.
  function applyText(text: StaffText) {
    // A file that finished loading behind the dialog holds other notes, or none.
    if (textAsked?.sources !== sources()) return;
    setMark({ Text: text });
  }

  /// The same, for the Tempo Mark dialog.
  function openTempo(code: string | null = null) {
    if (!placeMarks) return;
    openingKey = code;
    tempoAsked = { sources: sources(), held: placeMarks.tempo };
    tempoOpen = true;
  }

  /// What the Tempo Mark dialog sends on OK.
  function applyTempo(tempo: TempoText) {
    if (tempoAsked?.sources !== sources()) return;
    setMark({ Tempo: tempo });
  }

  /// The same, for the notehead every selected note takes.
  function shape() {
    const first = readingOf(notes[0]);
    if (!first || !isNote(first)) return;
    setHead(after(HEADS, first.Note.head));
  }

  /// Sets every selected note's head to the one chosen from the context
  /// menu's Notehead submenu — a pick rather than a cycle, unlike `shape()`.
  function setHead(head: NoteheadShape) {
    carryOut(engine?.reheading(pickedIds, head));
  }

  function breath() {
    remark(engine?.breathToggle(pickedIds));
  }

  function articulate(mark: Articulation) {
    remark(engine?.articulationToggle(pickedIds, JSON.stringify(mark)));
  }

  /// Draws the line over the selection, or turns or takes off the one there.
  function toggleLine(kind: LineKind) {
    remark(engine?.lineToggle(sources(), kind));
  }

  function chordMark(mark: ChordMark) {
    remark(engine?.chordMarkToggle(pickedIds, JSON.stringify(mark)));
  }

  function tremoloPair(strokes: number) {
    remark(engine?.tremoloPairToggle(pickedIds, strokes));
  }

  function fermata() {
    remark(engine?.fermataToggle(pickedIds));
  }

  function cue() {
    carryOut(engine?.cueToggle(pickedIds));
  }

  function hide() {
    carryOut(engine?.hideToggle(pickedIds));
  }

  function restAuto() {
    carryOut(engine?.restAuto(pickedIds));
  }

  /// Sets every selected note's fingering to the one chosen from the context
  /// menu's Fingering submenu, or takes it off for "none".
  function setFinger(chosen: string) {
    carryOut(engine?.refingering(pickedIds, chosen === 'none' ? undefined : Number(chosen)));
  }

  const RHYTHM_REFUSALS: Record<RhythmRefusal, () => string> = {
    NoRoom: m.status_no_room,
    NoRoomInTuplet: m.status_no_room_in_tuplet,
    NotATuplet: m.status_not_a_tuplet,
  };

  /// Applies a change of rhythm and answers what was sent, or says why there
  /// is none.
  function rhythmDone(answer: string | undefined): Command[] | null {
    if (!answer) return null;
    const done: RhythmAnswer = JSON.parse(answer);
    if ('Ok' in done) return edit(done.Ok) ? done.Ok : null;
    status = RHYTHM_REFUSALS[done.Err]();
    return null;
  }

  /// Sends what a gesture method of the engine answered, as one batch. It
  /// answers nothing where the gesture would change nothing, and nothing is
  /// sent then.
  function carryOut(answer: string | undefined): Changed | null {
    return answer ? edit(JSON.parse(answer)) : null;
  }

  /// The same for marks, letting go of a selected mark that it took off or
  /// moved. Whether the batch was applied.
  function remark(answer: string | undefined): boolean {
    if (!engine || !answer) return false;
    const kept: Source[] = JSON.parse(engine.stillPicked(sources(), answer));
    if (!carryOut(answer)) return false;
    if (!heldBars) {
      picks = picks.filter((pick) => kept.some(({ id, nth }) => id === pick.id && nth === pick.nth));
      describe();
    }
    return true;
  }
</script>

<!-- Capturing, so that a dialog holding the focus cannot keep the keys from it. -->
<svelte:window
  onkeydowncapture={keyDownAfterOpening}
  onkeyupcapture={keyUpAfterOpening}
  onkeydown={typed}
  oncopy={clipped}
  oncut={clipped}
  onpaste={clipped}
/>

{#snippet menuItem(label: string, run: () => void, keys: string[] = [])}
  <!-- Run once the menu has closed and handed focus back, the same as
       `TopBar`'s own items, so a dialog one of them opens is not closed
       again by that hand-back. -->
  <ContextMenu.Item class="menu-item" onSelect={() => setTimeout(run)}>
    <span>{label}</span>
    {#if keys.length > 0}<span class="shortcut">{keys.join(' ')}</span>{/if}
  </ContextMenu.Item>
{/snippet}

{#snippet menuToggle(label: string, run: () => void, checked: boolean, keys: string[] = [])}
  <!-- Run after the menu has closed, as `menuItem` does. -->
  <ContextMenu.CheckboxItem
    class="menu-item"
    {checked}
    onCheckedChange={() => setTimeout(run)}
  >
    {#snippet children({ checked })}
      <span>{label}</span>
      {#if checked}
        <Icon name="check" size={14} />
      {:else if keys.length > 0}
        <span class="shortcut">{keys.join(' ')}</span>
      {/if}
    {/snippet}
  </ContextMenu.CheckboxItem>
{/snippet}

{#snippet chordMarkToggles(choices: [ChordMark, string][])}
  {#each choices as [mark, label] (label)}
    {@render menuToggle(label, () => chordMark(mark), tickedMarks.has(JSON.stringify(mark)))}
  {/each}
{/snippet}

{#snippet menuChoices<Value extends string | number>(
  title: string,
  choices: [Value, string][],
  current: Value | string | null,
  run: (value: Value) => void,
  other?: { label: string; run: () => void },
)}
  <ContextMenu.Sub>
    <ContextMenu.SubTrigger class="menu-item">
      <span>{title}</span>
      <Icon name="right" size={14} />
    </ContextMenu.SubTrigger>
    <ContextMenu.SubContent class="menu">
      <!-- A `current` that is no choice ticks nothing. The ticked choice still acts. -->
      <ContextMenu.RadioGroup value={`${current}`}>
        {#each choices as [value, label] (value)}
          <ContextMenu.RadioItem
            value={`${value}`}
            class="menu-item"
            onSelect={() => setTimeout(() => run(value))}
          >
            {#snippet children({ checked })}
              <span>{label}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </ContextMenu.RadioItem>
        {/each}
        <!-- Ticked where `current` is 'other'; asks for a value of the user's own. -->
        {#if other}
          <ContextMenu.RadioItem value="other" class="menu-item" onSelect={() => setTimeout(other.run)}>
            {#snippet children({ checked })}
              <span>{other.label}</span>
              {#if checked}<Icon name="check" size={14} />{/if}
            {/snippet}
          </ContextMenu.RadioItem>
        {/if}
      </ContextMenu.RadioGroup>
    </ContextMenu.SubContent>
  </ContextMenu.Sub>
{/snippet}

<!-- Hidden, because a file input cannot be styled into a menu item; the
     menu clicks it. -->
<input
  bind:this={opening}
  class="hidden"
  type="file"
  accept={['otofu', 'json', ...readable].map((extension) => `.${extension}`).join(',')}
  onchange={choose}
/>

<!-- A second input, limited to MusicXML, for File › Import › MusicXML —
     narrower than Open's own accept so the picker only offers what that item
     promises. `choose` still dispatches on the extension, so both inputs
     share the one handler. -->
<input
  bind:this={importing}
  class="hidden"
  type="file"
  accept={musicxml?.reads.map((extension) => `.${extension}`).join(',')}
  onchange={choose}
/>

<!-- A third input, limited to MIDI, for MIDI › Import MIDI File… — the one
     path back to the dialog once "Don't show this during File Open" is on,
     since its own handler forces that dialog open regardless. -->
<input
  bind:this={importingMidi}
  class="hidden"
  type="file"
  accept={midi?.reads.map((extension) => `.${extension}`).join(',')}
  onchange={chooseMidiFromMenu}
/>

<Tooltip.Provider delayDuration={500}>
  <div class="app">
    <TopBar
      opened={engine ? opened : null}
      ready={engine !== null}
      {undoable}
      {redoable}
      formats={formatList}
      {index}
      {pages}
      {percent}
      {fit}
      onnew={() => (creating = true)}
      onopen={() => opening?.click()}
      onimport={() => importing?.click()}
      onexport={() => exportMusicXml('musicxml')}
      onexportmxl={() => exportMusicXml('mxl')}
      onexportpdf={exportPdf}
      onsave={save}
      oninfo={openInfo}
      onlayout={openLayout}
      oninstruments={toggleParts}
      onprint={print}
      onundo={undo}
      onredo={redo}
      selectable={engine !== null && !entering}
      onselectall={selectAll}
      onimportmidi={() => importingMidi?.click()}
      onquantisation={openQuantisation}
      {keyboardOffered}
      {keyboardOn}
      onkeyboard={toggleKeyboard}
      onpage={show}
      onzoom={zoomBy}
      onzoomto={zoomTo}
      {views}
      {viewKey}
      onview={chooseView}
      {paper}
      onpaper={(chosen) => {
        paper = chosen;
        applyPaper(chosen);
      }}
      {names}
      onnames={chooseNames}
      {quarterForm}
      onquarterform={chooseQuarterForm}
    />
    <div class="workspace">
      <main bind:this={workspace}>
        <div class="sheet" role="presentation" onpointerdown={pressed}>
          {#if page}
            <ContextMenu.Root>
              <ContextMenu.Trigger>
                <PageView
                  {page}
                  {fonts}
                  {family}
                  {capHeight}
                  {selected}
                  {hovered}
                  {hoveredBar}
                  {pickedBars}
                  breaks={breakSigns}
                  caret={caret?.page === index ? caret : null}
                  endStop={endDrag?.stop?.page === index ? endDrag.stop : null}
                  resizing={overEnd || endDrag?.moved === true}
                  {zoom}
                  dragged={draggedNotes}
                  {dragSteps}
                  muted={along ? (along.spot.ink ? key(along.spot.ink) : undefined) : typing?.key}
                  onpick={clickedAt}
                  onsweep={swept}
                  onhover={hoverAt}
                  {preview}
                  onrest={(rest) => (resting = rest)}
                  onopen={doubleAt}
                  oncontext={contextAt}
                  {ongrab}
                  {ondrag}
                  {ondrop}
                  onabort={abortDrag}
                />
              </ContextMenu.Trigger>
              <ContextMenu.Portal>
                <ContextMenu.Content class="menu" onCloseAutoFocus={focusPage}>
                  <!-- Here rather than outside the menu, so that `lineRows` is
                       asked only while it is open. -->
                  {@const hasHairpins = chords.length > 0 || holding.rests.length > 0}
                  {@const hasLines = hasHairpins || lineRows.length > 0}
                  {@const topGroup = canDelete || canRestToggle}
                  {@const midGroup = notes.length > 0 || hasLines || clefHere !== null}
                  {@const flipsLines = engine?.lineFlip(sources()) !== undefined}
                  {#if heldBars}
                    {@render menuItem(m.ctx_cut(), () => void copyBars(true), keysFor('cut'))}
                    {@render menuItem(m.ctx_copy(), () => void copyBars(false), keysFor('copy'))}
                    {@render menuItem(m.ctx_paste(), () => void pasteFromMenu(), keysFor('paste'))}
                    <ContextMenu.Separator class="menu-separator" />
                    {@render menuItem(m.ctx_insert_before(), () => editBars('before'))}
                    {@render menuItem(m.ctx_insert_after(), () => editBars('after'), keysFor('insertBars'))}
                    {@render menuItem(m.ctx_remove_bars(), () => editBars('remove'), keysFor('removeBars'))}
                    <ContextMenu.Separator class="menu-separator" />
                    {#if barMarks}
                      {#if barMarks.takes_clef}
                        {@render menuChoices(m.ctx_clef(), clefChoices, clefKey(barMarks.clef), (name) =>
                          changeBars({ Clef: PITCHED_CLEFS[name] }),
                        )}
                      {/if}
                      {#if barMarks.key}
                        {@render menuChoices(
                          m.ctx_key(),
                          keyChoices,
                          'Custom' in barMarks.key ? 'other' : currentKey,
                          (fifths) => changeBars({ Key: fifths }),
                          { label: m.ctx_custom_key(), run: openKey },
                        )}
                      {/if}
                      {@render menuChoices(m.ctx_slashes(), slashChoices, barMarks.style, (style) =>
                        changeBars({ Slashes: style }),
                      )}
                      {#if barMarks.takes_instrument}
                        {@render menuItem(m.ctx_instrument(), openInstrument)}
                      {/if}
                      {#if barMarks.staff_bracket}
                        {@const offered = barMarks.staff_bracket}
                        <ContextMenu.Sub>
                          <ContextMenu.SubTrigger class="menu-item">
                            <span>{m.ctx_staff_bracket()}</span>
                            <Icon name="right" size={14} />
                          </ContextMenu.SubTrigger>
                          <ContextMenu.SubContent class="menu">
                            {#each staffBracketChoices as [symbol, label] (symbol)}
                              {@render menuToggle(label, () => changeBars({ StaffBracket: symbol }), offered.symbol === symbol)}
                            {/each}
                            {#if offered.through !== null}
                              <ContextMenu.Separator class="menu-separator" />
                              {@render menuToggle(m.staff_bracket_barlines(), () => changeBars('BarlinesThrough'), offered.through)}
                            {/if}
                            {#if !offered.automatic}
                              <ContextMenu.Separator class="menu-separator" />
                              {@render menuItem(m.staff_bracket_auto(), () => changeBars('AutoBrackets'))}
                            {/if}
                          </ContextMenu.SubContent>
                        </ContextMenu.Sub>
                      {/if}
                      {@render menuItem(m.ctx_time(), openTime)}
                      {#if barMarks.takes_pickup}
                        {@render menuChoices(m.ctx_pickup(), pickupChoices, JSON.stringify(barMarks.pickup), (pickup) =>
                          changeBars({ Pickup: JSON.parse(pickup) }),
                        )}
                      {/if}
                      {@render menuChoices(m.ctx_barline(), barlineChoices, barMarks.barline, (style) =>
                        changeBars({ Barline: style }),
                      )}
                      {@render menuToggle(m.ctx_repeat(), () => changeBars('Repeat'), barMarks.repeat)}
                      {@render menuToggle(m.ctx_first_ending(), () => changeBars('FirstEnding'), barMarks.first_ending)}
                      {@render menuToggle(nextEnding(barMarks.next_number), () => changeBars('NextEnding'), barMarks.next_ending)}
                      {#if barMarks.ending}
                        {@render menuItem(m.ctx_ending_numbers(), openEnding)}
                      {/if}
                      {#if barMarks.times !== null}
                        {@render menuChoices(m.ctx_times(), timesChoices, barMarks.times, (times) =>
                          changeBars({ Times: times }),
                        )}
                      {/if}
                      <ContextMenu.Sub>
                        <ContextMenu.SubTrigger class="menu-item">
                          <span>{m.ctx_layout()}</span>
                          <Icon name="right" size={14} />
                        </ContextMenu.SubTrigger>
                        <ContextMenu.SubContent class="menu holds-menu">
                          {#if barMarks.takes_break}
                            {@render menuToggle(m.ctx_system_break(), () => layOut('SystemBreak'), barMarks.system_break, keysFor('systemBreak'))}
                            {@render menuToggle(m.ctx_page_break(), () => layOut('PageBreak'), barMarks.page_break, keysFor('pageBreak'))}
                            <ContextMenu.Separator class="menu-separator" />
                          {/if}
                          {#if barMarks.takes_previous}
                            {@render menuItem(m.ctx_move_previous(), () => layOut('Previous'), keysFor('up'))}
                          {/if}
                          {#if barMarks.takes_next}
                            {@render menuItem(m.ctx_move_next(), () => layOut('Next'), keysFor('down'))}
                          {/if}
                          {#if barMarks.takes_previous || barMarks.takes_next}
                            <ContextMenu.Separator class="menu-separator" />
                          {/if}
                          {@render menuToggle(m.ctx_one_system(), () => layOut('OneSystem'), barMarks.one_system)}
                          {@render menuChoices(m.ctx_per_system(), perSystemChoices, null, (count) =>
                            layOut({ PerSystem: count }),
                          )}
                          {#if barMarks.clears_breaks}
                            <ContextMenu.Separator class="menu-separator" />
                            {@render menuItem(m.ctx_clear_breaks(), () => layOut('ClearBreaks'))}
                          {/if}
                        </ContextMenu.SubContent>
                      </ContextMenu.Sub>
                      <ContextMenu.Separator class="menu-separator" />
                    {/if}
                  {/if}
                  {#if canDelete}
                    <!-- Delete only empties selected bars; the group above takes them out. -->
                    {@render menuItem(heldBars ? m.ctx_clear_bars() : m.ctx_delete(), erase, keysFor('delete'))}
                  {/if}
                  {#if flipsLines}
                    {@render menuItem(m.ctx_curve_flip(), turn, keysFor('stem'))}
                  {/if}
                  {#if canRestToggle}
                    {@render menuItem(m.ctx_rest(), restToggle, keysFor('rest'))}
                  {/if}
                  {#if graceOnly}
                    {@render menuToggle(m.ctx_grace(), grace, true)}
                    {@render menuToggle(m.ctx_grace_slash(), slashGraces, marked.grace_slash)}
                  {/if}
                  {#if onlyCurves}
                    {@render menuItem(m.ctx_curve_flip(), turn, keysFor('stem'))}
                    {@render menuItem(m.ctx_curve_auto(), autoStem, keysFor('stemAuto'))}
                  {/if}
                  {#if topGroup && (midGroup || contextTextHit)}
                    <ContextMenu.Separator class="menu-separator" />
                  {/if}
                  {#if notes.length > 0 || onlyOrnaments}
                    {@render menuItem(m.ctx_sharp(), () => accidental('Sharp'), keysFor('sharp'))}
                    {@render menuItem(m.ctx_flat(), () => accidental('Flat'), keysFor('flat'))}
                    {@render menuItem(m.ctx_natural(), () => accidental('Natural'), keysFor('natural'))}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_quarter_tones()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        <!-- The key names an amount, so it stands by the sign it
                             gives. Asked only while this menu is open. -->
                        {@const keyed = keyedSigns()}
                        {#each QUARTER_SIGNS as group, at (at)}
                          {#if at > 0}
                            <ContextMenu.Separator class="menu-separator" />
                          {/if}
                          {#each group as [sign, label, action] (sign)}
                            {@render menuItem(label(), () => accidental(sign), keyed.includes(sign) ? keysFor(action) : [])}
                          {/each}
                        {/each}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  {#if canDot}
                    {@render menuItem(m.ctx_dot(), dot, keysFor('dot'))}
                    {@render menuToggle(m.ctx_double_dot(), doubleDot, marked.double_dot)}
                    {#if !heldBars}
                      {@render menuItem(marked.tuplet ? m.ctx_tuplet_off() : m.ctx_triplet(), tuplet, keysFor('tuplet'))}
                      {#if canTupletOther}
                        {@render menuItem(m.ctx_tuplet(), openTuplet, keysFor('tupletOther'))}
                      {/if}
                    {/if}
                  {/if}
                  {#if chords.length > 0}
                    <!-- A held line stands on its chord, and Flip is the line's then. -->
                    {#if !flipsLines}
                      {@render menuItem(m.ctx_stem_flip(), turn, keysFor('stem'))}
                      {@render menuItem(m.ctx_stem_auto(), autoStem, keysFor('stemAuto'))}
                    {/if}
                    <!-- The menu is long already, so the beam items share a
                         submenu, and they and the staff items stand only
                         where they do something. -->
                    {@const beamToggles = engine?.beamToggle(pickedIds)}
                    {@const secondaryBroken = engine?.secondaryBeamBroken(pickedIds)}
                    {@const flat = engine?.flatBeam(pickedIds)}
                    {@const beamsWritten = engine?.beamAuto(pickedIds)}
                    {#if beamToggles || secondaryBroken !== undefined || flat !== undefined || beamsWritten}
                      <ContextMenu.Sub>
                        <ContextMenu.SubTrigger class="menu-item">
                          <span>{m.ctx_beams()}</span>
                          <Icon name="right" size={14} />
                        </ContextMenu.SubTrigger>
                        <ContextMenu.SubContent class="menu">
                          {#if beamToggles}
                            {@render menuItem(m.ctx_beam(), beam, keysFor('beam'))}
                          {/if}
                          {#if secondaryBroken !== undefined}
                            {@render menuToggle(m.ctx_beam_secondary(), secondaryBeam, secondaryBroken)}
                          {/if}
                          {#if flat !== undefined}
                            {@render menuToggle(m.ctx_beam_flat(), flatBeam, flat, keysFor('flatBeam'))}
                          {/if}
                          {#if beamsWritten}
                            {@render menuItem(m.ctx_beam_auto(), autoBeam, keysFor('beamAuto'))}
                          {/if}
                        </ContextMenu.SubContent>
                      </ContextMenu.Sub>
                    {/if}
                    {#if engine?.crossesStaff(pickedIds, false)}
                      {@render menuItem(m.ctx_staff_up(), () => crossStaff(false), keysFor('staffUp'))}
                    {/if}
                    {#if engine?.crossesStaff(pickedIds, true)}
                      {@render menuItem(m.ctx_staff_down(), () => crossStaff(true), keysFor('staffDown'))}
                    {/if}
                    {@render menuItem(m.ctx_tie(), tie, keysFor('tie'))}
                    {@render menuItem(m.ctx_slur(), slur, keysFor('slur'))}
                  {/if}
                  {#if notes.length > 0}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_notehead()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        <ContextMenu.RadioGroup
                          value={currentHead ?? ''}
                          onValueChange={(chosen: string) => {
                            if (chosen) setTimeout(() => setHead(chosen as NoteheadShape));
                          }}
                        >
                          {#each HEADS as head (head)}
                            <ContextMenu.RadioItem value={head} class="menu-item">
                              {#snippet children({ checked })}
                                <span>{headName(head)}</span>
                                {#if checked}<Icon name="check" size={14} />{/if}
                              {/snippet}
                            </ContextMenu.RadioItem>
                          {/each}
                        </ContextMenu.RadioGroup>
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  {#if chords.length > 0 || holding.rests.length > 0}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_dynamic()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        <!-- An unlisted dynamic ticks nothing. The ticked choice still acts:
                             None is ticked where only later notes have a dynamic. -->
                        <ContextMenu.RadioGroup value={marked.dynamic ?? 'none'}>
                          {#each dynamicChoices as [value, label] (value)}
                            <ContextMenu.RadioItem
                              {value}
                              class="menu-item"
                              onSelect={() => setTimeout(() => setDynamic(value))}
                            >
                              {#snippet children({ checked })}
                                <span>{label}</span>
                                {#if checked}<Icon name="check" size={14} />{/if}
                              {/snippet}
                            </ContextMenu.RadioItem>
                          {/each}
                        </ContextMenu.RadioGroup>
                        {@render menuItem(m.dynamic_other(), () => openText(null, 'Dynamic'))}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  <!-- Outside the block above: a line held alone has no notes. -->
                  {#if hasLines}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_lines()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        {#if hasHairpins}
                          {@render menuItem(m.ctx_crescendo(), () => hairpin('Crescendo'), keysFor('crescendo'))}
                          {@render menuItem(m.ctx_diminuendo(), () => hairpin('Diminuendo'), keysFor('diminuendo'))}
                        {/if}
                        {#each lineRows as group, at (group[0][0])}
                          {#if hasHairpins || at > 0}
                            <ContextMenu.Separator class="menu-separator" />
                          {/if}
                          {#each group as [kind, label, ticked] (kind)}
                            {@render menuToggle(label, () => toggleLine(kind), ticked)}
                          {/each}
                        {/each}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  {#if placeMarks}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_text_signs()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        {@render menuItem(m.ctx_text(), openText, keysFor('text'))}
                        {@render menuItem(m.ctx_tempo(), openTempo, keysFor('tempo'))}
                        {#if lyricsStart}
                          {@render menuItem(m.ctx_lyrics(), () => {
                            if (lyricsStart) typeAlong(lyricsStart);
                          }, keysFor('lyrics'))}
                        {/if}
                        {#if chordNamesStart}
                          {@render menuItem(m.ctx_chord_names(), () => {
                            if (chordNamesStart) typeAlong(chordNamesStart);
                          }, keysFor('chordNames'))}
                        {/if}
                        <ContextMenu.Separator class="menu-separator" />
                        {#each rehearsalChoices as [style, label] (style)}
                          {@render menuToggle(label, () => setMark({ Rehearsal: style }), placeMarks.rehearsal === style)}
                        {/each}
                        <ContextMenu.Separator class="menu-separator" />
                        {#each repeatChoices as [sign, label] (sign)}
                          {@render menuToggle(label, () => setMark({ Repeat: sign }), placeMarks.repeats.includes(sign))}
                        {/each}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  {#if chords.length > 0}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_articulation()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        {#each articulationChoices as [mark, label] (mark)}
                          {@render menuToggle(label, () => articulate(mark), marked.articulations.includes(mark))}
                        {/each}
                        <ContextMenu.Separator class="menu-separator" />
                        {@render menuToggle(m.ctx_breath(), breath, marked.breath)}
                        {@render chordMarkToggles([[caesura, m.articulation_caesura()]])}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_more_articulations()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        {#each moreArticulationChoices as group, at (at)}
                          {#if at > 0}
                            <ContextMenu.Separator class="menu-separator" />
                          {/if}
                          {#each group as [mark, label] (label)}
                            {@render menuToggle(label, () => articulate(mark), tickedMore.has(JSON.stringify(mark)))}
                          {/each}
                        {/each}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_ornaments()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        {@render chordMarkToggles(ornamentChoices)}
                        {#if marked.arpeggio}
                          <ContextMenu.Separator class="menu-separator" />
                          {@render chordMarkToggles(arpeggioChoices)}
                        {/if}
                        <ContextMenu.Separator class="menu-separator" />
                        {@render chordMarkToggles(tremoloChoices)}
                        {#if marked.tremolo_pair}
                          <ContextMenu.Separator class="menu-separator" />
                          {#each tremoloPairChoices as [strokes, label] (strokes)}
                            {@render menuToggle(label, () => tremoloPair(strokes), marked.tremolo_pair_strokes === strokes)}
                          {/each}
                        {/if}
                        {#if !heldBars}
                          <ContextMenu.Separator class="menu-separator" />
                          {@render menuToggle(m.ctx_grace(), grace, false, keysFor('grace'))}
                        {/if}
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  <!-- A rest can be a cue too, and hold a fermata. -->
                  {#if chords.length > 0 || holding.rests.length > 0}
                    {@render menuToggle(m.ctx_fermata(), fermata, marked.fermata)}
                    {@render menuToggle(m.ctx_cue(), cue, marked.cue)}
                    {@render menuToggle(m.ctx_hide(), hide, marked.hidden, keysFor('hide'))}
                    {#if canRestAuto}
                      {@render menuItem(m.ctx_rest_auto(), restAuto, keysFor('restAuto'))}
                    {/if}
                  {/if}
                  {#if notes.length > 0 && chords.length > 0}
                    <ContextMenu.Sub>
                      <ContextMenu.SubTrigger class="menu-item">
                        <span>{m.ctx_fingering()}</span>
                        <Icon name="right" size={14} />
                      </ContextMenu.SubTrigger>
                      <ContextMenu.SubContent class="menu">
                        <ContextMenu.RadioGroup
                          value={currentFinger}
                          onValueChange={(chosen: string) => {
                            if (chosen) setTimeout(() => setFinger(chosen));
                          }}
                        >
                          {#each fingerChoices as [value, label] (value)}
                            <ContextMenu.RadioItem {value} class="menu-item">
                              {#snippet children({ checked })}
                                <span>{label}</span>
                                {#if checked}<Icon name="check" size={14} />{/if}
                              {/snippet}
                            </ContextMenu.RadioItem>
                          {/each}
                        </ContextMenu.RadioGroup>
                      </ContextMenu.SubContent>
                    </ContextMenu.Sub>
                  {/if}
                  {#if clefHere}
                    {@render menuChoices(m.ctx_clef(), clefChoices, clefKey(clefHere.clef), (name) =>
                      changeClefHere(PITCHED_CLEFS[name]),
                    )}
                  {/if}
                  {#if contextTextHit}
                    {@render menuItem(m.ctx_edit_text(), () => {
                      if (contextPoint) openAt(contextPoint.x, contextPoint.y);
                    })}
                  {/if}
                  {#if picks.some((pick) => pick.role === 'PartName')}
                    {@render menuItem(m.menu_instruments(), toggleParts)}
                  {/if}
                  {#if topGroup || midGroup || contextTextHit}
                    <ContextMenu.Separator class="menu-separator" />
                  {/if}
                  {@render menuItem(m.menu_file_info(), openInfo, keysFor('fileInfo'))}
                </ContextMenu.Content>
              </ContextMenu.Portal>
            </ContextMenu.Root>
          {/if}
        {#if typing}
          <!-- A real input, so the browser runs the IME and puts its candidate
               window beside the caret rather than beside the page. -->
          <input
            bind:value={typing.text}
            class="typing"
            spellcheck="false"
            size={Math.max(typing.text.length, 4)}
            style:left="{typing.left}px"
            style:top="{typing.top}px"
            style:transform={typing.shift}
            style:font={typing.font}
            style:text-align={typing.align}
            onkeydown={typing_key}
            onblur={commit}
          />
        {/if}
        {#if along && fieldBox}
          <!-- One element from the first note to the last, so that the input
               method stays on. Its value is written by `put`. -->
          {#key along.run}
            <input
              bind:this={field}
              class="typing along"
              aria-label={'Syllable' in along.at ? m.ctx_lyrics() : m.ctx_chord_names()}
              spellcheck="false"
              autocomplete="off"
              autocapitalize="off"
              autocorrect="off"
              style:left="{fieldBox.left}px"
              style:top="{fieldBox.top}px"
              style:width="{fieldBox.width}px"
              style:height="{fieldBox.height}px"
              style:line-height="{fieldBox.height}px"
              style:font={fieldBox.font}
              style:text-align={fieldBox.align}
              onkeydown={alongKey}
              onbeforeinput={alongHistory}
              oninput={alongInput}
              oncompositionend={alongChanged}
              onpaste={alongPaste}
              onblur={alongBlurred}
            />
          {/key}
        {/if}
        </div>
      </main>
      {#if engine}
        <ToolPalette
          {entering}
          lengths={settingLengths}
          value={markedValue}
          next={shownValue}
          {voice}
          {entryMode}
          {rests}
          {gracing}
          canAccidental={notes.length > 0}
          {canDot}
          onmode={mode}
          onlengths={startLengths}
          onvalue={paletteValue}
          onvoice={chooseVoice}
          onentrymode={chooseEntryMode}
          onrests={chooseRests}
          ongracing={chooseGracing}
          onaccidental={accidental}
          ondot={dot}
        />
      {/if}
    </div>
    {#if partsOpen && engine}
      <!-- Afresh for another document, which may use the same ids. -->
      {#key engine}
        <InstrumentPanel
          rows={partRows}
          selected={selectedPart}
          onedit={editParts}
          onrename={renamePart}
          onselect={(part) => (touched = part)}
          onclose={toggleParts}
        />
      {/key}
    {/if}
    <StatusBar {status} {hints} />
  </div>
  <!-- It lists what the engine offers, so it waits for the engine. -->
  {#if formatList.length > 0}
    <NewScoreDialog bind:open={creating} {names} oncreate={create} />
  {/if}
  {#if editingInfo}
    <FileInfoDialog bind:open={infoOpen} info={editingInfo} oninfo={applyInfo} />
  {/if}
  <LayoutDialog
    bind:open={layoutOpen}
    settings={editingLayout}
    label={viewLabel(view)}
    onapply={applyLayout}
  />
  <VersionNoticeDialog
    bind:open={versionOpen}
    kind={versionKind}
    onsave={() => {
      olderConfirmed = true;
      save();
    }}
  />
  <PdfExportDialog bind:open={pdfOpen} onexport={writePdf} />
  <TimeSignatureDialog bind:open={timeOpen} time={timeAsked?.time ?? null} onapply={applyTime} />
  <InstrumentDialog
    bind:open={instrumentOpen}
    current={instrumentAsked?.current ?? null}
    onchoose={applyInstrument}
  />
  <EndingDialog bind:open={endingOpen} held={endingAsked?.numbers ?? null} onapply={applyEnding} />
  <KeyDialog bind:open={keyOpen} signs={keyAsked?.signs ?? ''} onapply={applyKey} />
  <TupletDialog bind:open={tupletOpen} first={tupletAsked?.had ?? null} onapply={applyTuplet} />
  <TextDialog bind:open={textOpen} held={textAsked?.held ?? null} onapply={applyText} />
  <TempoDialog bind:open={tempoOpen} held={tempoAsked?.held ?? null} onapply={applyTempo} />
  {#if recovering}
    <RecoveryDialog
      bind:open={recoverOpen}
      name={recovering.name}
      onrestore={restore}
      ondiscard={discardRecovered}
      onlater={keepRecovered}
    />
  {/if}
  <MidiImportDialog
    bind:open={midiOpen}
    mapping={mappingRows}
    onimport={importMidiFile}
    onquant={openQuantisation}
    onmapping={() => (mappingOpen = true)}
  />
  <TrackMappingDialog
    bind:open={mappingOpen}
    summary={midiFileSummary}
    rows={mappingRows}
    onrows={(rows) => (mappingRows = rows)}
    nested={midiOpen}
  />
  {#if quantSettings}
    <QuantisationDialog
      bind:open={quantOpen}
      settings={quantSettings}
      onsettings={applyQuantisation}
      nested={midiOpen}
    />
  {/if}
</Tooltip.Provider>

<style>
  .hidden {
    display: none;
  }

  .app {
    display: grid;
    grid-template-rows: auto minmax(0, 1fr) auto;
    height: 100vh;
  }

  /* A second column for the panel of instruments, beside the page. A narrower
     window has the panel over the page instead. */
  @media (min-width: 720px) {
    .app {
      grid-template-columns: 1fr auto;
    }

    .app > :global(.bar),
    .app > :global(footer) {
      grid-column: 1 / -1;
    }
  }

  /* The palette floats over the page and stays put while the page scrolls. */
  .workspace {
    grid-area: 2 / 1;
    position: relative;
    overflow: hidden;
  }

  main {
    height: 100%;
    box-sizing: border-box;
    overflow: auto;
    display: flex;
    align-items: flex-start;
    padding: 28px 24px 48px;
    background-color: var(--work);
    background-image: radial-gradient(var(--dot) 1px, transparent 1px);
    background-size: 20px 20px;
    background-attachment: local;
  }

  /* The editor is positioned against the page, so the two move together. */
  .sheet {
    position: relative;
    /* Centred by its margins rather than by the container, so a page wider
       than the window overflows to the right, where it can be scrolled to. */
    margin-inline: auto;
  }

  .typing {
    position: absolute;
    margin: 0;
    padding: 0;
    border: none;
    outline: 1px solid var(--selected);
    background: var(--paper);
    color: var(--selected);
    line-height: 1;
  }

  /* Room kept around the field where it is scrolled to. */
  .along {
    scroll-margin: 2em 4em;
  }

  /* Light enough to read the text through, which is drawn in the same hue. */
  .along::selection {
    background: color-mix(in oklch, var(--selected) 25%, transparent);
  }
</style>
