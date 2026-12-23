# Bend with pins

Bend with Pins bends objects as if they were a sheet of rubber held down at
a few points. Stick pins in the objects, drag them, and the objects follow:
one pin moves them, two turn them, more bend them. Near each pin a part keeps
its shape and only turns, so arms, tails, ribbons and lettering bend
naturally.

## Bending objects {#bend}

1. Select the objects (curves, shapes, text, groups or bitmaps).
2. Choose [[menu.effects > menu.effects.bend_pins]] to open [[pins.title]].
3. Click the objects in the preview to stick pins: one where a part should
   stay, one on each part to move.
4. Drag a pin to its new place (a drag from an empty spot sticks a pin
   there and moves it). The preview shows the objects themselves, pictures
   too, with their outlines as they were in grey and bent in blue, and a
   mesh that bends with them (untick **Show mesh** to hide it). Right
   click a pin to take it out; [[pins.clear]] takes them all out.
5. When a pin is let go, the drawing shows the objects bent, so the result
   can be seen at its real size; untick **Preview** to see them as they
   are. Cancel puts them back.
6. Click OK.

The window can be made larger by its corner or its maximize button. In the
preview, the mouse wheel zooms about the pointer and the middle button
drags the view; [[pins.fit]] shows the whole selection again.

The objects become curves (their envelope, perspective and distortion made
part of the curves) and bend, in one step to undo. Every side is cut into
short curves first, so a long straight side bends smoothly.

## How far a pin holds {#reach}

[[pins.reach]] sets how fast a pin's hold fades with distance. Low values
spread the bend over the whole object; high values keep each part close to
the pin nearest it, with the bend between the pins.

**Mode** sets how the parts between the pins give: **Rigid** keeps every
part's shape and only bends it, **Flexible** lets parts grow and shrink
evenly as the pins spread or close, and **Distort** also lets them stretch
and slant. A bitmap bends as a picture, its pixels following the pins.
Pins also bend a picture in the image editor: tick **Pins** in its Distort
panel and use the warp tool.
