# Palette generator

The [[docker.palette_generator]] panel makes palettes of colors that go
well together. Pick a base color and a rule, lock the colors you like and
generate the rest again until the palette is right, then put it on your
objects, in the document palette, in your palettes or in color styles.
Open it from [[menu.window > menu.window.dockers]].

## Making a palette {#generate}

1. Pick the [[palgen.base]] and a [[palgen.rule]]:
   [[harmony.monochromatic]], [[harmony.analogous]],
   [[harmony.complementary]], [[harmony.split_complementary]],
   [[harmony.triadic]], [[palgen.rule_rectangle]], [[palgen.rule_square]]
   or [[palgen.rule_double]].
2. Set how many [[palgen.count]] the palette has, 3 to 10.
3. Click [[palgen.lock]] under the colors you want to keep.
4. Click [[palgen.generate]], or press <kbd>Space</kbd> with the pointer
   over the panel, for a new harmonious palette; the locked colors stay.

Click a swatch to change that color alone with its [[palgen.hue]],
[[palgen.saturation]] and [[palgen.lightness]]. The sliders under
[[palgen.whole]] move every color together, which keeps the harmony.

## Using the palette {#use}

Choose the [[palgen.model]] the colors go in, then:

- [[palgen.apply_selection]] fills the selected objects: the lightest
  color on the largest object, the darkest on text, the others in between.
- [[palgen.to_document]] adds the colors to the document palette.
- [[palgen.add_palette]] adds the palette to your palettes.
- [[palgen.as_styles]] adds the colors as color styles: objects filled
  with them follow later changes to the styles (see
  [Color harmonies](color-harmonies.md)).
- [[palgen.export]] and [[palgen.import]] save and open palette files
  (.gpl, .ase, .tdpal and more).
- [[palgen.copy_hex]] copies the colors as hex values; type or paste hex
  values in [[palgen.hex]] and click [[palgen.load_hex]] to load a palette
  from a list.

## The gallery {#gallery}

Type a [[palgen.name]], [[palgen.tags]] and a [[palgen.collection]] and
click [[palgen.save]]. Saved palettes stay between sessions. Type in
[[palgen.filter]] to find palettes by name, tag or collection; click a
palette to [[palgen.load]] it, [[palgen.apply]] it to the selection or
[[palgen.delete]] it.
