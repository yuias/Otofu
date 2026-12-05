# The save format and its versions

A `.otofu` file is the score and its engrave settings, serialised with `serde`
straight from the types in `otofu-model` and `EngraveOptions`. There is no
second description of the format, so a change to those types is a change to the
format. The `version` number at the top of the file is what keeps old files
openable and tells a build when a file is newer than it understands.

All version handling lives in `crates/otofu-document/src/lib.rs`. Nothing
downstream looks at the number: it gets a `Document` whose `version` is always
this build's `VERSION`, plus an `Origin` that says which version the file was.

## The file around the JSON

`Document::to_file` writes compact JSON inside a zstd frame; `zstd -d -c
score.otofu` gives the JSON back. `Document::file_text` undoes it, and reads a
file that does not start with zstd's magic number as plain JSON, which is how
files saved before compression open. The compression is a layer around the
document, not part of its format, so changing it needs no new version.
Decompressed text over 256 MiB is refused (`Undecodable`), as is a file that is
neither (`NotText`).

## What reading does

| The file is | Origin | What happens |
| --- | --- | --- |
| This version | `Current` | Read as is. |
| Older | `Older { version }` | Migrated step by step to this version, with no prompt. |
| Newer | `Newer { version }` | Read as far as this build can. Not refused. |
| Not an Otofu document | none | Refused: `NotADocument` if it carries no version, `Malformed` if it is not JSON. |

Saving always writes this build's `VERSION`, whatever the file was.

The origin is kept next to the document, never in the file. The front ends use
it to tell the user:

- The editor shows a dialog when a newer document is opened, and asks before
  the first save of an older one, because the saved file may not open correctly
  in older versions of Otofu.
- `otofu lint` and `otofu fix` print a warning on stderr for a newer file.
  `otofu fix` prints one when it writes a file that was older.

`Document::read` does the version work and does not lint, for `otofu lint` and
`otofu fix`, which exist to look at a broken score. `Document::open` adds the
checks an engraver needs, and `Document::from_json` is `open` without the
origin.

## Migrating an older file

`STEPS[n - 1]` rewrites a version-`n` document into version `n + 1`'s shape.
Reading runs every step from the file's version up to the current one. A step
is a `fn(&mut serde_json::Value)`. It works on the JSON and never on model
types, because the shape it reads is one the current types no longer describe.

The array's length is tied to `VERSION`, so raising `VERSION` without adding a
step does not compile.

## Reading a newer file

A newer file may use fields, variants and shapes this build has never seen.
Reading it deserialises the document and, each time that fails at some place in
the JSON, leaves that place out and tries again. A failure that cannot be left
out without losing music stops the read with `DocumentError::Unreadable`, whose
message gives a JSON Pointer to the spot.

Unknown fields are ignored by `serde`, so they never fail a read. They are also
not reported, which is why Otofu does not list what was left out; the user is
only warned that something may have been.

After the read, `Document::open` runs `repair` on the score. A dropped note can
leave a tie ending on a note that is gone, or a chord with no notes, and
refusing that would contradict reading it as far as possible.

What the rules do with the last token of the failing path:

- **A path that does not resolve in the value** is `Unreadable`.
- **A key naming a structural list** (`parts`, `staves`, `measures`, `voices`
  or `events` under `/score`), **or a measure's `time`**, is `Unreadable`.
  Removing it would succeed, because those fields have defaults, and would
  silently empty a part, staff, measure or voice, or give the measure another
  metre.
- **An index in a structural list** is `Unreadable` at that element. Dropping a
  part, staff, measure, voice or event changes bar lengths and staff
  alignment, which is losing music rather than a marking.
- **An index in a list of markings** removes that element. These are the lists
  under `/score` named `notes`, `graces`, `directions`, `articulations`,
  `lyrics`, `degrees` and `spanners`, and the list `/score/groups`.
- **An index in any other list** (a `Beats` pair, the groups of a time
  signature, anything under `/options` or `/part_layouts`) treats the list as
  one value: the index is dropped and the list's own key is decided again.
  `/part_layouts` holds settings, not music, so an unreadable setting inside
  an entry falls back to its default as one under `/options` does, and an
  entry that fails as a whole drops the list.
- **Any other key**, a field name or an enum variant, is removed from its
  object. A field with a serde default then takes it. A field without one
  fails again at the parent, so the removal moves outward until it reaches
  something that may be left out, a structural element, or the root.
- **The root** is `Unreadable`.

So a newer file opens, with the warning, when what this build cannot read is:

- a chord-name kind, articulation, ornament, notehead or settings value, in
  the score's settings or in a part's own (`part_layouts`);
- a barline, which falls back to the regular one;
- a clef or key signature, which falls back to the one in force before. Pitches
  and printed accidentals are stored on the notes, so only the drawn signature
  changes;
- a transposition, which falls back to concert pitch.

It is `Unreadable`, with the pointer in the error, when it is:

- an event kind;
- a metre;
- a reshaped field that a measure, staff, part or event cannot do without, such
  as a chord's `duration`.

A newer file with many unreadable items costs one full deserialisation for each
item plus one. That is accepted: newer files are rare.

## Changing the format

This applies to any change to the JSON a document is written as (`Document::to_json`; `Document::to_file` writes the same fields compact and compressed): a field or
variant added, removed, renamed, retyped or moved, in `otofu-model` or in
`EngraveOptions`. A change to a *default value* is not a format change.

Bump the version for every such change, additive ones included. A
`#[serde(default)]` field is enough for this build to read older files, but
without a bump an older build reads the newer file as its own version. It then
refuses it (a new enum variant fails the strict read) or silently drops the new
field on its next save, and warns nobody.

1. If the change needs a real step, which is anything other than a purely
   additive field, variant or list whose absence means what older files meant,
   freeze a file of the current version N **before** editing the model:

   ```sh
   cargo run -p otofu-cli -- save <a MusicXML file exercising what will change> -o crates/otofu-document/tests/fixtures/v<N>.otofu
   ```

   Edit it by hand only if the version-N build wrote something the current
   `save` cannot. The file name carries N, the version the file was written in.
2. Change the model.
3. Raise `VERSION` in `crates/otofu-document/src/lib.rs` to N+1. The build
   fails until `STEPS` has one more entry.
4. Add the step: a `fn(&mut serde_json::Value)` that rewrites a version-N
   document into version N+1's shape, working on the JSON only. For a purely
   additive change the step does nothing. The bump is still what makes older
   builds read the file best-effort and warn, instead of refusing it or
   silently dropping the new data on save.
5. For a real step, add a test in `crates/otofu-document/tests/versions.rs`
   showing that the frozen fixture still means what it meant after migration.
   `every_older_fixture_opens_as_migrated` already covers that it opens, and
   picks up a new fixture without any new test code.
6. Never edit a frozen fixture or a past step. A fixture derived from current
   output drifts with the model and stops testing the past.
7. If the change adds a list to the model, add its key to the markings or the
   structural lists in `read_newer`, and to the lists above. A list in neither
   is treated as one value, which drops the whole field it belongs to rather
   than an element.
