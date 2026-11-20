# Development rules

## Comment style

- Write concise code comments
  - Focus on the "why" rather than the "what".
  - Avoid stating the obvious; only explain non-trivial logic or edge cases.
- Keep comments up to date when changing the code they describe.
- Do not add comments that merely mark generated or modified sections.

## TypeScript/JavaScript style

- Always use TypeScript with strict mode
- Prefer `const` over `let`; avoid `var`
- Use async/await over Promise chains
- Use meaningful variable and function names

## Project goals

- Print a high-quality score as PDF from MusicXML or MIDI, judged against what
  a professional engraver would set.
- A notation editor like Finale, in the browser first and then as a desktop
  application for macOS and Windows, over the same engine.

Keep the engine crates free of user-interface dependencies, and keep
dependencies pointing from the front ends towards `otofu-model`. See
`docs/architecture.md`.
