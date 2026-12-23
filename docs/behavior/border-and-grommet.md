# Banner Hems and Eyelets

Tools > Banner Hems and Eyelets: finishing for large-format prints (banners,
canvases). The dialog grows the page by a border and places grommet
marks on its edge.

## The dialog

- On the left a preview: the final page, the border band (light grey for
  mirrored or stretched edges, the colour for a solid one), the original
  area dashed in blue and the grommets as circles of their size, with
  "Height: ..., Width: ..." of the final page in the document's units at
  the bottom. Mirrored and stretched edges are told apart in the band:
  diagonal hatching for the design flipped over the edge, streaks
  running straight out from the page's edge for the edge drawn outwards
  (one mark every half border width, or every 1/80 of the page's longer
  side when that is more); the same grey band stood for both (#1332,
  `border_grommet::band_marks`). When grommets are on but have no room
  (see below) the preview says so in red at its top.
- On the right, first **Set up a banner** (#4811): it fills in a whole
  banner set-up at once, keeping the source and the finished size: a
  25.4 mm (1 in) hem of stretched edges; 19.05 mm (3/4 in) grommets
  drawn as rings round a printed 1.5875 mm (1/16 in) dot, their centres
  12.7 mm (1/2 in) in from the finished edge, in every corner and at
  most 609.6 mm (24 in) apart along every edge; the finishing guides
  with a 25.4 mm safe area (`BorderGrommetState::banner`). Any value can
  be changed afterwards. Then, in titled boxes:
  - **Source**: Page, or Selection (only with something selected): the
    selection's box becomes the page. **Finished size** (off at first,
    1828.8 x 609.6 mm, 72 x 24 in): the page becomes that size, the
    design kept centred on the source, before the hem goes round it, so
    a new banner needs only its size typed in
    (`BorderGrommetState::design_area`).
  - **Finishing guides** (#4811): Add the finishing guides (off at
    first) adds three named rectangles: **Hem edge**, the whole final
    page, with no fill and no outline, on the printed layer, so it can
    be found by name when the print is set up; **Finished edge**, the
    border's inner edge, a magenta hairline; **Safe area**, the safe
    margin (25.4 mm at first) inside the finished edge, a dashed blue
    hairline (`BorderGrommetState::finished_rects`). **Dimensions of the
    finished size** adds a width and a height dimension of the finished
    edge (in the Dimension tool's style), outside the page.
  - **Border**: Add border (off at first); Type: Mirror the edges,
    Stretch the edges or Solid colour (with its colour); Size (31.75 mm
    at first), on every side.
  - **Grommet**: Add grommets (off at first); Use border area (with a
    border: each grommet is centred in the border band, and the margin
    is greyed); Size (the diameter, 6.35 mm at first); Margin (31.75 mm
    from the outer edge to the rim); **Measured from the finished edge
    to the centre** (off at first, #4811): the margin then runs from the
    border's inner edge to the grommet's centre, the inset from the
    outer edge being border + margin. **Drawn as**: Outline circles (at
    first) or Rings round a printed dot, with the **Hole** (9.77 mm, the
    ring's inner diameter) and the **Dot** (1.5875 mm) and **White**
    (off: black) for the dot.
  - **Placement and distribution**: five toggle buttons, Corners, Top,
    Bottom, Left and Right edge (all on at first), then Number of
    grommets per edge (4, the default) or Spacing (one every 500 mm),
    and **At most this far apart** (off at first, #4811): the spacing is
    then the most room between two grommets, `ceil(length / spacing) + 1`
    grommets spread evenly (71 in at most 24 apart: 4 grommets, 23.67 in
    apart), instead of the least, `floor(length / spacing) + 1`.
- "?", Reset (every field back to its default), OK and Cancel. OK is
  greyed while neither a border, grommets, guides, dimensions nor a
  finished size are on.

## Border

- The page grows by the border on every side and the design stays where
  it was on the area; master layers are not moved. With Selection, the
  page takes the selection's box plus the border, and the objects move
  so the box sits inside the border.
- Mirror and Stretch are built from a render of the area itself (at up
  to about 4000 pixels on its longest side, 10 to 150 dpi), placed as
  bitmaps behind the content so the original objects stay editable. The
  area is drawn whole even where it reaches past the page: a selection
  larger than the page (a big imported photo) mirrors its own edges. It
  used to be cut from a render of the page, so the first run on such a
  selection mirrored strips from inside it, and only a second run,
  once the page had grown around it, came out right (#1283).

## Grommets

- Hairline circles of the diameter, drawn on a new layer with a
  localised name, with the border.
- Count mode places the number per edge (corners included); spacing
  mode one every spacing along each edge. Corner marks are shared by the
  two edges that meet there; a page too small for the margin and
  diameter gets no marks: the grommets have room when the inset of
  their centres from the outer edge (the margin plus the radius, or
  half the border when they go in it) is at most half the final page's
  width and height (`border_grommet::grommets_fit`). Without room the
  preview says so and OK reports it in the status bar instead of "0
  grommet marks" (#1332,
  `border_grommet::tests::grommets_without_room_say_so_and_the_preview_tells_the_border_kinds_apart`).
- Marks are placed on the page after the border has been applied.
- Rings round a printed dot (#4811): each grommet is a ring of its size
  filled brass yellow with a white hole, both hairline-outlined and
  named Grommet and Grommet hole, on a second new layer, **Banner guides
  (not printed)**, that does not print and lies under the printed layer;
  on the printed layer only a dot of the dot's size, black or white, no
  outline, named Grommet dot. The finished edge, the safe area and the
  dimensions go on the guides layer too. The printed file keeps only the
  dots to punch on, and nothing has to be deleted before printing.
  Without rings, guides or dimensions there is no guides layer.

## Checks (tests in `border_grommet.rs`)

- `a_banner_is_set_up_in_one_go`: a 72 x 24 in finished size with Set up
  a banner gives a 74 x 26 in page with the design centred, grommet
  centres 1.5 in in from the page's edges, 4 along the top, as many
  rings and holes on the non-printing guides layer as dots on the
  printed one, the hem edge (no fill, no outline) on the printed layer,
  the finished edge (1 in in) and the safe area (2 in in) and two
  dimensions on the guides layer.

- Given a 300 x 200 mm page with only Corners on, then the four centres
  are inset from each corner by the margin plus the radius.
- Given the same page at 100 mm spacing, then six marks: three along the
  top and bottom edges, two along the sides, corners not duplicated.
- Given a count of 3 per edge, then eight marks (four shared corners),
  with one at the middle of each side.
- Only the top edge gives marks on the top only; Use border area centres
  them in a 40 mm border at 20 mm from the edge, and without a border
  the margin applies.
- A selected rectangle with Selection and a 10 mm solid border becomes a
  page 20 mm larger than its box, with the box's corner at (10, 10), and
  two grommets per edge in the border give four marks.
- The final page size and the border rectangles follow from
  `area + 2 x border`.
