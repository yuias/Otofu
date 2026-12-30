# The desktop app's style

The desktop editor (`crates/otofu-app`) draws its chrome with egui and looks
like the web editor: the same spacing, type sizes, radii and colours, in
light and dark. The source is `web/src/tokens.css`, `web/src/app.css` and the web
components. `crates/otofu-app/src/style.rs` holds the egui side, and
`crates/otofu-app/src/icons.rs` the icons.

The aim is that the app is never cramped. Egui's defaults are tight (4 px
between items, 18 px controls, 14 px text), so nothing here is left at its
default.

## Colours

Colours stay in OKLCH, as the CSS writes them. `style::oklch(l, c, h, alpha)`
returns a `Color32`, and `style::palette(dark)` lists the tokens under their
CSS names, so each line of the palette can be read against `tokens.css`. A
test parses `tokens.css` and compares every colour, so the two cannot drift.

Dark mode follows the system unless the preferences say otherwise. In the dark
theme `--selected` and `--hovered` keep their light values, as in the CSS. The
paper colours (`#f3f3f1`, `#f7f4ec`, `#ffffff`) are the same in both themes.

## From tokens to egui

| Token | Value | In egui |
| --- | --- | --- |
| UI font | The system UI font at 400, 500, 600 (the web leads with M PLUS 2) | Font families `ui`, `ui-medium`, `ui-semibold`. `Proportional` is `ui`. `style::regular`, `medium` and `semibold` give a `FontId`. |
| Mono | egui's bundled monospace, 11 px | `Monospace`. Shortcut labels and keycaps. |
| Text sizes | xs 10, sm 12, md 13, lg 15, xl 19, menu heading 11 | `Small` 10, `Body` and `Button` 13, `Heading` 19 in weight 600, `Monospace` 11, and the named styles `sm`, `lg` and `menu-heading`. |
| Spacing scale | 2, 4, 6, 8, 12, 16, 22 | `item_spacing` (8, 6). Dialog sections are 16 apart and a heading's gap is 6; the dialog's own widgets set these. |
| Controls | height 30; tool 38; value 31; sign 18 x 28; voice 26; fold 16; field 32 | `interact_size.y` 30, `button_padding` (10, 0). The others are constants in `style.rs`, for the palette to use. |
| Bars | top bar 46 high, status bar 32 high | `BAR_HEIGHT`, `STATUS_HEIGHT`. Fixed-height panels with a 1 px `--border` rule. |
| Radii | sm 5, md 8, lg 10, xl 14, 2xl 20; menu item 9 | Widgets 8, menus and the palette 14, dialogs 20, fields 10, keycaps 5. |
| Menus | width 240, padding 6, item 30 high, item padding 0 8 0 10, gap 1, heading 24 high | `menu_body`, `menu_item`, `menu_heading`, `menu_separator`. Separators are 1 px `--border`, margin 4 above and below and 6 at the sides. |
| Dialogs | width min(520, window - 32), padding 22, buttons 38 high | `dialog_frame`, `dialog_width`, `text_button`, `primary_button`. Primary buttons are weight 600; the quiet button is `--muted`. |
| Tooltip | 28 high, padding 0 6 0 10, `--text` fill, `--surface` ink, 12 px, 500 ms delay, no shadow | `style::tip`, `on_hover_tip`. |
| Keycap | 18 high, padding 0 5, radius 5, 11 px mono, 1 px `--border` and a 2 px bottom edge | `keycap`. On a primary button it is an outline of `--on-accent` at 35 %. |
| Shadows | `--pop-shadow`, `--page-shadow` | `popup_shadow` and `window_shadow` are `pop_shadow(dark)`. The page draws `page_shadows(dark)`. |
| Motion | 120 ms | `animation_time` 0.12. |

The widgets that egui's own cannot be styled into are `icon_button`, `keycap`,
`text_button`, `primary_button`, `menu_item`, `menu_heading`, `menu_separator`,
`text_field`, `field`, `radio`, `picture_radio`, `checkbox`, `options`, `select`
and `select_closing` (a select whose list stays open until a click outside or
the caller closes it). They exist because egui has no per-side padding, no
trailing check in a menu row, and no way to colour a tooltip. Each takes an
accessible name where the control has no text of its own.

