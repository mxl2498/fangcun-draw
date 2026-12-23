# Export docker

Window > Panels > Export keeps a list of assets and exports them all at
once, each in its own format, to one folder.

## Assets

- Add Pages adds every page of the drawing (a page already listed is
  not added again), named after the page.
- Add Selection adds the selected objects as one asset, cropped to their
  bounds, named after the object when it has a name ("Object" or
  "Selection" otherwise) and numbered.
- Add Slices adds, for each selected object, the box of what it draws
  (`own_visual_bounds`, rotated objects by their whole box) cut into
  rows x columns equal areas (the two fields beside the button, 1 x 1 at
  first, 1 to 50 each, not kept between sessions). Each area is an asset
  that exports the current page's shown objects on its shown layers, in
  their order, cut to the area (the area as the page; `export::area_document`),
  not only the object. Named after the object ("Slice" with no name) and
  numbered, or with "row-column" when cut into more than one; objects with
  an empty box are skipped. The link under the name goes to the page
  (`export_assets::tests::slices_export_the_areas_with_what_shows_in_them`).
- By guidelines (a tick under Add Slices, off at first and not kept
  between sessions, #6570): Add Slices takes the area of the selected
  objects together, or the whole page with nothing selected, and cuts it
  where the page's horizontal and vertical guidelines (and the master
  page's) cross it, for the cards of a carousel post exported side by
  side to one folder. Hidden and angled guidelines do not cut; with none
  across the area it is one slice. The rows and columns fields are greyed
  while it is ticked. Named "Slice row-column"
  (`export_assets::tests::slices_by_guides_cut_the_page_or_the_selection_at_the_guidelines`).
- New assets take the format, resolution and, for JPEG and TIFF, colour
  mode under "New assets" (default PNG at 150 dpi, RGB).
- Each row: a tick (only ticked assets are exported), the name (the file
  name), the format, the resolution for raster formats (PNG, JPEG, BMP,
  TIFF, WebP, GIF, PSD; 72 to 2400 dpi), the colour mode for JPEG and
  TIFF (RGB, CMYK or Grayscale, as in the Export dialog; #1763) and ✕ to
  remove it. The link
  under the name goes to the page or selects the objects.
- An asset whose page is deleted goes; deleted objects leave their
  asset, and an asset with none left goes.

## Export

- Export (n) writes the ticked assets to the chosen folder (Browse...
  chooses it; the first Export asks for one). In the browser and the
  Android app no folder can be picked: the folder row says the assets go
  out as one zip file, named after the drawing with every asset in a
  folder of that name, downloaded in the browser and saved where the
  system's save picker says on Android (#1399,
  `assets_export_as_one_zip_where_no_folder_can_be_picked`).
- File names are the asset names with `/ \ : * ? " < > |` and control
  characters replaced by `_`; an empty name is "asset". Two assets that
  would write the same file (ignoring case) get " (2)", " (3)" and so on.
- Each asset is exported as File > Export > Export would with its format,
  resolution and colour mode (raster formats on a transparent background where the
  format allows it). The status bar says how many files were written, or
  the first error.
