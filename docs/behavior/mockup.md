# Mockup

Effects > Mockup opens the Mockup panel, which lays the selected design on
a product photo (a ready one, any object of the drawing, a picture file or
a saved template) so a client can see how the print will look, and saves
the result as a JPG or PNG for approval.

## Background

The panel's Background picks where the photo comes from:

- **Product photo**: sixteen ready photos, drawn by the program itself
  (`mockup_photos.rs`: shapes, light and texture, no picture files, no
  brands), each with its own print area (table below), and the templates
  the user saved.
- **Drawing object**: Use selected object makes the one selected object
  the background (any kind: a picture, a drawn product, a group). With
  none chosen, the topmost picture selected with the design is (as the
  old My own photo). A drawn background is drawn at 1600 pixels across
  for its lightness.
- **Picture file**: Open picture reads PNG, JPG, WebP, BMP, TIFF or GIF,
  at most 3000 pixels on its longer side (a JPEG not made smaller keeps
  its bytes for saving).

| Product | Print area | Ink |
|---|---|---|
| White, black and grey T-shirt | The chest, a flat area brought 4 % forward in the middle | Multiply on white and grey, Normal on black |
| White and black mug | Round the body: a cylinder, 140 degrees of it facing the eye | Multiply on white, Normal on black |
| Steel bottle | Round the body, 130 degrees | Multiply |
| Tote bag, framed poster, shop sign, van side, business cards, flyer, phone case, product box | A flat area in perspective | Multiply |
| Cushion | A flat area brought 6 % forward in the middle | Multiply |
| Flag | The waving cloth | Multiply |

## Print areas

A mockup has one or more print areas. Each is the product's own or four
corners `c0..c3` (top left, top right, bottom right, bottom left) as
fractions of the background, dragged in the panel's picture (the area
itself drags whole; a click picks another one), or taken from a selected
object (Area from selection: a four-node outline its nodes, anything else
its own box's corners as placed, ordered clockwise from the one nearest
the top left). Dragging the product's own area first turns it into four
corners with the same surface (a cylinder's exactly, the flag's without
its wave). A point `(u, v)` of a corner area:

- Wrap `w` degrees (0..179, half `h = w/2`): across, `t = (u - 0.5) w`,
  `u' = 0.5 + 0.5 sin t / sin h` (the points crowd to the sides as on a
  cylinder); with no wrap `u' = u`.
- The point is the perspective map of the unit square onto the corners at
  `(u', v)` (a projective map, so the middle is where the diagonals cross).
- Arc `a` (-50..50 % of the height `H` at `u'`): `y += a H s`, with `s =
  (cos t - cos h) / (1 - cos h)` (no wrap: `s = 1 - (2u - 1)^2`).
- Bulge `b` (-30..30 %): the point scaled from the area's middle by
  `1 + b sin(pi u) sin(pi v)`.

Add area copies the active one 5 % lower and to the right, Remove area
removes it, Reset area puts it back to the product's own (on another
background: the middle, 20 % in from each side). With several areas, each
takes the whole design, or with One object per area the selected objects
one each in drawing order (round again when there are more areas).

## Apply

With objects selected, Apply makes one group named "Mockup: <name>"
holding the background first (a ready photo is 1600 by 1200 pixels, 90 %
of the page's width or height, centred on the page, kept as JPEG in a
saved drawing; a picture file the same, in its own proportions; a drawing
object itself, moved in) and then each area's design, a group of the
design's objects (each keeps its own place on the page), in a clip frame
when the area clips. The group keeps its settings (`mockup-settings`,
JSON), so selecting it brings them back into the panel. Each design gets
these live effects, editable afterwards:

1. Mesh Envelope, 8 by 8 cells: each grid point is the area's point
   `(u, v)`. The design's width over height `d` against the area's printed
   proportions `a` (the product's, or measured on the page along the
   area's middle lines): Fit inside (`d > a`: width `Size`, height `Size *
   a / d`; else the other way), Fill (the other way round, so it covers
   the area) or Stretch (`Size` both ways). Centred across, placed down at
   the product's anchor (T-shirts near the top, other areas the middle),
   moved by Across and Up and down (fractions of the area), and turned by
   Turn degrees about its middle in the printed proportions.
2. Displace with the background's lightness under the bent design (0.5 mm
   cells; see-through pixels count as white), pushing the outline by the
   product's amount (on another background 1.5 photo units) times Folds,
   and its Light (shadows and highlights, shadows only, highlights only or
   none) onto the print by the product's strength (else 60 %) times
   Shading.
3. Grain, when above 0: mono grain of that amount, grains 1.2 photo units
   across.
4. Transparency with the merge mode, uniform at `(1 - Opacity)`: As the
   product is Multiply on light products (on another background: when the
   area's mean lightness is above 50 %) and Normal on dark ones. Normal at
   100 % opacity adds none.

Clip to: Nothing, Print area (the area's outline, 16 points a side) or
Product outline (the opaque part of a picture with see-through pixels, a
drawn background's own outline; a picture with none: the print area).

The selection is replaced by the group in one undo step ("Mockup"), and
the group is selected. With a mockup selected, Apply builds it again with
the chosen background and settings from the same design(s), at the same
place on the page (a drawing object or a picture file already in it stays
unless another is chosen). With nothing to lay on the product, the status
line says to select a design (or a picture with it, or to open a picture
file).

## Settings

| Control | Default | Range |
|---|---|---|
| Fit | Fit inside | Fit inside, Fill, Stretch |
| Size | 85 % | 5 to 200 % |
| Across, Up and down | 0 % | -50 to 50 % |
| Turn | 0° | -180 to 180° |
| Merge mode | As the product | As the product and every merge mode |
| Opacity | 100 % | 0 to 100 % |
| Light | Shadows and highlights | also Shadows only, Highlights only, None |
| Shading | 100 % | 0 to 200 % of the product's |
| Folds (Texture) | 100 % | 0 to 300 % of the product's |
| Grain | 0 % | 0 to 100 % |
| Clip to | Nothing | Nothing, Print area, Product outline |
| Wrap, Arc, Bulge | 0 | 0 to 179°, -50 to 50 %, -30 to 30 % |
| Caption | empty | any text |
| Format | JPG | JPG, PNG |
| Width | 1600 px | 200 to 6000 px |
| Quality (JPG) | 92 | 50 to 100 |

Live preview (on by default) draws the mockup in the panel as Apply would
make it, with the selected design, 0.15 s after the last change (not
while a corner is dragged), the background at the panel's width.

## Templates

Save as template keeps the background as a picture (a drawing object drawn
at 2000 pixels across) and the print areas with their settings (the
product's own area as four corners) in the settings folder's `mockups`,
one `.tdmockup` file each (JSON: kind, version 1, name, the picture as
base64 PNG, the areas). Saved templates show as pictures after the ready
products and under Picture file; a click picks one, right-click deletes
it. Export template writes the same file anywhere to share; Import
template reads one, keeps it and picks it.

## Export

Export picture renders the selected mockup's photo area (or, with no mockup
selected, the selection's bounds) at JPG width pixels, over white as a JPEG of
the chosen quality (`mockup.jpg`), or as a PNG see-through where nothing
is drawn (`mockup.png`), and asks where to save it. A caption adds a
white band 8 % of the picture's height (at least 24 pixels) under it with
the caption written in the text font, dark grey.

Tests: `mockup_gen_tests.rs`.
