# Documentation

## Using Otofu

- [Quick start](quick-start.md) ([日本語](quick-start.ja.md)): from an empty page
  to a printed score, and which setting to change for what
- [Supported notation](notation.md)

The full behaviour, for looking up a detail:

- [Editor](web-editor.md): every command, key and dialog
- [Page layout](page-layout.md): how a page is filled, and the layout flags
- [MIDI keyboard input](midi-input.md)
- [MIDI file import](midi-import.md): each option and its default
- [Finale import](musx-import.md)
- [Playback](playback.md) (desktop app on macOS)

## Working on Otofu

- [Development](development.md): building, tests, packaging, deployment and the
  crates
- [Architecture](architecture.md)
- [File formats](formats.md): the format crates, MusicXML import and export
- [Save format versions](document-versions.md)
- [Desktop app style](app-style.md)
- [Browser front end](../web/README.md)

## For language models

[`skills/`](skills) holds agent skills for driving the `otofu` command:

- [otofu-score](skills/otofu-score/SKILL.md): write, read and change a score as
  text. `otofu guide` prints its
  [reference of the text form](skills/otofu-score/text-form.md).
- [otofu-export](skills/otofu-export/SKILL.md): PDF, PNG, SVG and MusicXML
  output

To use one with Claude Code, copy or link its directory into
`.claude/skills/` of a project, or `~/.claude/skills/` for every project.
