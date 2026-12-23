# Pattern along path

[[effect.path_pattern]] lays a pattern (one or more objects) along a path
and bends it with the path: a chain along a curve, a braid round a frame,
leaves along a stem, a border of ornaments round a circle. The effect stays
live: edit the path, the settings or the pattern object, and the copies
follow.

## Laying a pattern {#apply}

1. Draw the pattern and the path. The path can be open or closed; a
   closed path is followed all the way round with no seam.
2. Select both. When one of them is an open line, it is the path;
   otherwise the one with the longer outline is the path.
   You can also select only the path and copy the pattern to the clipboard.
3. Choose [[menu.effects > menu.effects.path_pattern]], or click
   [[path_pattern.apply]] in the [[docker.path_pattern]] panel.

The pattern object stays where it is and stays linked to the effect: change
its shape or colours and every copy along the path changes too. Move it off
the page or hide it if you don't want to see it.

## Settings {#settings}

The [[docker.path_pattern]] panel shows the settings of the selected path:

- [[path_pattern.copies]]: [[path_pattern.single]],
  [[path_pattern.single_stretched]] (one copy over the whole path),
  [[path_pattern.repeated]] (as many copies as fit) or
  [[path_pattern.repeated_stretched]] (copies stretched a little so they
  fill the path with no gap at the end).
- [[path_pattern.width]]: the pattern's width across the path, in %.
- [[path_pattern.spacing]]: the space between copies; below zero they
  overlap.
- [[path_pattern.normal_offset]] moves the pattern sideways off the path,
  [[path_pattern.tangent_offset]] moves the first copy along it.
- [[path_pattern.relative]]: the spacing and offsets as a share of the
  pattern's size, so they keep their look when the pattern changes size.
- [[path_pattern.vertical]] lays the pattern by its height,
  [[path_pattern.flip]] mirrors it across the path,
  [[path_pattern.reverse]] runs it from the path's end and
  [[path_pattern.show_path]] keeps drawing the path under it.

When the path bends tighter than the pattern is wide, some copies fold over
themselves and the panel says so: make the pattern narrower or the bends
wider.

## The pattern {#pattern}

[[path_pattern.select_pattern]] selects the pattern object to edit it.
[[path_pattern.swap]] uses the pattern as the path and the path as the
pattern. [[path_pattern.unlink]] keeps a copy of the pattern inside the
effect, so later changes to the object no longer reach it.
[[path_pattern.paste]] takes the objects on the clipboard as the new
pattern, and [[path_pattern.remove]] takes the effect off.

To edit the copies one by one as ordinary objects, choose
[[menu.effects > menu.effects.flatten]].
