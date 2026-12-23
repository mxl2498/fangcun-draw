# Envelope

An envelope is a frame of nodes around an object; the object is mapped
into it and follows when the nodes move. It is a live effect: the object
keeps its own geometry and the envelope can be edited, replaced or
cleared at any time (Effects > Envelope opens the Envelope panel,
Ctrl+F7).

## The frame

- A new frame has eight nodes: the four corners of the object's bounding
  box and the middle of each side, joined by straight segments. Nodes run
  from the bottom-left corner along the bottom, up the right side, back
  along the top and down the left side.
- Each segment, from a node to the next, is a cubic curve with two
  handles. Corners cannot be removed; other nodes can, down to four.
- The frame is kept in the object's own space, so moving, scaling or
  turning the object takes the envelope along.
- Stored as `Effect::Envelope { nodes, handles, corners, keep_lines,
  mapping }`. Files written before handles existed have only the eight
  nodes: each side is then the single arc through its three nodes (the
  quadratic through corner, middle and corner), which is what they showed.
- On a group (or a clip frame) the frame is around the box of all its
  objects, and each object is mapped from that box into the frame,
  keeping its own fill and outline; perspective and distortions on a
  group work the same way. The group used to be drawn as one path with
  its own empty fill, so it vanished
  (`tracedraw_core::live::tests::an_envelope_on_a_group_keeps_each_object`).
  A blend inside the group bends with it: the copy of the end object the
  blend draws its steps to, and the path it follows, are mapped too, so
  the steps between the two objects follow the envelope; they used to be
  mixed toward the unbent end and stayed where they were (#2120,
  `tracedraw_core::live::tests::a_grouped_blend_bends_with_the_group`).
- A picture bends with the frame, alone or inside a group or clip frame:
  it is cut into a fine mesh (48 cells a side) whose corners go through
  the same map as the outlines, and each cell takes the picture's pixels
  between its corners, transparent where the bent picture does not reach.
  Pictures used to stay as they were while the outlines around them bent
  (#3608, `tracedraw_core::live::tests::envelope_bends_pictures_alone_and_in_groups`,
  `tracedraw_core::bitmap_warp::tests::a_bent_picture_follows_the_warp`).
  Keep lines does not apply to a picture, which always bends smoothly.
- On an extruded object the envelope bends the body too, whichever of
  the two was put on first: an outline warp (envelope, perspective,
  distortion) after an extrusion in the object's effects is put on the
  outline before the body is built, so the sides and the far face meet
  the bent object all along it. The frame is around the object's
  outline, not around the body (for a body turned in space or bevelled,
  whose object is drawn among its faces: around the outline before the
  turn; `tracedraw_core::live::warp_box`). The body used to be built
  from the outline as it was before the envelope and stayed behind the
  bent object, and on a turned or bevelled body the envelope did
  nothing (#2214,
  `tracedraw_core::live::warped_extrusion_tests::an_envelope_on_an_extruded_object_bends_its_body`).
  A contour or a blend between the extrusion and the envelope is still
  drawn from the outline as it is at its own place.
