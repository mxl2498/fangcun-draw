# Table tool and Table submenu

## Drawing

- Text > Table > Create New Table (and Object > Create > New Table): Number of
  Rows, Number of Columns, Height and Width in the document's units
  (100 x 75 mm at first; the last values are offered again), "?", OK
  and Cancel. OK places the table at the page centre and selects it
  (`ui::dialogs::tests::create_new_table_takes_rows_columns_and_size`).
- Property bar: rows (default 3), columns (default 4), cell fill (off by
  default; a colour when on), border width (hairline by default),
  border colour and style (solid, dashed, dotted), then the hint. With a
  table selected, the fields edit that table: Rows and Columns show its
  counts and change them, rows added at the bottom as tall as the last
  one or taken away there, columns at the right as wide as the last one,
  the other cells keeping their text and formatting, one "Table Rows" or
  "Table Columns" undo step each (#1680,
  `table::tests::the_bar_counts_resize_the_selected_table`); otherwise
  the fields set the defaults for the next one. With cells selected the
  bar acts on them (see "Selected cells" below).
- A table selected with the Pick tool shows the same fields after the
  object fields (X, Y, W, H), without the hint, so its rows, columns,
  fill and borders change without a change of tool (#1680,
  `ui::table_bar::tests::a_table_selected_with_the_pick_tool_shows_the_table_fields`).
- Drag on empty canvas: a table with equal row heights and column
  widths filling the rectangle (a drag smaller than 1 mm either way
  draws nothing). Cells have a 1 mm margin on every side.
- A drag that starts over a table (or on its lines and edge pointers)
  never draws a second table on top.

## Selecting cells

The Table tool works on the table being edited, else the selected one.
The reach of its lines and edge pointers is 4 screen points.

- Click in a cell: it becomes the active cell (the caret goes to the
  character under the pointer) and the only selected cell.
- Drag inside a cell (Table tool, or Text tool): the caret goes where
  the drag starts and the drag selects the cell's characters up to the
  pointer; once the pointer leaves the cell it selects cells as below
  (#5484).
- Drag across cells: the block from the cell where the drag began to
  the cell under the pointer; past the table's edge the edge cells are
  taken. A block always grows to take in whole merged cells.
- Ctrl+click adds a cell to the selection, or takes a selected one out
  (the last one stays). Shift+click selects the block from the active
  cell to the clicked one.
- Just left of the table's left edge the pointer is an arrow pointing
  right: a click selects that row (Shift+click: the rows from the active
  one to it). Just above the top edge the arrow points down and a click
  selects that column. At the top-left corner a click selects every
  cell. The zones reach 3 times the line reach outside the edge and
  half of it inside.
- Ctrl+A in a cell selects its text; pressed again (or in an empty
  cell) it selects every cell of the table.
- Tab and Shift+Tab move to the next and previous cell, skipping cells
  covered by a merged one. Options > Tools > Table sets the order
  (along the rows, the default, wrapping to the next row; or down the
  columns, wrapping to the next column) and what Tab does: move to the
  next cell (default) or type a tab character into the cell, where
  Ctrl+Tab still moves on and Shift+Tab moves back.
  (`table_tool::tests::tab_options_insert_a_tab_or_go_down_the_columns`)
- Text > Table > Select: cell, row, column, table.

## Moving rows and columns

When the selection is one or more whole rows (or whole columns), but
not the whole table, a drag that starts inside it moves them: a line
shows where they would go (the row or column line nearest the
pointer) and the release puts them there in one "Move Rows" or "Move
Columns" undo step; they stay selected. A move that would cut a merged
cell does nothing and says so on the status bar.
(`table_tool::tests::selected_rows_and_columns_move_by_dragging`)

## Resizing

- Over a column line the pointer shows the column resize arrows, over a
  row line the row resize arrows. Dragging an inner column line moves
  width from one of its columns to the other (the table keeps its
  width); dragging the right edge resizes the last column. A row line
  works the same way down the rows; the bottom edge resizes the last
  row, and the table's top stays put. No row or column gets smaller
  than 1 mm. A line shows the new place while dragging; the release is
  one "Resize Table" step.
- Scaling a table with the Pick tool (its handles, or the property bar's
  size and scale) resizes its rows and columns in proportion and leaves
  its text alone, as a paragraph text's frame does: the font size,
  spacing and cell margins stay, and the text flows anew in the cells.
  Turning, slanting and mirroring act on the whole table as before
  (#2433,
  `text_frames::tests::scaling_a_table_resizes_its_cells_and_keeps_the_text`).
- Property bar W and H (document units, with cells selected): the total
  width of the columns and the total height of the rows the selected
  cells cover; a new value is shared out over them in proportion. The
  table grows or shrinks to the right and downwards.
- Text > Table > Distribute: Rows Evenly and Columns Evenly share the total of
  the selected rows (columns) equally when the selection covers two or
  more; otherwise every row (column) of the table. The table size is
  kept.
  (`table_tool::tests::dragging_lines_resizes_and_undoes_in_one_step`,
  `table_tool::tests::bar_size_insert_n_and_split_n_follow_the_selection`)

## Table submenu

The right-click menu of a selected table (an imported spreadsheet too),
and of its cells while they are typed in, has a Table submenu with the
same Insert, Select and Delete submenus, Merge Cells, Unmerge Cells and
Split into Rows or Columns, acting the same way (#2976,
`table::tests::the_context_menu_has_the_table_commands`); Cut, Copy,
Paste and Delete stay where the menu has them.

With cells selected, the Table tool's property bar (and the bar of a
table picked with the Pick tool) has Merge Cells, Unmerge Cells, Split
into Rows and Split into Columns as pictures after the cell size, their
names in the tips, doing what the menu items do (#3393,
`ui::table_bar::tests::the_bar_merges_and_splits_selected_cells`).

