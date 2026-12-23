# Panel grid

Panels can lay out their options on a twelve-column grid
(`ui::form_grid`, #4540), so the labels, fields and buttons of every row
start at the same places, whatever their texts.

- `form_grid::row(ui, |r| ...)` lays out one row across the room left
  in the panel. `r.col(span, |ui| ...)` adds a column spanning `span` of
  twelve, `r.label(span, key)` a label column (the text of `key` without
  its colon, dimmer, right-aligned against the field after it),
  `r.skip(span)` an empty one.
- Columns are `(width + gutter) / 12 * span - gutter` wide with a gutter
  of 6 points, so a 4 and an 8 split the row at a third and end at its
  right edge.
- Columns adding up to more than twelve go on to a new line under the
  lowest column so far.
- A panel narrower than 180 points stacks every column on a line of its
  own, full width, labels left-aligned, so nothing is cut.
- The top of the Properties panel uses it: x and y, then w and h, each
  label one column and its value five, then the area and the length or
  perimeter with a label of four columns and the value of eight.

Tests: `ui::form_grid::tests`.
