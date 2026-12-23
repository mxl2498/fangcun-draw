# Tool options

[[menu.tools > menu.tools.options > menu.tools.options_tools]] sets how tools
behave and what new objects they draw. Most of these values are also on the
property bar of each tool.

## Pick {#pick}

![The Pick tool options](../../img/customize-tool-options-pick.png)

- [[options.crosshair_cursor]]: the pointer is a cross hair.
- [[options.treat_all_filled]] (on): clicking inside an unfilled object
  selects it.
- [[options.marquee_touching]] (off): a marquee also selects the objects it
  only touches; <kbd>Alt</kbd> then selects only those wholly inside.

- [[options.ctrl_shift_keys]] [[options.keys_traditional]]: [[options.keys_traditional_tip]]
  [[options.keys_windows]]: [[options.keys_windows_tip]]

## Eraser {#eraser}

![The Eraser tool options](../../img/customize-tool-options-eraser.png)

[[options.eraser_width]] (6.35 mm at first), and [[options.eraser_round]] or
[[options.eraser_square]].

[[options.eraser_reduce_nodes]]: [[options.eraser_reduce_nodes_tip]]

## Zoom and Pan {#zoom-pan}

![The Zoom and Pan options](../../img/customize-tool-options-zoom-pan.png)

- [[options.zoom_right_button]]: [[options.zoom_out]] (at first) or the
  [[options.context_menu]].
- [[options.wheel_action]]: [[options.wheel_zoom]] or [[options.wheel_scroll]].
- [[options.zoom_relative_1to1]] (on): zoom 100% is the real size at the calibrated screen
  resolution; off, it is 96 pixels per inch.
- [[options.wheel_center_mouse]] (off): a wheel zoom brings the spot under the pointer
  to the middle of the view, and the pointer with it.
- [[options.smooth_zoom]] (on): a wheel notch zooms in a short glide instead of a
  jump; the faster you turn the wheel, the shorter the glide. Off, each notch
  zooms at once.
- [[options.light_zoom]]: [[options.light_zoom_tip]]
- [[options.pan_reuse]]: [[options.pan_reuse_tip]]
- [[options.sharpen_reduced]]: [[options.sharpen_reduced_tip]]
- [[options.tiny_text_strips]]: [[options.tiny_text_strips_tip]]
- [[options.wheel_zoom_step]] how much one notch zooms in or out, from 1 to 100
  percent (15 % at first).
- [[options.pan_right_button]] [[options.zoom_out]] or the [[options.context_menu]] (at first).
- [[options.pan_inertia]] (off): a pan you let go of while the pointer is still
  moving keeps the view sliding the same way and easing out, as a flick does.
  A click or the wheel stops it. It works for the Pan tool, the middle button
  and two fingers.

## Freehand/Bézier {#curves}

![The Freehand/Bézier tool options](../../img/customize-tool-options-curves.png)

- [[options.freehand_smoothing]]: 0 to 100 (50 at first).
- [[options.join_within]]: how close to an end node a line must start to
  continue the curve (5 screen pixels at first). See
  [Continuing a curve](../lines-shapes/lines.md#continue).

- [[options.pen_preview]] and [[options.pen_auto_add_delete]] (both on) for
  the [[tool.pen]] tool; see [Pen](../lines-shapes/lines.md#pen).
- [[options.pen_tablet]]: [[options.pen_pressure]] (on); see
  [Drawing with a graphics tablet](../lines-shapes/pen-pressure.md).

- [[options.corner_threshold]]: [[options.corner_threshold_tip]]
- [[options.straight_threshold]]: [[options.straight_threshold_tip]]

## Shape Recognition {#shape-recognition}

![The Shape Recognition tool options](../../img/customize-tool-options-shape-recognition.png)

[[recognize.recognition]] and [[recognize.smoothing]] of the Shape
Recognition tool, from off to highest, as on its property bar.

## Rectangle {#rectangle}

![The Rectangle tool options](../../img/customize-tool-options-rectangle.png)

[[options.rectangle_corners]]: [[toolbar.corner_round]],
[[toolbar.corner_scallop]] or [[toolbar.corner_chamfer]], the four corner sizes
and [[toolbar.corners_together]]. [[options.scale_corners]]:
[[toolbar.relative_corners]].

## Ellipse {#ellipse}

![The Ellipse tool options](../../img/customize-tool-options-ellipse.png)

[[options.ellipse]], [[options.pie]] or [[options.arc]], with the
[[options.starting_angle]] and [[options.ending_angle]].

[[options.arc_direction]]: [[options.counterclockwise]] / [[options.clockwise]].
[[options.arc_direction_desc]]

## Polygon {#polygon}

![The Polygon tool options](../../img/customize-tool-options-polygon.png)

[[options.number_of_points]] and [[options.sharpness]].

## Graph Paper {#graph-paper}

![The Graph Paper tool options](../../img/customize-tool-options-graph-paper.png)

[[options.rows]] and [[options.columns]] of the grid; **Radial** draws a radial
grid of **Rings** and **Spokes** instead.

## Spiral {#spiral}

![The Spiral tool options](../../img/customize-tool-options-spiral.png)

[[options.revolutions]], and [[options.symmetrical_spiral]] or
[[options.logarithmic_spiral]].

[[options.spiral_expansion]]: [[options.spiral_expansion_tip]]
[[options.spiral_preview_tip]]

## Table {#table}

![The Table tool options](../../img/customize-tool-options-table.png)

[[options.rows]] and [[options.columns]] of new tables.

## Dimension {#dimension}

![The Dimension tool options](../../img/customize-tool-options-dimension.png)

How the label of new dimensions reads: [[dimension.precision]],
[[dimension.units]], [[dimension.show_units]], [[dimension.prefix]] and
[[dimension.suffix]]. Dimensions already drawn keep their label; select one
and use the property bar to change it.

[[options.dimension_style]]: [[options.decimal]] / [[options.fractional]].
[[options.dimension_style_tip]]

## Angular Dimension {#angular-dimension}

[[dimension.precision]], [[dimension.show_units]], [[dimension.prefix]] and
[[dimension.suffix]] of new angular dimensions.
[[options.angular_units_tip]]

## Connector {#connector}

![The Connector tool options](../../img/customize-tool-options-connector.png)

[[connector.radius]] of new rounded connectors (3 mm at first).

[[options.connector_gap]]: [[options.connector_gap_tip]]

[[options.connector_geometric_anchors]]: [[options.connector_geometric_anchors_tip]]

## Mesh Fill {#mesh-fill}

![The Mesh Fill tool options](../../img/customize-tool-options-mesh-fill.png)

[[options.columns]] and [[options.rows]] of the grid a new mesh fill starts
with (2 by 2 at first).
