# Pattern Along Path

Pattern Along Path (#4586) lays one or more objects, the pattern, along a
path and bends them with it, live: the path keeps its nodes and can still
be edited, and the copies follow every change to it, to the settings and
to the pattern object itself. It is Effect `pathpattern` in the effect
stack (Effects panel), applied from Effects > Pattern Along Path or the
Pattern Along Path panel (Effects menu, panel list).

## Applying

- Two objects selected: when one of them is an open line it is the path;
  otherwise (both open or both closed) the one with the longer outline is
  the path. The other is the pattern.
- One object selected and objects on the clipboard: the selected object
  is the path, the clipboard objects the pattern.

Apply puts the effect on the path in one undo step ("Pattern Along
Path") and opens the panel. With two objects selected the pattern object
stays on the page, and the effect keeps its id: the effect holds a copy
of it (in the path's parent space, like a blend's ends) that is brought
up to date once per change of the drawing, by amending the step that
changed it, so editing the pattern object updates every copy without an
extra undo step (`path_pattern_app::tests::a_pattern_applied_to_a_line_follows_its_object`,
`the_pattern_comes_from_the_clipboard`).

## Laying the copies

The path is measured by arc length (`path_pattern::Track`: its segments
as cubics, a table of lengths along each). The pattern's box gives its
length along the path (its width, or its height with **Vertical
pattern**) and its thickness across it. Each copy is cut finely along
its length first, so long straight sides bend smoothly, and every point
then goes to `P(s) + n(s) * d`, where `s` is how far along the path the
point lies, `P` the point of the path there, `n` its normal and `d` how
far the point is from the pattern's centre line (times **Width** %). An
open path is carried on straight past its ends, so a copy hanging over
an end is not folded; a closed path wraps round with no seam, the last
copy meeting the first.

| Copies | Copies laid | Length of each |
|---|---|---|
| Single | 1 | the pattern's own |
| Single, stretched | 1 | the whole path |
| Repeated (default) | as many whole copies as fit with the spacing | the pattern's own |
| Repeated, stretched | as many as fit, rounded to the nearest | stretched so they fill the path end to end |

**Spacing** is the gap between copies (below zero they overlap).
**Normal offset** moves the pattern off the path along the normal and
**Tangential offset** moves the first copy's start along it. With
**Values in pattern units** these three are shares of the pattern's
length (spacing, tangential) or thickness (normal) instead of lengths;
ticking or unticking it converts the values so the copies stay where they
are. **Flip** mirrors the pattern across the path, **Reverse direction**
runs the copies from the path's end, **Show path** keeps drawing the path
under the copies (as it was before the effect, below them).

Fills, outlines and colours of the pattern are kept; the copies are drawn
as one group in place of the path (`path_pattern::tests::*`:
`repeated_copies_line_up_along_a_straight_path`,
`single_stretched_and_offsets`, `copies_bend_round_a_circle`,
`the_effect_draws_the_pattern_in_place_of_the_path`).

## Tight bends

Where the path's radius of curvature (from its first and second
derivatives) is smaller than the distance of the pattern's far edge from
the path (half its thickness times Width, plus the normal offset), the
copies fold over themselves there. The panel then shows a warning in orange
(`path_pattern::bends_too_tight`).

## Brush settings

With Options > Edit > Brush settings in Pattern Along Path on (off by
default, #5233) the panel shows a Brush section, so the same effect
works as a stretched, a scattered or a tiled brush. Every value is off
at 0, so documents saved before draw the same.

- Kept ends (0 to 49 %): the share of the pattern at each end that keeps
  its own length when the copy is stretched; only the middle stretches,
  so a tip or a serif keeps its shape on any length
  (`kept_ends_keep_their_length_when_the_copy_stretches`).
- Random size, turn, spacing, offset and hue: each copy gets its own
  amount, up to the value asked either way (size in percent, turn in
  degrees, spacing in percent of a copy's length, offset in percent of
  the pattern's height across the path, hue in degrees round the hue
  circle). Seed sets the random amounts: the same seed always scatters
  the same way, New picks another
  (`scattered_copies_vary_and_the_seed_repeats_them`,
  `scattered_hue_turns_each_copys_colours`).
- Fit each side: the pattern is laid again from every corner sharper
  than 30 degrees, so each side is filled on its own from corner to
  corner; with stretched copies no copy bends round a corner. A closed
  path with no sharp corner stays one run
  (`fitted_sides_start_again_at_each_corner`).

The panel shows the section only with the option on
(`brush_settings_show_with_the_option_and_shape_the_copies`).

## The panel's buttons

- **Select Pattern**: selects the linked pattern object.
- **Swap**: the pattern object becomes the path and the path the pattern
  (both need to be on the page).
- **Unlink**: the effect keeps its copy and forgets the id, so later
  changes to the object no longer reach it.
- **Paste Pattern**: the clipboard objects become the pattern (embedded).
- **Remove**: takes the effect off; the path is left as it was.

Every change made in the panel is one undo step; a drag on a number is
one step however long it lasts (`settings_swap_and_remove`). Effects >
Flatten Effects makes the copies ordinary objects.
