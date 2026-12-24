# Device pictures

The pictures the button editor draws for each built-in profile (DESIGN
v2.73, #299): `dualsense.svg`, `xbox.svg`, `generic-gamepad.svg`,
`keyboard.svg` and `media-keys.svg`.

They are **original PowerUp artwork**, drawn for this project and covered
by the repository's licence (Apache-2.0, see `LICENSE`). They show the
general shape of each kind of device; they carry no logo, wordmark or
trademark, and the PS and Xbox buttons are labelled with plain text ("PS",
"Home").

The apps never read these files. `scripts/gen-pictures.py` (Python 3,
standard library only) checks them and writes
`rust/powerup-core/src/picture/art.rs`, which the core serves to both apps.
After changing an SVG, run:

```sh
python3 scripts/gen-pictures.py
```

`cargo test` fails if `art.rs` is out of date with these files or the
generator (`picture::tests::the_art_is_generated_from_the_svgs`).

## The rules an SVG keeps

The generator refuses a file that breaks one of these (DESIGN v2.73 A):

- `<svg viewBox="0 0 W H">` holding `<g id="body">` first, then one
  `<g id="control:ID">` per control of the profile, every id exactly once.
  A group carries its id only: no `transform`, `opacity` or `fill`, which
  would be lost (a design tool's export often adds them).
- Every attribute value is double-quoted. A label's text may use `&amp;`,
  `&lt;`, `&gt;`, `&quot;`, `&apos;` and numeric references (`&#10005;`).
- Shapes are `<path>`, `<circle>`, `<ellipse>` and `<rect>` only. Path data
  uses absolute `M`, `L`, `C`, `Q` and `Z` only.
- Colours are roles only, written as the colour the role was drawn in:

  | Role | Colour | Used for |
  |---|---|---|
  | shell | `#23272E` | the body |
  | shellLight | `#2B3038` | the lit side, grips |
  | shellDark | `#1A1D22` | the shaded side, inner rings |
  | well | `#15171B` | the recess a control sits in |
  | line | `#4A505A` | seams and fine lines |
  | keyFill | `#2E333B` | a control's face |
  | keyStroke | `#6B717A` | a control's border |
  | label | `#E6E8EB` | labels and glyphs |
  | accent | `#2F6FEB` | the light bar as drawn |

  Opacity, stroke width, a dash pattern and round caps and joins are
  allowed. Every shape says its fill (`fill="none"` when it has none).
- A control holds one `class="hit"` shape (keyFill, keyStroke): what a
  click picks; any `class="detail"` shapes drawn over it; and one
  `<text class="label">` with `text-anchor="middle"` and
  `dominant-baseline="central"`.
- Body art may carry `data-tag="lightbar"` (the light bar's strips, which
  the apps draw in the light bar's colour or the line colour),
  `data-tag="deck"` (a `<rect>` plate under keys, which the macOS keyboard
  crop shortens) and `data-control="ID"` (art drawn only with that control,
  such as a keycap).
- Every hit shape lies inside the canvas, and no two hit areas overlap.
