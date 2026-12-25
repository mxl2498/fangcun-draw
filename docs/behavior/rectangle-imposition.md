# Rectangle imposition preview

Open **Print > Layout > Rectangle imposition preview**. The same calculator
is available under Layout in Print Preview. It has no dedicated shortcut.
It starts with the active page as the trimmed product, the selected paper
(or page size), the current horizontal gap, enabled bleed and copy count.
Quarter turns are allowed initially. Edits are temporary and do not change
the document, undo history, printer settings or print output.

All dimensions are in millimetres. The paper is the usable rectangle entered
by the operator. Subtract any printer margins and marks before entering it.
Each item includes bleed on all four sides. The gap separates adjacent
bleed boxes. The horizontal capacity is
`floor((paper width + gap) / (trim width + 2 * bleed + gap))`.
Use heights for rows. Turning swaps both trim dimensions for the whole grid
only if more pieces fit. Equal capacities keep the original orientation.
The result does not mix orientations.

Divide copies by capacity and round up for sheets. Spare width and height
describe a full grid, excluding all occupied bleed boxes and intervening
gaps. Choose a sheet number to see its actual copy count. The last sheet
fills from the top left by rows. Very dense previews above 2,048 copies
show occupied bands. A sheet that cannot hold one copy shows a warning.

## Reproduction with synthetic measurements

1. Enter 60 x 30 on 210 x 297, gap and bleed zero, 30 copies. With rotation
   on, check 7 x 4, 90 degrees, spare 0 x 57, two sheets of 28 and 2.
   With rotation off, check 3 x 9, two sheets of 27 and 3.
2. Enter 40 x 30 on 86 x 66, gap 2, bleed 1, four copies. Check 2 x 2,
   one sheet and zero spare on both axes.
3. Enter 110 x 70 on 100 x 60, gap 3, bleed 2, five copies. Check that
   no copy fits and no previous grid remains.
4. Cancel Print. Check the page size, drawing contents and undo history
   against their starting values.

![Rotated, exact and oversize examples](../fangcun/reports/img/p05-rectangle-preview.png)

The image shows the three cases in an isolated egui render using the
wizard and number field with synthetic page and printer inputs. It does
not establish that the complete desktop print dialog has been tested.
