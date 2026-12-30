# Page layout

How a score is placed on the paper, and the command-line flags that change it.
All of it is one value, `EngraveOptions`, in `otofu-engrave`. Anything a flag
does not set follows the built-in style. A `.otofu` document is engraved with
the settings it holds, and a flag changes only the setting it names.

```sh
cargo run -p otofu-cli -- render score.musicxml -o score.pdf \
  --paper a4 --staff-size 1.75 --margin 20 --systems-per-page 5
```

## Units

Everything is laid out in **staff spaces** (the distance between two adjacent
staff lines), with the origin at the top-left of the page and `y` growing
downwards. Physical size enters only on a page: the page size in millimetres
and the size of one staff space. A backend converts to points or pixels at the
end. SMuFL font metadata is also defined in staff spaces; one em of a music font
is four staff spaces.

## Vertical spacing

`EngraveOptions` groups the paper and its margins, the staff size, and how
staves and systems stack. The vertical gaps form a hierarchy: two staves of one
instrument, two instruments of one family, two families, two systems. A page is
filled by spreading the height left over between its systems, up to a ceiling.

A page is filled and divided by its ink (ledger lines, dynamics) rather than by
its last staff line. The top margin is the exception: it fixes where the first
staff line goes, so the staff sits at the same height on every page. Two systems
keep clear only of ink over the same part of the line, and never come closer
than the system gap.

When filling by ink would cost the score a page, two steps run in order, each
only if it keeps the original page count:

1. Close the gaps between staves and between systems, down to floors in staff
   spaces. A gap the style already sets below its floor is left as it is.
   `--least-gaps STAFF,PART,GROUP,SYSTEM` sets the floors (default
   `4.5,6.5,7.7,7.7`).
2. Draw the whole score a little smaller, down to a floor the style sets.

`--no-shrink` turns both off. An imported score keeps the distances its file
sets between staves and systems.

## Horizontal spacing

Spacing grows with the logarithm of a note's duration. A quarter gets 3.5 staff
spaces and each doubling of the note value multiplies that by the golden ratio:
an eighth is 2.16, a sixteenth 1.34, a half 5.66. The number of measures in a
system follows from that.

Each staff, and each verse of lyrics, keeps clear only of its own ink. A system
may close below its natural spacing, down to 0.65 of it, to take one more
measure; ink never moves closer than it would at natural spacing.

Flags that turn these off:

| Flag | Effect |
| --- | --- |
| `--clearance all-staves` | Each column clears the ink of every staff and lyric line together |
| `--least-stretch 1` | A system never compresses below natural spacing |
| `--system-breaks own` | Fill each system with as many measures as fit, ignoring the score's breaks |

## Layout read from the source file

A MusicXML file that breaks its own systems keeps those breaks, which become
the score's. The music between two breaks is one system where it fits the line.
Where it does not, it fills one system after another as a score without breaks
does, so that a break moves as few measures as it can. The last two of those
systems are evened out only where the break cut the last one short: the measure
after the break would still have fitted on it, and it fills less than 0.6 of the
line. The systems after the last break are left as they fill.

A score can also hold a measure on the system of the one before, as the editors'
Keep on One System does. Where every measure after the first is held so, between two breaks or a break and an end of
the score, those measures are one system if they fit at 0.5 of their natural
spacing (or at the `--least-stretch` floor, where that is lower), and are divided
as above where they do not. A gathered multi-measure rest counts by its first
measure. Such a mark anywhere else has no effect.

A page break starts a system and a page: the page before it ends there, however
much room it has left, and the packing and shrinking above never move a system
across it. The music of a source with page breaks is made smaller, down to the
style's floor, where that keeps the score on as many pages as the source had. A
page break added in Otofu asks for a page more instead, and with no page break
left the source's page count no longer counts.

`--system-breaks own` ignores page breaks together with system breaks;
`--system-breaks written`, the default, follows them. A saved document never
holds `own`: `otofu save --system-breaks own` removes the breaks and page staff
sizes from the score it writes, as `--no-source-layout` does for a source file.

The following are also read from the source:

- page size, margins, staff size, lyric size and font, words size
- staff and system distances, first-system indent, verse positions, line widths
- grace-note size, measure-number choice (read from the first part)
- a `<staff-size>` that every staff gives in its first measure; the distances
  between staves, systems and parts scale with it
- a `<staff-size>` that every staff restates where a source page opens: that
  page and the ones after it are drawn at that size, relative to the first
  page's. This holds only while the score's breaks are followed
  (`--system-breaks own` and part views draw every page at one size), and
  `--staff-size` scales every page together
