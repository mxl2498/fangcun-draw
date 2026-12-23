# Making a T-shirt mockup

A mockup shows a design on a photo of the real thing, here a T-shirt, so you
can judge it before it is printed. Four tools from the rest of this Help do
the work: an envelope bends the design over the chest, a transparency merge
mode lets the cloth's folds and shading show through the print, and a clip
frame keeps the print on the shirt.

![The design placed on the photo](../../img/effects-mockup-1-design.png)

## The quick way: the Mockup panel {#panel}

[[menu.effects > menu.effects.mockup]] does all of this in one click. The
background can be one of sixteen ready product photos (T-shirts, mugs, a
bottle, a tote bag, a cushion, a poster, a shop sign, a van, business
cards, a flyer, a flag, a phone case and a box), any object of your
drawing (a photo you placed, a product you drew, a group), a picture file,
or a template you saved.

1. Under **[[docker.mockup_background]]**, choose
   **[[docker.mockup_src_product]]** and click a product, or
   **[[docker.mockup_src_object]]** (select the object and press
   **[[docker.mockup_use_selected]]**), or **[[docker.mockup_src_file]]**
   (**[[docker.mockup_open_picture]]**).
2. In the picture of the panel, drag the print area's four corners onto
   the product: the design follows the perspective. **[[docker.mockup_wrap]]**
   wraps it round a mug or a bottle, **[[docker.mockup_arc]]** bends it like
   the rim of a cylinder seen from above and **[[docker.mockup_bulge]]**
   puffs it like a cushion. You can also draw a four-node outline over the
   product and press **[[docker.mockup_area_from_selection]]**.
3. Select the design. With **[[docker.mockup_live]]** on, the picture shows
   the mockup as it will be. Press **[[docker.apply]]**.

The design bends onto the surface (a mesh envelope), takes the background's
folds, shadows and highlights (Displace) and its merge mode. Everything
stays editable, and selecting the mockup brings its settings back into the
panel: change them and press **[[docker.apply]]** again.

- **[[docker.mockup_areas]]**: **[[docker.mockup_area_add]]** puts the design
  in more places (the back, a sleeve, the other side of a mug). With
  **[[docker.mockup_one_per_area]]**, each area takes one of the selected
  objects in turn.
- **[[docker.mockup_placement]]**: **[[docker.mockup_fit]]** (inside, fill or
  stretch), **[[docker.mockup_size]]**, **[[docker.mockup_across]]**,
  **[[docker.mockup_down]]** and **[[docker.mockup_angle]]**.
- **[[docker.mockup_look]]**: **[[docker.mockup_blend]]** (any merge mode;
  As the product multiplies on light ones), **[[docker.mockup_opacity]]**,
  **[[docker.mockup_light]]**, **[[docker.mockup_shading]]**,
  **[[docker.mockup_texture]]**, **[[docker.mockup_grain]]** and
  **[[docker.mockup_clip]]** (the print area, or the product's outline on a
  photo with a see-through background).
- **[[docker.mockup_templates]]**: **[[docker.mockup_template_save]]** keeps
  the background and its print areas to pick again like a ready product;
  **[[docker.mockup_template_export]]** and
  **[[docker.mockup_template_import]]** share them as a file.
- **[[docker.mockup_export]]** saves the mockup as a JPG or a PNG to send to
  the client, with an optional **[[docker.mockup_caption]]** under it.

The steps below do the same by hand, on a photo of your own.

## Place the photo and the design {#place}

1. Choose [[menu.file > menu.file.import]] and import a photo of a plain shirt,
   front view, in good light.
2. Draw or import your design, place it over the chest and size it there.
3. If the design is made of several objects, select them all and choose
   [[menu.object > menu.object.group]], so the next steps treat it as one.

## Follow the chest with an envelope {#envelope}

Cloth is not flat. A slight curve makes the print look as if it lies on the
shirt.

1. Select the design and choose the [[tool.envelope]] tool (or open
   [[menu.effects > menu.effects.envelope]]).
2. Use **[[envelope.single_arc]]** and drag the middle nodes a little: the bottom one down,
   the top one up and the side ones out. Keep it subtle.

Each object of a group is bent from the box of the whole group and keeps its
own colours. See [Envelopes](envelope.md).

![The design bent with an envelope](../../img/effects-mockup-2-envelope.png)

## Let the cloth show through: Multiply {#multiply}

A print takes on the shading of the cloth under it. The **Multiply** merge mode
does the same: each color is multiplied by what is beneath, so the folds and
shadows of the photo darken the design where they darken the shirt.

1. Select the design and choose the [[tool.transparency]] tool, or open the
   transparency settings in the [[docker.properties]] panel.
2. Choose [[transparency.uniform]] and set the amount low (0 to 10 %).
3. Set [[transparency.merge_mode]] to **Multiply**.

See [Transparency](../color/transparency.md).

![Uniform transparency with the Multiply merge mode](../../img/effects-mockup-3-multiply.png)

## Keep the print on the shirt: a clip frame {#clip}

A large print, or one placed near a sleeve, can reach past the shirt's edges.

![A print larger than the shirt](../../img/effects-mockup-4-large.png)

1. Draw the outline of the shirt over the photo with the [[tool.bezier]] or
   [[tool.pen]] tool,
   following its edges (it does not need to be exact where the print does not
   reach). Give it no fill and no outline.
2. Select the design, choose
   [[menu.object > menu.object.clip_frame > menu.object.clip_frame_place_inside]]
   and click the outline.

The print is cut to the shirt and keeps its Multiply merge mode: it still
mixes with the photo beneath the frame. See
[Placing objects inside a frame](../objects/clip-frames.md).

![The finished mockup](../../img/effects-mockup-5-final.png)

## Tips {#tips}

- A white or light shirt shows Multiply best. On a dark shirt, try
  **If Lighter** for a light print, or keep **Normal** with a little
  transparency.
- To try another design, use [[menu.object.clip_frame_edit]], or
  [[menu.object.clip_frame_extract]], replace the design and place the new one
  inside again.
- Group the photo, the frame and the design to move the whole mockup.
