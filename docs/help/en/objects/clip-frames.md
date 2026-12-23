# Placing objects inside a frame

A **clip frame** is a closed object that holds other objects and shows only
the parts of them that lie inside it, like a picture in a window. The frame
keeps its own fill and outline; the objects inside stay whole and can be
taken out again. The commands are in [[menu.object > menu.object.clip_frame]].

## To place objects inside a frame {#place-inside}

1. Select the objects to place inside.
2. Choose [[menu.object > menu.object.clip_frame > menu.object.clip_frame_place_inside]].
3. Click the closed object that will be the frame.

The objects keep their position. You can also drag the objects onto the frame
with the right mouse button and choose to place them inside; see
[Dragging with the right button](selecting.md#right-drag), or drag them onto
the frame with the [[tool.pick]] tool holding <kbd>W</kbd> or <kbd>Alt</kbd>
before you release.

Holding <kbd>W</kbd> while you drag, any closed object under the pointer can
take the objects too: it becomes a new clip frame holding them, as a drop on
its row in the Objects panel makes it. A clip frame inside another one takes
objects the same way, from the page or from the Objects panel.

To give other objects the same contents as a clip frame, select them, choose
Object > Clip Frame > Copy Contents From and click the clip frame: each
selected object becomes a clip frame holding a copy of its contents, placed
as they sit in the frame clicked.

## Editing what is inside {#edit-contents}

- [[menu.object.clip_frame_edit]] enters the frame: only the objects inside
  can be edited, the rest of the page is dimmed and the frame shows as an
  outline. [[menu.object.clip_frame_finish]], the button on the property
  bar, or <kbd>Ctrl</kbd>+click off the objects inside leaves it.
- [[menu.object.clip_frame_extract]] makes the objects inside ordinary
  objects again; the frame stays, empty.
- Right-click a frame for [[menu.object.clip_frame_edit]] and
  [[menu.object.clip_frame_extract]]; while you edit, the right-click menu
  (on the contents or the empty page) has [[menu.object.clip_frame_finish]].
  <kbd>Ctrl+Shift+F3</kbd> enters the selected frame and leaves it again.
- [[menu.object.clip_frame_lock]] (on at first): moving, scaling or rotating
  the frame takes the contents along. Turned off, the frame moves alone and
  the contents stay where they are on the page.
- [[menu.object.clip_frame_fit_center]], [[menu.object.clip_frame_fit_proportional]],
  [[menu.object.clip_frame_fill_proportional]] and
  [[menu.object.clip_frame_stretch]] move the contents of each selected frame
  to its middle, scale them to fit inside it or to cover it keeping their
  proportions, or stretch them to its box. They are also on the bar shown
  over a selected frame (Fit Contents) and can take shortcuts in
  [Customization](../customize/customization.md).

Double-clicking a frame with the [[tool.pick]] tool, or <kbd>Ctrl</kbd>+click
on it, also enters it, with the object under the pointer selected; see
[Focus mode](focus-mode.md).

While you edit the contents, the dimmed objects outside the frame cannot be
picked (by a click, a marquee, Select All or <kbd>Tab</kbd>). Undo stops at
the start of the edit: undoing past it leaves the edit with the frame as it
was; redo enters it again, and undoing Finish goes back into it. The frame's
outline stays in view the whole time, in orange dashes, so the contents can
be placed where the frame will show them.

## Drawing inside a shape {#draw-inside}

To draw straight into a shape instead of placing objects in it afterwards,
select one closed shape (a rectangle, ellipse, polygon, closed curve or a
frame), pick a drawing tool, such as Freehand, Bezier, Brush Strokes or
Rectangle, and click [[toolbar.draw_inside]] at the end of its property bar.
Draw as usual; the rest of the page waits out of reach. Click
[[toolbar.draw_inside]] again, or Finish Editing Contents, and what you drew
goes inside the shape, clipped by it.

[[toolbar.draw_behind]], beside it, puts what you draw behind the selected
objects of the layer instead of on top, or at the back of the layer when
nothing there is selected. What you have just drawn is selected, so the next
shape goes behind it in turn. Click it again to draw on top.

**Object > Clip Frame > Photo Collage** fills a
shape with pictures, like the pieces of a puzzle. Select the pictures (or
any objects) and the shape to fill, a heart, a letter, a circle or a
rectangle: the largest selected object is the shape. Its inside is split
into a grid of cells, as many as the pictures need, each cut to the shape;
every cell is a clip frame that its picture fills with its proportions
kept. Set the gap between the cells, rounded corners, a border of any width
and colour, and a shadow; with **Repeat pictures** on, the pictures are used
again until every cell is full. The window counts the cells. The cells are
grouped, the pictures leave the page and the shape stays behind the
collage; it is one undo step. To swap a picture, edit the cell's contents as
any clip frame.

## Opacity masks {#opacity-mask}

[[menu.object > menu.object.clip_frame > menu.object.clip_frame_opacity_mask]]
turns the selected clip frames into opacity masks: the frame is no longer
drawn, and its brightness decides how much of the contents shows: fully where
it is white, not at all where it is black, and nothing outside the frame.
Fill the frame with a gradient for a soft fade. [[menu.object.clip_frame_invert_mask]]
swaps that, so black shows. Choose the command again to turn the mask back
into a plain frame.

## Empty frames {#empty-frames}

Right-click an object and use its frame type commands:

- **Create empty clip frame** turns each selected object into an empty clip
  frame, ready to hold objects.
- **No frame** turns an empty clip frame back into the object it was.
- **Create empty text frame** replaces the object by an empty paragraph text
  frame of its size, ready for the [[tool.text]] tool.

Cropping a bitmap with the [[tool.crop]] tool or the [[tool.shape]] tool also
places it in a clip frame; see [Cropping, cutting and erasing](../lines-shapes/cut-and-erase.md#crop).