- mirrored margins: even pages take their own left margin and keep the odd
  pages' line width

Not read: a staff size that differs between staves, and margins that differ
between pages in more than the left side.

The source's lyric font is used only if its family is among the text fonts in
the asset directory; otherwise lyrics use the document's text fonts.

`--no-source-layout` ignores all of the above. It has no effect on a `.otofu`
document, which has no source file.

## Part and group names

A part's name stands outside any group symbols beside its staves, and a
family's name outside the part names it holds. Families at one nesting level
share a column. Names are written in full on the first system and abbreviated
after it. The system indent is measured from the names, so a long name widens
the indent.

Where a part
[changes instrument](web-editor.md#changing-the-instrument-inside-a-piece) and
prints a short name, a later system that starts under the change prints the short
name of the instrument that plays there. The indent of the later systems takes
the widest of these names.

## A part on its own

One part can be engraved by itself: the editor's part view, `otofu render
--part`, and a part's PDF and MusicXML. It is a view of the same score, laid
out on its own page settings. Unless the part has settings of its own, they
are the score's, changed only where a full score sets something for its own
sake:

- the part alone is engraved, and silent stretches gather into multi-measure
  rests;
- the marks for the whole score that other parts hold are repeated on its top
  staff (see "Marks for the whole score" below);
- the part's name is printed at the top left of the first page, set like the
  names beside the staves (flats and sharps as music glyphs) and fitted to at
  most a third of the text block beside a title, instead of beside the first
  system;
- the score's system and page breaks are not followed: a part has its own.
  The source's hidden staves are not followed either, so a piano part keeps
  both its staves;
- the staff is not smaller than the default 1.75 mm.

Paper, orientation, margins, fonts, lyric and line styles, spacing and
measure numbers are the score's. A part named only by its players' numbers is
headed with its group's name first ("Horns in F 1 2").

### Marks for the whole score

Tempo and rehearsal marks and repeat signs are written once, usually over the
top staff of the score, and every part shows them. They are repeated as the
part is engraved or written out; the document holds each only once.

- Repeated: rehearsal marks, metronome marks with their words, segno and coda
  from any staff of another part; from the score's top staff only, tempo words
  (bold and upright), tempo alterations such as "rit." (italic, set above) and
  the words of repeats such as "D.C. al Fine". A bold "Solo" lower down is
  therefore not repeated, and nor are words that open dashes or a bracket,
  except italic ones above the staff that name a gradual change of tempo
  ("rit.", "accel."): from the top staff those are repeated without the line.
  A guitar position in bold ("VII", a Roman numeral from II to XIX) is no
  tempo, and italic words that name a technique or a manner of playing ("pizz.",
  "arco", "div.", "unis.", "sim.", "dolce", "espressivo" and the others the
  model lists) are no alteration of one.
- A mark the part already has is left out: a rehearsal or metronome mark at the
  same moment, a segno or coda in the same bar, or the same words in the same
  bar, in any style and either case. What several other parts hold comes once.
- Each stands at its moment of the bar, whatever the part has there, so repeat
  words still end at the barline. A part whose top staff has nothing written in
  that bar gets no mark.
- A gathered rest stops before a bar with a mark, as it does for the part's own
  marks. Where a mark other than a dynamic falls after the start of its bar,
  the rest stops after that bar too, so that a "Fine" stands at the end of the
  bar it ends.

Changing a part's page layout in the editor saves a settings entry for that
part in the document. From then on the part no longer follows changes to the
score's settings; only undoing that change makes it follow them again. A
part with no entry follows the score as the score changes.

`otofu render`, `otofu export`, and `otofu inspect` with `--widths` or
`--overlaps` take `--part ID`, the source id that `otofu inspect` lists, such as `P2`. On a
`.otofu` document they use the part's saved settings, else the derived ones.
A layout flag such as `--paper` or `--staff-size` is applied on top of either,
so an explicit flag wins. `otofu export --part` writes the part alone, with
its source id and without the score's groups. The file holds the part's own
breaks, which are its score's breaks when it is opened again.

```sh
cargo run -p otofu-cli -- render score.musicxml --part P2 -o violin.pdf
```

## Text fonts

A score whose text is plain ASCII renders without any text font, in one of the
PDF standard fonts. By default Source Serif 4 sets Latin text and Source Han
Serif JP sets Japanese; Overused Grotesk and Source Han Sans JP are fetched for
a sans setting. `--text-font` names the families to try, in order, and matches
them against the fonts in the asset directory, so any other font placed there
can be used by name.
