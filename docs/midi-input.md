# Entering notes from a MIDI keyboard

In note entry, a key pressed on a connected MIDI keyboard enters its pitch,
as a click on the staff would. While
[setting lengths](web-editor.md#setting-lengths) it gives the current note its
pitch instead. At other times the keyboard does nothing. The desktop app takes
keys on macOS and Windows, and the browser editor where the browser has Web MIDI
([web-editor.md](web-editor.md#entering-notes)).

Note entry is step entry: a note gets the value chosen in the palette or by a
digit, however long the key is held, and there is no metronome.

## Entering

- A **caret**, a line one staff high in the selection colour, shows where the
  next key goes. It is drawn whenever entering, with or without a keyboard
  connected.
- A key uses the value, the voice and the insert or overwrite mode a click
  would use, and the caret moves past what it entered. It crosses barlines, and
  after the last bar the next key adds one, in overwrite too.
- `0`, on the computer keyboard, enters a rest of the chosen value at the caret
  and moves the caret past it, with or without a keyboard connected.
- `.` puts a dot on the note or rest just entered, or takes it off, entering it
  again in the insert or overwrite mode in force, so it works in a full bar too
  ([web-editor.md](web-editor.md#entering-notes)).
- `9` makes the note just entered the first of a
  [triplet](web-editor.md#editing-the-selection), and the next keys fill it. A
  key still down when `9` is pressed starts no chord with the one after it.
- A note or rest that cannot go there, such as one across a barline in
  overwrite, is refused in the status line and the caret stays.
- A key pressed while a key of the last chord is still down joins that chord.
  There is no timing rule, so notes played legato become a chord: lift each key
  before the next note.
- Each key is one undo step.
- `G` with Alt after a key makes its note a grace note of the next one entered
  ([web-editor.md](web-editor.md#editing-the-selection)).
- `R` turns the note just entered into a rest, and the caret stands after it.

Every connected keyboard is listened to, on every MIDI channel. One plugged in
or out is noticed within about a second; on Windows the first look can take
about ten seconds, while the system starts its MIDI service. Keys count only
while the window has the focus and no dialog is open. Velocity, pedals and
controllers are ignored.

## Lengths after playing

A melody can be played at one value and given its lengths afterwards. `M` after
playing starts [Setting lengths](web-editor.md#setting-lengths) on the first note
entered since entry was switched on, in the voice of the latest one, where
nothing or just the latest note is selected. Moving with an arrow key forgets
what was entered before it, so after that the start is the first note played
since. Starting the mode uses this up: `M` again starts on the selection, until
entry is switched on or something is played. The keyboard stays in use in the
mode, to put a pitch right.

## The caret

- Entry starts after the last note entered if that is still selected, else at
  the start of the earliest thing selected, else at the first bar of the page.
- A click that enters a note moves the caret after it, as `0` does with its
  rest.
- An arrow key that moves the selection does so as usual and moves the caret to the start of
  what it selects; on a grace note, to the start of the note it leads to. With
  nothing selected it starts from the caret. Right at the end of the music puts
  the caret after the last note.
- After an undo, a deletion or a change of length, the caret stands after the
  last entered note that still exists. An arrow that moves the selection forgets
  what was entered before it.
- A note that was waiting to be a grace waits again when an undo takes out the
  note that took it, and the caret stands at its start.
- In a part view, the caret stays if its part is shown.

## What a key is written as

- Where the instrument that plays the caret's bar transposes, the key is the
  sounding pitch and the note is written transposed.
- A note of the key signature is written as such. Any other white key is a
  natural. Any other black key takes the name nearest the key signature on the
  line of fifths, leaning to sharps, so that the raised leading note of a minor
  key is a sharp: C sharp in D minor, but E flat in C major.
- An accidental is printed where the note needs one, and on later notes of the
  bar that would be misread without one.
- On a percussion staff the key is a General MIDI drum. It is written where the
  part already writes that drum, else where a MIDI import would put it. Keys
  outside 27 to 87 are refused.
