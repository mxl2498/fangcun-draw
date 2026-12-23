# Palette Generator

The Palette Generator panel (#4564; Window > Panels, in the colour group
after Palettes) works out a palette of 3 to 10 colours from a base colour
and a harmony rule, lets colours be locked while the rest are generated
again, moves one colour or the whole palette in hue, saturation and
lightness, keeps a gallery of saved palettes, and hands a palette to the
drawing in several ways. The work is in `palette_gen.rs`, the panel in
`ui/palette_gen_docker.rs`.

## Rules

Hues are turned from the base colour's (HSL, 0 to 360°):

| Rule | Hue turns |
|---|---|
| Monochromatic | 0 only: lightness steps from the base's minus 0.35 to plus 0.35 (kept within 0.08 and 0.95), lighter steps a little less saturated; the step nearest the base is the base itself |
| Analogous (default) | 0, -30, +30, -60, +60 |
| Complementary | 0, 180 |
| Split complementary | 0, 150, 210 |
| Triadic | 0, 120, 240 |
| Tetradic rectangle | 0, 60, 180, 240 |
| Tetradic square | 0, 90, 180, 270 |
| Double complementary | 0, 30, 180, 210 |

The base comes first. When the rule has fewer hues than the count, more
rounds of the same hues follow at lightness +0.22, -0.22, +0.38, -0.38,
each round's saturation 15 % softer, so every colour keeps to the rule's
hues (`palette_gen::tests::rules_keep_to_their_hues`, `hsl_round_trips`).

## Locking and Generate

Each swatch has a lock under it. Changing the base, the rule or the count
works the palette out again and keeps the locked colours in their places.
**Generate** (or Space while the pointer is over the panel and no text
field has the keyboard) picks a rule at random and a base colour (the
first locked colour when there is one, else a random hue with saturation
0.45 to 0.85 and lightness 0.38 to 0.65), and fills the unlocked places
from that rule. The random source is seeded, so the same steps give the
same palettes (`locked_colours_stay_when_generated_again`).

## Adjusting

A click on a swatch makes it the current colour: its hue, saturation and
lightness sliders and its colour button change it alone. The **Whole
palette** sliders turn every colour's hue and move every saturation and
lightness by the same amount, the base too, so the harmony stays; each
drag counts from where it started and the sliders go back to 0 when the
pointer is let go. The change is worked out from the colours the drag
began with, so a slider taken away and back within the drag gives exactly
those colours again, and the current colour's sliders keep what they set,
so its saturation or lightness taken to an end and back gives the same
colour (#5710, `palette_gen::tests::adjustments_taken_back_give_the_colours_again`).

## Into the drawing

The colours go in the chosen **Color model** (RGB, CMYK, HSB, HSL, Lab;
converted as Convert Colors does).

- **Apply to Selection**: the selected objects, largest first by the area
  of their box, take the colours lightest first; text takes the darkest
  (the shapes then cycle through the others). One undo step, "Apply
  Palette" (`a_palette_goes_onto_the_selection_and_the_document`).
- **Document Palette**: the colours not yet in the document palette are
  added, one undo step.
- **Add as Palette**: a new palette in My Palettes under the typed name
  (or "Palette").
- **Color Styles**: a new harmony of colour styles named after the typed
  name (made unique), one style per colour; objects filled with them
  follow later changes to the styles. One undo step.
- **Export**: a palette file, `.gpl`, `.ase` or `.tdpal` by the extension
  chosen. **Import** opens a palette file (`.gpl`, `.ase`, `.aco`, `.xml`,
  `.tdpal`, `.json`) into the generator, its first ten colours.
- **Copy Hex** copies the colours as `#rrggbb`, one per line. The **Hex
  list** field reads any list of hex values separated by spaces, commas,
  semicolons or new lines (with or without `#`), up to ten, and **Load**
  shows them (`hex_lists_and_the_gallery_filter`).

## Gallery

**Save to Gallery** keeps the palette with its name (typed, or "Palette
N"), tags (typed with commas between) and collection, in the
preferences, so it stays between sessions; saving under a name already
there replaces that palette. **Find** shows the palettes whose name, tags
or collection hold the letters typed, in any case. Each saved palette
shows as a strip: a click on it or **Load** shows it in the generator,
**Apply** fills the selection with it, **Delete** takes it out.

## Base code and values table

- The field next to the base takes `#rrggbb`, `rrggbb`, `#rgb` or
  `rgb(r, g, b)`; on leaving it the base changes and the palette is made
  again. A code it cannot read shows a message and changes nothing.
- **From Selection** takes the first selected object's fill colour (or its
  outline colour when it has no fill).
- **Values** shows each colour in the models picked (hex, RGB, RGB 0-1,
  CMYK, HSL, HSB, Lab, LCh, OKLab, OKLCh, grey, print gamut "ok" or "!")
  and **Copy Values** copies them as tab-separated rows with a title row.

Test: `palette_gen::tests::details_table_and_base_from_code`.

## History and swatch menu

- **Back** and **Forward** go through the palettes Generate made (up to
  50; base, rule and colours come back, locks stay). Generating after
  going back drops the palettes after it.
- A right click on a swatch: Apply to Fill, Apply to Outline, Copy HEX,
  Copy RGB, Copy CMYK, Copy All Codes (every value, tab-separated), Set
  as Base, Lock or Unlock.

Test: `palette_gen::tests::generated_palettes_go_back_and_forward`.