- Curves are flattened before the mapping with a tolerance of 1/50 000
  of the object's size (at most 0.05 units), so letters stay smooth; a
  fixed 0.05 left chords about 2 mm long on large text
  (`an_envelope_keeps_small_curves_smooth`, #455).

## Envelope tool (Effects group of the toolbox)

- A click on an object selects it and gives it an envelope if it has
  none; a click on nothing clears the selection.
- Dragging a node moves it the way the mode says; the whole drag is one
  undo step, measured from where it began.
- In the Unconstrained mode a click on a node selects it and shows its two
  handles (the end of the segment coming in and the start of the one
  going out); dragging a handle bends that segment alone.
- Several nodes can be chosen at once (#3001): Shift+click on a node adds
  it to the chosen nodes or takes it out, and a drag on empty space draws
  a marquee that chooses the nodes inside it (with Shift, adds them).
  Dragging any chosen node moves all of them by the same amount, as one
  undo step; dragging a node that is not chosen chooses it alone
  (`envelope_edit::tests::several_envelope_nodes_move_together`).
- Dragging a segment of the frame (anywhere along it, within 4 screen
  pixels, away from its nodes and handles) bends it, in every mode, as
  the Shape tool bends a curve's segment: the point grabbed follows the
  pointer exactly while the segment's two nodes stay; both of its
  handles move, the nearer one more, by `k (1 - t) d` and `k t d` with
  `k = 1 / (3 t (1 - t) ((1 - t)² + t²))`, `t` the grabbed point's place
  along the segment (kept within 0.02 to 0.98) and `d` the drag. The
  segments either side keep their handles. The whole drag is one undo
  step (Edit Envelope), and over a segment the pointer is the Shape
  tool's arrow with the segment mark. Only nodes and handles could be
  dragged until #1339.
- Double-click on the frame adds a node there (the curve keeps its
  shape); double-click on a node that is not a corner removes it.
- The Shape tool edits the frame of a selected enveloped object the same
  way. Other tools do not show it; the Envelope tool does not show the
  selection handles.
- With the Shape tool an enveloped object shows its frame only. Its own
  nodes lie where the object was before the envelope, not where it is
  drawn, so the nodes, the curve's outline in the node colour, the
  control handles, the corner widgets, a rectangle's, ellipse's or
  polygon's own nodes, a text's character nodes and a picture's corners
  are neither shown nor taken while the envelope is on: they stood as a
  second, unbent curve beside the bent one (#2213). Nodes chosen before
  the envelope are let go. The same holds for an object with a
  perspective, which shows its four corners. The nodes are back, where
  the object is drawn, once the envelope is cleared (Clear Envelope),
  switched off in the Effects panel, or made part of the curve (Convert
  to Curves, Ctrl+Q)
  (`envelope_edit::tests::the_shape_tool_shows_only_the_frame_of_an_enveloped_curve`,
  `shape_tool::frame_only`).
- Over a node or a handle the pointer is the Shape tool's arrow with the
  node or handle mark; over a segment, with the segment mark.

## Modes

How dragging a node reshapes the sides it is on (both sides for a
corner); the mode is a setting of the tool, not of the envelope, and it
is kept in the preferences (`tools.envelope_mode`).

| Mode | The sides the moved node is on become |
|---|---|
| Straight line | straight from node to node (handles a third and two thirds along each segment) |
| Single arc | one smooth arc through their nodes: tangents `(p[i+1] - p[i-1]) / 2` inside, `2 (p[1] - p[0]) - t[1]` and `2 (p[m] - p[m-1]) - t[m-1]` at the ends (three nodes make the quadratic through them) |
| Double arc | S curves: each segment leaves and reaches its nodes along the side (across for the bottom and the top, upright for the sides), handles a third of the way along |
| Unconstrained (first choice) | unchanged: the node takes its two handles along, and handles move on their own |

## Mapping

How the object's bounding box fills the frame; it belongs to the
envelope (new envelopes take the last one chosen, `tools.envelope_mapping`).

| Mapping | A point `(u, v)` of the box (0 to 1 across and up) goes to |
|---|---|
| Putty (first choice) | the Coons patch of the four sides, each side's segments taking equal parts of it: `(1-v) B(u) + v T(u) + (1-u) L(v) + u R(v) - [(1-u)(1-v) P00 + u(1-v) P10 + (1-u)v P01 + uv P11]` |
| Original | the same patch with each side measured by its length, so the object spreads evenly along the frame however its nodes are spaced |
| Horizontal | height `v` of the frame's height; across, from where that row meets the frame's outline on the left to where it leaves on the right |
| Vertical | `u` of the frame's width; up, from where that column meets the outline at the bottom to where it leaves at the top |

Keep Lines (`keep_lines`) maps only the nodes and control points of the
object, so its straight segments stay straight; without it the object
is divided finely enough to bend: segments of 1/64 of its larger side,
each halved again (up to six times) while the point its middle maps to
lies more than 1/100 000 of the object's size off the mapped chord, so a
tight bend is drawn smooth and a gentle one takes no more points
(`a_hard_bend_is_drawn_without_facets`, #881). Which segments to
measure is judged first from how far each mapped point lies off the
chord of its neighbours (a quarter of that is about how far a segment
strays), so a gentle warp costs no more work; a line shorter than 1/256
of the larger side (a curve's flattening) is not measured. Horizontal and Vertical
find where each of 1025 rows (or columns) meets the frame by solving
its cubic segments, not a polygon through them, so the object's sides
lie on the frame's curves (`the_rows_follow_the_frame_curves`, #881).
The frame itself is drawn in as many lines as keep it within a quarter
pixel of its curves at the current zoom (it was 16 lines a segment,
which showed as a row of lines zoomed in).

## Property bar (Envelope tool)

Presets list | Straight Line, Single Arc, Double Arc, Unconstrained | (in
the Unconstrained mode) Add Node, Delete Node | Add New Envelope,
Mapping list, Keep Lines | Copy Envelope Properties, Clear Envelope; with
nothing selected, how to start.

- Presets: Arch, Bulge, Squeeze, Flag, Perspective, Circle; one replaces
  each selected object's last envelope (or gives it one), fitted to the
  object as the envelope takes it, in one undo step.
- Add Node puts a node halfway along the segment after the selected node;
  Delete Node removes the selected node (pale on a corner).
- Add New Envelope puts a fresh frame around each selected object as it
  now looks; an envelope it already has stays under the new one.
- The mapping list and Keep Lines show the first selected envelope's;
  changing them changes the selected envelopes (one undo step) and what
  new envelopes take.
- The mapping list's tip names the mapping in use and says what it does
  with the object ("Mapping: Putty", then a sentence), and each row of
  the open list has the sentence of its mapping (`envelope.mapping_*_hint`);
  the same list in the Envelope panel. The tip said only "How the object
  fills the envelope" whichever mapping was chosen, and the names alone
  (Putty, Original) do not tell them apart (#2212,
  `ui::envelope_ui::tests::the_mapping_list_says_what_the_mapping_in_use_does`).
  The mode buttons' tips say what each mode does to the sides of a moved
  node.
- Copy Envelope Properties (also Object > Effects > Copy Effect > Envelope From):
  the next click picks the object to copy from; the selected objects take
  its last envelope, stretched from its box to theirs, with its mapping
  and Keep Lines. A right click cancels. An object with no envelope gives
  the shape of its outline instead (its largest closed part, as drawn on
  the page), so text or any object is fitted into a drawn shape: the
  frame's nodes are the outline's, its corners the outline's own sharp
  nodes nearest the corners of its box when there are four such (a band,
  a trapezoid, a rectangle), else the outline's points nearest those
  corners (a node goes in there). Each object takes
  that shape at the shape's size, upright as it lies on the page and
  centred where the object is, with the mapping and Keep Lines new
  envelopes take; it is not moved into the shape (#2178: text above an
  arched band went down onto it, where it should stay above the
  band, arched like it; the video of #2344 shows the same, the object
  moved into the shape by hand afterwards) (#993, #2344, #2178,
  `tracedraw_core::envelope::tests::frames_are_made_from_outlines`,
  `tracedraw_core::envelope::tests::a_band_keeps_its_own_corners_as_the_frame_corners`,
  `envelope_edit::tests::an_object_taking_a_shapes_outline_keeps_its_place`,
  `text_effect_tests::text_takes_the_shape_of_an_object_as_its_envelope`).
  An open line, or an outline with more than 96 nodes, gives nothing and
  the status bar says so.
- Clear Envelope removes each selected object's last envelope.
- Convert to Curves (Ctrl+Q) and Break Apart (Ctrl+K) make the envelope
  permanent: the object becomes curves drawn as the envelope drew it, and
  the envelope is gone. Break Apart then breaks the warped curve into its
  parts, and enveloped artistic text into one curve per letter, each
  warped as the whole text was, with its holes kept (O, B, A). The
  warped outline is fitted with curves (`tracedraw_core::fit::fit_path`,
  corners kept, within a ten-thousandth of the outline's size, 0.005 to
  0.05 mm), so the result is smooth curves with about as many nodes as
  the outline had before, not the warp's dense lines ("ABC": 52 nodes
  for 56 unwarped, 826 before, #647,
  `text_effect_tests::baked_envelopes_are_fitted_with_few_curves`).
  Break Apart is offered by the canvas context menu for a warped object
  and for artistic text as well as by the Object menu and Ctrl+K
  (`pick_drag_tests::the_context_menu_breaks_an_enveloped_text_apart`). An
  envelope after a contour, blend or extrusion stays live, and a bitmap
  keeps its envelope. Break Apart leaves a group, clip frame, table or
  symbol instance with its envelope (there is nothing to break; Convert to
  Curves bakes it). See `convert-to-curves.md`.

Text with characters of their own colour or outline keeps them under an
envelope: it is drawn as one warped curve for each look, all warped
together in the box of the whole text, so the letters sit exactly where
the text in one colour has them (#912,
`text_effect_tests::an_envelope_keeps_the_colours_of_the_letters`).

## Panel

A full-width Add New (which also takes the Envelope tool); "Choose a
preset" over a white grid of 24 preset shapes, four to a row, drawn as
their outlines (square, arched top, circle, pill, parallelogram,
trapezoid, hexagons, octagons, flag, heart, pinched square, four-point
star, barrel, rounded rectangle, cushion, diamond, lens, badge, wavy
rectangle, cross, cloud and speech bubble); a click puts that shape on
each selected object as its envelope (in place of its last one), one
undo step. Under a line the four modes as pictures with the mapping
list at the right; under another line Keep Lines, Copy Envelope
Properties and Clear Envelope as pictures. The shapes are outlines in
the unit square whose corners map the object's box
(`envelope_shapes::tests::every_preset_makes_a_frame_with_four_increasing_corners`).

## Selection and picking

The selection box, the property bar's position and size, alignment, a
click and a marquee all go by what an object with live effects draws
(`Shape::visual_bounds`): a click on the arch above an enveloped
rectangle selects it, and the selection box reaches the top of the arch.

## Checks

- `tracedraw_core::envelope::tests::a_fresh_frame_changes_nothing`
- `tracedraw_core::envelope::tests::older_envelopes_are_single_arcs`
- `tracedraw_core::envelope::tests::the_modes_shape_the_sides_a_node_moves`
- `tracedraw_core::envelope::tests::nodes_are_added_and_removed`
- `tracedraw_core::envelope::tests::bending_a_segment_moves_its_point_and_keeps_its_nodes`
- `pick_drag_tests::dragging_an_envelope_segment_bends_it`
- `tracedraw_core::envelope::tests::the_mappings_fill_the_frame_differently`
- `tracedraw_core::live::tests::visual_bounds_follow_the_live_effects`
- `tracedraw_core::live::warped_extrusion_tests::an_envelope_on_an_extruded_object_bends_its_body`
- `tracedraw_core::live::warped_extrusion_tests::every_warp_after_an_extrusion_reaches_its_body`
- `tracedraw_core::live::warped_extrusion_tests::a_contour_before_the_envelope_keeps_its_outline`
- `tracedraw_core::live::warped_extrusion_tests::a_turned_body_is_built_from_the_bent_outline`
- `tracedraw_core::live::warped_extrusion_tests::the_warp_box_is_the_outline_before_the_body`
- `envelope_edit::tests::an_envelope_bends_the_body_of_an_extruded_object`
- `envelope_edit::tests::dragging_a_node_is_one_step_in_the_chosen_mode`
- `envelope_edit::tests::handles_and_nodes_in_the_unconstrained_mode`
- `envelope_edit::tests::enveloped_objects_are_hit_and_boxed_as_drawn`
- `envelope_edit::tests::presets_settings_clear_and_copy`
- `envelope_edit::tests::convert_to_curves_bakes_the_envelope`
- `envelope_edit::tests::break_apart_bakes_an_enveloped_curve`
- `envelope_edit::tests::an_enveloped_group_converts_object_by_object`
- `text_effect_tests::break_apart_bakes_the_envelope_into_letter_curves`
- `text_effect_tests::break_apart_keeps_the_hole_of_a_single_warped_letter`
- `text_effect_tests::breaking_several_warped_texts_keeps_the_stacking_order`
- `text_effect_tests::an_envelope_keeps_the_colours_of_the_letters`
- `envelope_edit::tests::break_apart_leaves_an_enveloped_group`
- `tracedraw_core::live::tests::a_baked_group_object_loses_its_spline`
- `tracedraw_core::live::tests::outline_warp_warps_parts_as_the_whole`
- `ui::envelope_ui::tests::the_bar_and_the_docker_draw`