- Insert: Row Above, Row Below, Column Left, Column Right insert as many
  rows (columns) as the selected cells cover, above the first or below
  the last of them (left of the first, right of the last); without a
  selection one. Rows..., Columns...: a dialog with the number (1 to
  100, the selection's count at first) and the side (above or below
  the selection; left or right of it). New rows and columns take the
  size of the row or column next to them; merged cells spanning the
  insertion line grow; the selected cells keep their place in the
  table.
- Select: cell, row, column, table.
- Delete: row, column, table (a table keeps at least one row and one
  column).
- Distribute: rows evenly, columns evenly (see Resizing).
- Merge Cells: the block the selected cells span (grown over merged
  cells) becomes one cell with the upper-left cell's background,
  borders and alignment, whose text is the texts of the merged cells in
  order. Unmerge Cells restores one cell per grid position; the text
  and fill stay in the top-left one.
- Split into Rows... / Split into Columns...: a dialog with the number
  of parts (2 to 100). The selected cells in the active cell's band
  (same first row and row span; for columns, same first column and
  column span) are split; for a single grid row (column) it becomes N
  equal ones, and the other cells of that row (column) span them; a
  merged cell of K rows (columns) splits without new grid lines when N
  divides K; otherwise the split is refused with a status message. The
  first part keeps the text; every part keeps the background,
  alignment and outer borders.
  (`table_bar::tests::the_count_dialog_inserts_and_splits`,
  `tracedraw_core::table::tests::split_a_cell_into_three_rows_and_columns`)
