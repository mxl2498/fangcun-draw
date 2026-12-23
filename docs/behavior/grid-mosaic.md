# Grid and mosaic

The Grid effect (Effects panel, Layer effects list; `Effect::Grid`)
repeats an object in columns and rows, live: the object itself is the top
left cell and every other cell is a copy that follows it. Its mosaic
options (#4624) are kept in `GridMore`, written to the file only when one
differs from the default, so drawings made before read and save the same.

## Cells

Columns and rows (up to 100 a side, 2500 cells) go right and down from
the object. **Gap H** and **V** are the spaces between cells (less than
nothing overlaps them). **Random gap** adds to each gap between two
columns, and between two rows, a random share of that many mm, the same
for one seed (**New random** picks another seed). **Shift rows** moves
every other row right and the **Columns** field beside it every other
column down, in mm, or with **Offset in %** in percent of the cell's width and
height; ticking it converts the values so nothing moves.

## Mirror every other

Four boxes flip every other copy: odd columns left to right (**Column,
across**) or top to bottom (**Column, up and down**), odd rows the same
(**Row, across**, **Row, up and down**). A copy flipped twice the same
way (an odd column on an odd row with both "across" boxes) is not
flipped. Each copy is flipped about its own centre (`grid_cell_mirror`).

## Size and rotation

**Size** goes from 100 % at the top left cell to the value beside it,
and **Rotation** from no turn to the angle beside it, by one of five
ways: Uniform (every copy but the first at the value), Top to bottom
(by row), Left to right (by column), Diagonal (by column plus row) and
Random (a random share per copy, by the seed). Each copy is scaled and
turned about its own centre, and the cells stay centre to centre at the
original step, so smaller copies leave wider gaps
(`grid_cell_scale_turn`).

**Minimize gaps** (Top to bottom or Left to right with no rotation)
packs the rows or columns instead: each row (or column) takes its
copies' scaled height (or width), so the gaps stay as typed.

## Linked fills

With **Link fills**, a gradient or pattern fill is laid out once over the
whole mosaic's box instead of again in every cell: every copy shows its
part of one fill (`link_grid_fills`, using `Fill::keep_in_place`).

## Handles

With the Pick tool, the round handles on the second column and the second
row drag the gaps, the square past the last corner drags out more or
fewer cells, and the diamond on the left edge of the second row drags the
row shift (in mm or %) (`grid_handles::tests::handles_drag_gaps_and_count`).

Effects > Flatten Effects makes the copies ordinary objects, to edit
them one by one.

Tests: `live::tests::grid_mosaic_options_mirror_scale_turn_and_link`,
`grid_handles::tests::*`.
