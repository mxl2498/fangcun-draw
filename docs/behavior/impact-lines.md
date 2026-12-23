# Impact lines

Object > Insert > Impact Lines draws the burst of lines that marks a
blow, a shout or speed, as one filled curve (#4850):

- Kind: Radial (rays round an empty middle, pointing at it) or Parallel
  (lines side by side, the right ends lined up, as speed lines).
- Rays: how many (48 at first).
- Size: the outer diameter of the burst, or the length and height of
  the parallel lines (150 mm).
- Empty middle (radial only): the diameter left free in the middle
  (60 mm); a shorter ray stops further from the middle.
- Width: a ray's width at its widest end (3 mm).
- Length variation and Width variation, 0 to 100 %: how much the rays
  differ at random (40 % and 50 %); 0 makes them all alike.
- Rotation, colour (black), and Taper to a point: on, each ray narrows
  to a point at its inner end; off, it keeps its width.
- Shuffle picks another random spread; the same settings always give
  the same lines.

OK puts the lines in the middle of the page as one curve named "Impact
lines", one closed part a ray, filled and without outline, selected, in
one undo step. The dialog keeps its settings for the next time
(`ui::impact::tests`). F1 opens the Shape Generator help page.