- Convert Text to Table (a dialog, #1276): paragraphs become rows; the
  cells are cut at commas, tabs, a user-defined separator (an empty one
  keeps each paragraph whole) or not at all (Paragraphs: one column, a
  row each). The dialog opens on tabs when the text has one, else on
  commas when it has one, else on Paragraphs, and shows the rows and
  columns the table will have. Cells are trimmed of spaces; closing
  empty paragraphs make no rows. The table takes the text's top left
  corner, its first style and at least its width (columns at least
  20 mm and as wide as their widest text on one line with the cell
  margins, rows 1.6 lines of the text's size).
  (`table::tests::text_becomes_a_table_by_its_separator`,
  `ui::dialogs::tests::convert_text_to_table_takes_the_chosen_separator`)
  Convert Table to Text: cells joined by tabs, rows by newlines.
- Every change is one `SetShapeKind` command after `Table::refit`, so the
  table rectangle always equals the sum of its rows and columns.

## Selected cells

With cells selected (the active cell counts), the property bar shows:

- W and H (see Resizing).
- Cell background: the active cell's fill (its own, else the table's);
  ticking it gives the selected cells white, unticking makes them
  transparent, the colour button sets their colour. A click on a
  palette colour with the Table tool fills the selected cells, not the
  table ("Cell Fill" undo step); so does one with the Pick tool
  (Ctrl+click) or the Shape tool for the cells they chose, while the
  table is the selection. A right click on a palette colour gives every
  border of those cells that colour, keeping the width and style the
  bar shows (No Color takes them away; "Cell Borders" undo step) (#2707).
  With characters selected in the cell being edited (a drag in it, or
  Shift+arrows), a palette colour goes to those characters instead: a
  click their fill ("Character Fill"), a right click their outline
  ("Character Outline"), each its own undo step (#5484).
- Border: which borders of the selected cells to set (All, Outside,
  Inside, Top, Bottom, Left, Right, Inner horizontal, Inner vertical),
  then the width (0 = no border), colour and style. Outside, Top,
  Bottom, Left and Right are the sides on the outline of the selection;
  Inside and the inner choices are the lines between two selected
  cells. Without selected cells the choice applies to every cell, and
  All sets the table's own border (cells lose their own settings).
- Options: cell margins (one value for every side, or Top, Bottom,
  Left and Right with "A margin for each side"), and Separated borders
  with a horizontal and a vertical spacing (1 mm each when switched on).
- Font, size, bold, italic, underline and alignment of the selected
  cells' text.

### Borders per edge

Every side of a cell has a border of its own: the table's border (the
default), none, or its own outline. A line shared by two cells takes the
setting of the cell that has one; when both do, the cell below (or to
the right) wins. Setting a side on the selection's outline also sets
the facing side of the cell across it when that one had its own
setting, so the new border shows. Lines inside a merged cell are not
drawn. With separated borders every cell draws its own box, smaller by
half the spacing on each side, and the table's border draws the table's
outline.
(`tracedraw_core::table::tests::outside_borders_of_a_selection_take_their_own_stroke`,
`tracedraw_core::table::tests::each_border_choice_picks_its_sides`,
`tracedraw_core::table::tests::separated_borders_shrink_cells_and_draw_the_outline`)

### Text of several cells

The Text docker shows the active cell's text. Its character settings
(font, style, size, kerning, underline, fill) and the property bar's
text fields change the selected characters of the cell being typed in;
with several cells selected they change every character of every
selected cell (one "Cell Text" step), and the alignment sets the cells'
alignment. Empty cells keep no style.
(`table_tool::tests::text_style_reaches_every_selected_cell`)

## Rounded corners

Options on the bar has Rounded corners (#4688): Square, The four outer
corners, The two top corners, The two bottom corners, Every cell with
gaps and Every cell touching, with a radius (3 mm at first, up to
200 mm). The outer lines stop where a rounded corner starts and an arc
of the corner's edge joins them; the radius drawn is no larger than the
outer rows and columns, so no inner line meets the curve, and the fill
of a corner cell rounds with it. Every cell with gaps switches on
separated borders (1.5 mm when they were off) and gives each cell's box
rounded corners; Every cell touching switches them off and rounds each
cell's box where the cells meet. One "Rounded Corners" undo step.
(`tracedraw_core::table::tests::rounded_tables_round_their_corners`)

## Table styles

Table > Table Styles and the Styles button on the bar give the whole
table a ready look in one undo step: Plain grid, Dark header, Banded
rows, Lines across, Minimal, Rounded, Rounded tiles and Totals row. A
style sets the table's border, the cells' fills and borders, bold
header text (white on a dark header), every other body row tinted,
rounding and spacing; the text, the rows and columns and their sizes
stay. The header is the first row, or the rows a merged cell of the
first row covers.
(`table_templates::tests::every_table_style_keeps_the_cells_and_differs`,
`table_templates::tests::banded_and_rounded_styles`,
`table_templates::tests::a_style_applies_in_one_undo_step`)

## A table in parts

A long table can be cut into parts that move on their own and joined
again (#4691). The commands are in the Table menu and the Table submenu
of the right-click menu; Options on the bar sets how many header rows
each later part repeats (1 at first, 0 for none).

- Split Table Here: with a cell of a row other than the first chosen
  (and no merged cell across the line above it), the rows above stay
  where they are and the rest becomes a table of its own 8 mm below,
  the header rows repeated on top, and is selected. A part can be split
  again; later parts keep their order.
- Attach Table Parts: every part joins the first one in order, the
  repeated header rows left out, and the other parts are deleted.
- Continue Table on Next Pages: the table keeps its place and is cut
  where it meets the bottom page margin (10 mm when the document has
  none); the rest goes on at the top margin of the next page, the
  header rows repeated, as many pages on as it takes. A part goes on
  the next page's layer of the same name (else its top layer); new
  pages, the size of the table's page, are added at the end. A table
  already in parts is joined first, so after editing it the command
  lays it out again. A table that fits is left alone with a note; a
  rotated or skewed one is refused. No cut goes through a merged cell,
  and a row too tall for a page still gets a page of its own.
- The parts carry `table_part` = "table/index/header rows" in their
  object data, so they find each other wherever they are. With a part
  selected, a dashed line joins each part on the page to the next one;
  a part whose next one is on another page says "Continues on page N",
  and the next one "Continued from page N". Nothing of this prints.
- Each command is one undo step.
(`tracedraw_core::table::tests::a_table_splits_into_parts_and_attaches_back`,
`tracedraw_core::table::tests::a_table_flows_into_parts_that_fit`,
`table_parts::tests::a_table_splits_at_a_row_and_attaches_back`,
`table_parts::tests::a_long_table_flows_onto_the_next_pages`,
`table_parts::tests::a_table_that_fits_does_not_flow`)

## Checks

- Given a 3 x 4 table, when cells are dragged from (0, 0) to (1, 2),
  then six cells are selected and (0, 0) is active
  (`table_tool::tests::drag_ctrl_and_shift_select_cells`).
- Given a selected row, when it is dragged to the bottom edge, then it
  becomes the last row and stays selected.
- Given a 3 x 4 table, when the first column line is dragged 9.8 mm to
  the right, then the first two columns are 39.8 and 20.2 mm wide and
  the table stays 120 mm wide; one undo restores them.

- Given a 3 x 4 table, when a cell is clicked and "abc" typed, then Tab,
  then the first cell holds "abc" and the second is active.
- Given rows 2, columns 5, a white cell fill and a 0.5 mm border on the
  bar, when a 100 x 40 mm rectangle is dragged, then the table has 2 x 5
  cells with that fill and border and is 100 mm wide.

## Typing in cells

With the Table tool, or the Text tool, a click in a cell makes it active
and puts the caret at the character under the pointer; the Text tool
makes no new text over the table, and a click off the table lets the
cell go (#2438,
`pick_drag_tests::the_text_tool_types_into_the_table_cell_clicked`). A
cell picked with the Shape tool (which a double click on a table with the
Pick tool chooses) shows the caret and takes what is typed as well (#5697,
`small_requests_tests::a_cell_picked_with_the_shape_tool_takes_what_is_typed`). The
bar's text fields (font, size, bold, italic, underline, alignment) show
those of the cell's text at the caret, read again when the caret, the
cell or the drawing changes; an empty cell leaves them (#5744,
`table_tool::tests::the_text_fields_show_the_text_at_the_caret_of_a_cell`). Typing, Backspace, Delete, Home, End,
Ctrl+Home/End, Ctrl+A and Ctrl+B/I/U work as in text editing (formatting
applies to the selected characters, or to the whole cell without a
selection); Enter adds a line, Tab and Shift+Tab move to the next and
previous cell, and the arrow keys step to the neighbouring cell at the
edges of the text. While a cell is active every key goes to it, so
letters never trigger canvas shortcuts. A row grows downwards (the table
top stays put) when its text needs more height than the row has; rows do
not shrink while typing. All keystrokes in one cell are one "Edit Cell"
undo step.

## Copy and paste with spreadsheets

(#4146, `table_clipboard::tests`.) Copying a table that is selected
alone (Ctrl+C, Edit > Copy) puts its cells on the system clipboard twice:
as text, one line per row with a tab between cells (a cell holding a
tab, a line break or a quote is quoted, its quotes doubled), and as an
HTML table whose cells carry their first characters' font, size, weight,
slant and colour, their own fill (else the table's) as background, their
alignment, and their merges. Spreadsheet apps paste either as cells.
TraceDraw keeps its own copy too, so pasting here still brings the table
itself. While cells are typed in, Ctrl+C with no characters chosen copies
the chosen cells the same way (the active cell alone when only it is
chosen).

Pasting cells copied in a spreadsheet app (text of two rows or more, each
with two cells or more separated by tabs) onto the page makes a new
table of them at the page's centre, selected: the first row bold,
numbers to the right, columns as wide as their texts, as an imported
sheet (one undo step). Other text still pastes as a text.

While a cell is typed in, pasted text that holds a tab, or several lines
ending with a line break (one column of a spreadsheet), goes over the
cells from the active cell to the right and down instead of into the
cell: rows and columns are added at the bottom and the right when the
table is too small, each cell keeps its text's look (an empty one takes
the active cell's), and the whole paste is one "Paste Cells" undo step.

## The workbook kept with a table

(#4143.) A table imported from an `.xlsx` workbook (File > Import, or
File > Open when the sheet fits one page) keeps the workbook itself; the
`.tdraw` file saves it with the table (in a packed file once, however
many copies of the table there are). A CSV or TSV file keeps nothing:
it has no workbook. Tables made here have none either; a workbook is
written from their cells when one is needed (`tracedraw_io::xlsx::
write_xlsx`: one sheet, each cell's text in its place, plain numbers as
numbers, merged cells merged).

## Editing a table in a spreadsheet program

(#4144, #4145, `table_external::tests`, `spreadsheet_editor::tests`.)
Table > Edit in Spreadsheet, the same command on the table's property
bar and in the right-click menu of a table selected alone, opens the
table's cells in a spreadsheet program. The command is named after the
program when it is known: "Edit in" and the program's name. The program
is the one chosen under Options > File Locations > Spreadsheet editor,
else the one the system opens `.xlsx` files with (on Windows the file
association's program and its friendly name; on Linux the desktop entry
`xdg-mime` names for the `.xlsx` media type, its Name and its program;
on macOS the application Launch Services gives for the `.xlsx` type).
The field shows the program the system has, and where it is.

The workbook goes to `table-<id>.xlsx` in TraceDraw's folder for
edited files (next to the system's temporary files, or a portable copy's
own folder): the workbook the table keeps while it still holds the
table's texts, so its formulas and formatting are kept, else one written
from the cells. Each time the program saves it (checked once a second
with the linked pictures), the table takes the sheet's texts in one
"Update from Spreadsheet" undo step: rows and columns are added or taken
away at the bottom and the right to fit the sheet, empty rows between
filled ones keep their place, each cell keeps its text's look (a new
cell takes the look of the nearest cell above it), and the saved
workbook is kept with the table. A file still being written is read
again the next second. The watch ends when the table is deleted or the
file is gone. Android hands the workbook to the app picked for
spreadsheets; the browser build has no command.
