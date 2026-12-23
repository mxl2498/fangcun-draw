# Recolor

Tools > Recolor... changes every colour of the selected objects at
once while keeping how light each colour is next to the others, so a
drawing shaded with highlights and shadows keeps its shading in its new
colours. It is enabled while objects are selected.

| Setting | Range | Default |
|---|---|---|
| Tint with one color (box and colour) | any colour | off, a mid blue |
| Hue | -180 to 180 degrees | 0 |
| Saturation | -100 to 100 % | 0 |
| Lightness | -100 to 100 % | 0 |
| Recolor spot colors too | on, off | off |
| Colors of the selection: each colour, and the colour it becomes | any colour | each its own colour |

The change shows on the drawing while the dialog is open (an engine
preview, made again only when a value changes). OK keeps it as one undo
step and the status line says how many colours changed; Cancel, Esc
and the close button take it back with nothing left on the Undo list.
Reset puts the values back. Edit > Repeat repeats it on the selection
of the time and Edit > Repeat on Similar on the objects like the ones it
was done to (see `shortcuts.md`).

## Colours of the selection

The dialog lists every colour of the selected objects (and of what they
hold), each once, in the order met, registration colour left out. Each
has a colour button beside it, set to the colour itself. A colour given
another becomes exactly that one wherever it is in the selection (a
spot colour too); it does not take the tint, hue, saturation or
lightness change, which apply to the colours left as they are (#3609).
Reset sets every colour back to itself.

## What changes

Fills (uniform, every gradient stop, pattern and texture colours, mesh
nodes), outlines, text and character colours, table cells, and the
colours of effects and shadows, of the selected objects and of every
object inside their groups and clip frames: the colours the Convert
Colors command reaches, through the same walk
(`color_convert::map_shape_colors`). Registration colour never changes.
Spot colours stay unless Recolor spot colors too is on; then they become
process colours. The pixels of bitmaps stay (a bitmap effect such as
Hue/Saturation/Lightness changes those).

## Formulas

Each colour is taken to CIE L*a*b* (through the colour management for
CMYK colours) and to its polar form LCh: lightness L, chroma
C = sqrt(a^2 + b^2) and hue h = atan2(b, a).

1. Tint: h and C become the tint colour's; L stays the colour's own.
2. Hue: h + Hue.
3. Saturation: C x (1 + Saturation / 100); -100 gives grey, 100 twice the
   chroma.
4. Lightness: above 0, L + (100 - L) x Lightness / 100 (that share of the
   way to white); below 0, L + L x Lightness / 100 (toward black). The
   order of the colours from light to dark stays.

A colour outside the RGB gamut after the change keeps its L and h and
loses chroma (a bisection on C, 24 steps) until it fits. A grey (chroma
under 0.5) turned by Hue alone stays exactly as it was. The colour comes
back in its own model: a CMYK colour stays CMYK, an RGB colour RGB, a
grey stays grey unless it took a hue (a tint), and then becomes RGB.

Code: `tracedraw_core::recolor` (`Recolor::apply`, `recolor_document`),
`Command::Recolor`, `apps/tracedraw/src/ui/recolor.rs`. Tests:
`recolor::tests`, `ui::recolor::tests`.

## Colour use, left-out colours and wheel modes

- Each colour gets a weight (`color_use`): a fill counts its object's box
  area, shared among the fill's colours; an outline counts its length
  (2 x (width + height)) times its width. Weights are normalised; the
  chip tip shows the share in percent. The dialog opens with the colours
  sorted by weight, highest first; **By Use** sorts again (stable, picks
  and left-out marks follow their colours).
- A right click on a chip leaves the colour out: it is drawn with a red
  diagonal line, its marker becomes a hollow grey ring, and every change
  (global sliders, harmony, Reduce Colors, marker drags) keeps it as it
  was. Reset brings all colours back in.
- **Brightness** shows HSB brightness on the wheel radius instead of
  saturation; a drag keeps saturation and changes hue and brightness
  (with Link, all hues turn and brightness scales).
- **Segmented** draws the wheel as 4 rings x 12 hues of flat cells.
- A click on a marker makes that colour the base (picked alone); a double
  click opens a row to edit the colour exactly.

Tests: `ui::recolor::tests::prominent_colours_first_and_left_out_colours_stay`,
`ui::recolor::tests::the_brightness_wheel_moves_hue_and_brightness`.

## Family, palette, shuffle, invert, neutrals

- **Replace Family**: every colour within the reach (CIEDE2000, 1 to 60,
  default 25) of the first colour becomes the second colour shifted as
  it was from the first, in OKLCh: lightness difference added, chroma
  scaled by the ratio of the two colours' chroma, hue turned by the same
  angle (`family_shift`). Left-out colours stay.
- **Map to Palette**: the colours taken in, darkest to lightest, take the
  Palette Generator's colours darkest to lightest, each its share.
- **Shuffle**: the new colours change places at random (a press gives
  another order; never the same order twice in a row).
- **Invert**: each new colour becomes 1 - r, 1 - g, 1 - b.
- **Keep Neutrals**: colours with OKLab chroma under 0.02 (black, white,
  greys) are left out.

Test: `ui::recolor::tests::family_palette_shuffle_invert_and_neutrals`.