`style::install` registers the fonts and the styles of both themes. The UI font
is not bundled: `UiFont::resolve` finds it among the installed fonts, and
Settings can choose a family instead. By default it is the operating system's
UI font (SF with Hiragino Sans on macOS, Segoe UI with Yu Gothic UI on Windows,
and on Linux the first of Cantarell, Noto Sans, Ubuntu and DejaVu Sans, with a
Noto CJK or other Japanese font), and a chosen family is followed by those, so that Japanese still shows. A family that lacks
a weight is drawn at the nearest it has, never synthesised; a variable font is
set to the weight. egui's bundled fonts stand behind all of these. egui centres
a fallback face's line on the lead's, which puts Japanese text off the Latin
baseline, so `UiFont` shifts each fallback face to the lead's baseline.

## Where egui differs from the web

- **Blur.** Egui cannot blur what lies behind a surface. The palette uses
  `--glass` as a translucent fill, and the scrim is `--scrim` without its
  3 px blur.
- **Shadows.** The light theme writes `--pop-shadow` as two layers; egui draws
  one shadow per surface, so menus and dialogs take the larger layer. The dark
  theme's shadows are one layer in the CSS, so they match. The page draws both
  light layers.
- **Mono face.** The web uses the system monospace font; egui uses its bundled
  one. The size is the same.
- **Key symbols.** Neither egui's fonts nor many UI fonts have the key symbols
  of the shortcuts (`⌘`, `⌫`, `⌦`). The web gets them from the browser's fallback
  fonts, and the app does the same: it adds the operating system's symbol font
  (Apple Symbols on macOS, Segoe UI Symbol on Windows, Noto Sans Symbols 2 or
  DejaVu Sans on Linux) behind the others. Where there is none, egui draws a
  box.
- **Text colour.** Plain labels use `--text` and `RichText::weak()` gives
  `--muted`, because most text on the web is `--text` and only descriptions,
  field labels and headings are muted.
- **Disabled controls.** The widgets here draw `--faint` themselves, so they
  ignore the dimming egui applies to a disabled `Ui`.
- **Tooltip keycaps.** `app.css` styles a tooltip's keycaps as outlines, but the
  page shows them as light caps, which is what the app follows.
- **Menus** are 240 wide, and widen only where a ticked row would not fit. On the web it is a minimum, and no menu
  measured there is wider. Items inside a radio group on the web have no 1 px
  gap between them; here they do.
- **Focus ring.** The web draws a 2 px `--accent` ring on keyboard focus. The
  custom widgets here do not draw one yet.
- **Menu bar.** macOS and Windows draw the menu bar natively, so it does not
  follow this style.

## Icons

`icons::Icon` lists every icon of `web/src/components/Icon.svelte`, drawn from
the same path data on the same 20-unit grid, with the same stroke widths, and
the icons only the app has (play, stop and sounds).
tiny-skia rasterises an icon at device pixel size into a white coverage
texture, and `icons::paint` tints it with the ink, so one texture serves both
themes. `Icon::ALL` is what the gallery iterates.

## Tests and snapshots

- `spacing_and_sizes_follow_the_tokens` compares the `Style` of both themes
  and the palettes with `tokens.css`.
- `widgets_measure_to_the_tokens` measures the controls of the drawn gallery.
- `light_gallery` and `dark_gallery` compare the gallery (one of each control,
  and every icon) against `crates/otofu-app/tests/snapshots/`. The images are
  rendered headless on wgpu at 2x. They are not kept in git: a missing one is
  made from the current rendering, so the first run compares nothing. A pixel passes
  within egui_kittest's default colour threshold of 0.6, and no pixel may fail.

The window tests do not use the system's font, which differs between machines:
they install Source Han Sans JP from `assets/fonts` (`tests/ui_font`), and
print a notice and skip when it is missing; run `./scripts/fetch-assets.sh`
first. After a change
to the style, review the gallery images, then update them:

```sh
UPDATE_SNAPSHOTS=1 cargo test -p otofu-app --test style
```

`UPDATE_SNAPSHOTS=force` rewrites every snapshot, including the passing ones.
