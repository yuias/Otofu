# Quick start

From an empty page to a printed score, and which setting to change for what.
[日本語版](quick-start.ja.md)

The browser editor and the desktop app work the same way unless this page says
otherwise. ⌘ is the Command key on a Mac; use Ctrl on Windows and Linux. Every
command and key is described in [web-editor.md](web-editor.md).

## 1. Open or make a score

| You have | Do this |
| --- | --- |
| nothing yet | **File › New…**: pick an ensemble, or **Choose instruments…** to put one together |
| a MusicXML file, as most notation programs export | **File › Open…** |
| a MIDI file | **File › Open…**, then choose how to read it: see [MIDI files](#midi-files) |
| a Finale `.musx` file | **File › Open…** in the packaged desktop app. If your editor does not offer `.musx` files, export MusicXML from Finale |

Add, remove or reorder instruments later with **File › Instruments…**. The title
and composer are in **File › File Info…**.

To give only some bars to another instrument, as when a flute player takes the
piccolo, select the bars, right-click and choose **Change Instrument…**. Each
change then has a row in the panel of instruments, such as "From measure 17",
where you can choose again or take it off. See
[Changing the instrument inside a piece](web-editor.md#changing-the-instrument-inside-a-piece).

## 2. Enter notes

1. Press `E` to enter notes. The palette at the left shows the chosen value.
2. Press a digit for the value: `1` whole, `2` half, `4` quarter, `8` eighth, `6`
   sixteenth, `3` thirty-second.
3. Click on the staff.
4. Press Escape to go back to selecting.

| Key | What it does |
| --- | --- |
| `0` | enters a rest |
| `.` | dots the note |
| `T` / `S` | tie / slur |
| `\` (on a Japanese keyboard the `]` key; the browser takes `¥` and `ろ` too) | makes the beam level, or slopes it again |
| `9` | starts a triplet with the note just entered |
| `=` `-` `N` (on a Japanese keyboard the sharp is the `^` key) | sharp, flat, natural |
| Alt+`=` / Alt+`-` (Option on a Mac), with Shift | a quarter tone sharp / flat, three quarters |
| ↑ ↓, with Shift | moves the note by a step, by an octave |
| Shift+click | adds a note to a chord |
| `X` / Shift+`X` | text / tempo mark |
| `V` / `K` | lyrics / chord names, typed along the notes |
| ⌘Z | undo |

Everything else is in the menu that a right-click opens. Select notes for
dynamics, articulations and lines. Click a staff line to select its bar, and
Shift+click to select more, for the clef, key, time signature, repeats, barlines
and line breaks.

### Which way to enter

| You want to | Use |
| --- | --- |
| write new music, or put something in between | **Insert** (the default): later notes move on |
| correct notes and leave the rest where it is | **Overwrite**: press `I` while entering, or Alt+click (Option on a Mac) for one note |
| play the pitches first and set the rhythm after | play at one value, then press `M` and one digit for each note |
| use a MIDI keyboard | desktop app: connect it and press `E`. Browser: turn on **MIDI › Use MIDI Keyboard** first (not in Safari) |
| write two voices on one staff | choose the voice in the palette before you enter |

## 3. Set the page

**File › Page Layout…** changes the view shown. While a part is shown it changes
that part alone, which from then on no longer follows the score's settings.

| You want | Change |
| --- | --- |
| fewer pages | a smaller **Staff space**: 1.5 instead of 1.75 mm. Larger **Paper** helps too, smaller margins only a little |
| notes that are easier to read | a larger **Staff space**, such as 2 mm. The score may take more pages |
| fewer pages for many instruments that often rest | [a flag of the command line](#settings-only-the-command-line-has) |
| room for binding or notes in pencil | larger **Margins** |

The staff space is the distance between two lines of a staff, so a staff is four
times as high.

To choose where lines and pages start, select bars, right-click and open
**Layout**:

| You want | Choose |
| --- | --- |
| a line or page to start at this bar | **System Break** (Enter) or **Page Break** (⌘Enter) |
| the same number of bars on every line | ⌘A, then **Measures per System** |
| one more bar on the line before | **Move to Previous System** (↑) |
| Otofu to decide again | ⌘A, then **Remove Breaks** |

An imported score keeps the line breaks of its file. If the lines look too
empty or too full after you change the paper or the staff space, remove the
breaks.

To print a part, choose it in the picker beside the file name. Print and export
then write that part alone.

## 4. Save, print and export

| You want to | Do this |
| --- | --- |
| go on editing later | desktop app: **File › Save**. Browser: **File › Save a copy**, which downloads a `.otofu` file |
| print | **File › Print…** |
| send or read it on a screen | **File › Export › PDF…**, **For screen (RGB)** |
| give it to a print shop | **File › Export › PDF…**, **For print (CMYK)**. If the shop asks for them, set **Bleed**, often 3 mm, and **Crop marks** |
| open it in another notation program | **File › Export › MusicXML…** |

The browser does not save by itself. It keeps a recovery copy of unsaved changes
and offers it when you next open the editor, but download the file to be sure of
it.

## MIDI files

A MIDI file holds when keys were pressed, not how the music is written, so the
result depends on these settings. They are used while the file is read: to try
others, open the file again.

In **Import MIDI File Options**:

| The file | Choose |
| --- | --- |
| has one track for each instrument | **Tracks Become Staves** (the default) |
| is a piano piece | **Set Track-to-Staff List**, **Select…**, **Piano grand staff** |
| has everything on one track, on several channels | **Channels Become Staves** |
| comes out in the wrong key | **Infer from the File**, or **Set Key Signature** |
| has drums | **Create Percussion Staves** (off by default) |

In **Quant Settings…**, or **MIDI › Quantization Settings…**:

| The result | Change |
| --- | --- |
| has many tiny notes and rests | **Smallest Note Value** to an eighth |
| writes fast notes too long | **Smallest Note Value** to a thirty-second |
| has triplets that are not in the music | **No Tuplets** |
| cuts off held notes under a moving part | turn on **Include Voice Two** |

If the dialog no longer appears, use **MIDI › Import MIDI File…**. All options
and defaults are in [midi-import.md](midi-import.md).

## Settings of the editor

These change the editor, not the scores you have.

| You want | Browser | Desktop app |
| --- | --- | --- |
| instrument names in another language than the menus | **View › Instrument names** | Settings › **Instrument names** |
| a whiter or warmer page on the screen | **View › Paper colour** | the same |
| quarter tones written with arrows, not Stein-Zimmermann signs | **View › Quarter tone signs** | Settings › **Quarter tone signs** |
| light or dark windows | follows the system | Settings › **Appearance** |
| menus in another language | follows the browser | Settings › **Language** |
| no sound while entering notes | has no sound | Settings › **Play notes while editing** (macOS) |

Settings is in the application menu on a Mac, and **Edit › Preferences…**
on Windows. The language of instrument names is used for new scores. A part added
to a score follows the names that are already there. A score that already
prints one kind of quarter-tone sign keeps to it, whatever the setting says.

The desktop app on a Mac also plays the score: press Space. The button beside
the speed sets the sound and volume of each part. See
[playback.md](playback.md).

## Settings only the command line has

Set these with `otofu save`, which keeps them in the document. Save and close the
score in the editor first, and open it again afterwards:

```sh
otofu save score.otofu -o score.otofu --hide-empty-staves always
```

| You want | Flag |
| --- | --- |
| no staves for instruments that rest through a whole line | `--hide-empty-staves always` |
| at most so many systems on a page | `--systems-per-page 4` |
| the last line stretched to the full width | `--justify-last` |
| a source file without its own page settings and breaks | `--no-source-layout`, when you save it from the source file |

`otofu help save` lists the rest, and [page-layout.md](page-layout.md) explains
them.
