# AI Generate and Remove Background

Pictures made, remixed or cut out by the one AI service the user sets
up with their own API key (Tools > Options > AI > Service), when that
service can make pictures: OpenAI, Google Gemini, or a custom
OpenAI-compatible address with an image model (see `ai-options.md`).
The Messages API and the local chat-only servers make drawings only.
TraceDraw has no AI of its own and no account, and nothing is sent until
the user asks. The work is in `apps/tracedraw/src/ai_image.rs`.

## Where

- Tools > AI Generate, the AI Generate button on the standard toolbar
  (its arrow lists AI Generate, Draw with Words, Remove Background and
  Options > AI) and Window > Dockers open the AI Generate docker.
- Image > Remove Background, the Remove Background button on the
  property bar of a selected bitmap, and Remove Background and Remix with
  AI at the top of a bitmap's context menu.
- Every AI picture command is greyed out while AI features are off, the
  service makes drawings only, or it is not set up for pictures; the
  greyed commands' hover tip and the docker's banner say which, and the
  banner's Set Up AI button opens the right options page.

## Image size

The Create panel sends the selected aspect and resolution through the
provider's size parameters. Gemini image models with tier support receive
`imageConfig.imageSize`; OpenRouter receives the tier in
`image_config.resolution`. OpenAI receives pixel dimensions in `size`.
The same mapping is used when a reference is attached.

The initial preset is 1K. Fixed-size models offer only that preset, and
OpenAI models may use the closest supported aspect. Models without a known
size capability show a warning and offer only 1K. A selection that is
unsupported after switching models must be changed before a request can
be sent. These checks use a local capability list and do not query a
provider or guarantee the dimensions of a returned image.

Provider references are the
[Gemini image guide](https://ai.google.dev/gemini-api/docs/image-generation),
[OpenAI image guide](https://developers.openai.com/api/docs/guides/image-generation)
and [OpenRouter image guide](https://openrouter.ai/docs/guides/overview/multimodal/image-generation).

## Choosing and replacing a candidate

Results can be previewed by selecting a thumbnail. Previewing does not edit
the drawing. Insert into the drawing adds the selected candidate as a new
bitmap. To replace a background, select one unlocked bitmap on the canvas,
then choose Replace Image in Results. The original is hidden and remains
available in the Objects docker. The replacement occupies the original's
position in the object stack, leaving text and other objects unchanged.

With the replacement selected, choosing another candidate and replacing
again updates that same object. Each replacement is one undo step. Undoing
the first replacement restores the original's visibility. Candidate results
are session data and are replaced by the next Generate.

## Services

The image calls follow from the one service (`ai::AiPrefs::image_prefs`)
and use its key: the OpenAI preset calls the OpenAI Images API, the
Google Gemini preset (whose chat address is Gemini's OpenAI-compatible
one) calls the Gemini API at its own base, and a custom address calls
the OpenAI Images API at the same base with the image model entered.

| Image API | Address (default) | Model (default) | Key |
|---|---|---|---|
| Google Gemini API | `https://generativelanguage.googleapis.com/v1beta` | `gemini-2.5-flash-image` (also offered: `gemini-3-pro-image-preview`) | `x-goog-api-key` |
| OpenAI Images API, or a service with the same API | `https://api.openai.com/v1` | `gpt-image-1` (also `gpt-image-1-mini`, `dall-e-3`) | `Authorization: Bearer`; optional at an address of the user's |

- Gemini: `POST {address}/models/{model}:generateContent` with the
  prompt (and the picture as `inline_data` for Remix and Remove
  Background), `responseModalities` TEXT and IMAGE and the aspect ratio
  in `imageConfig`. One picture per request: asking for 3 sends 3
  requests. Pictures come back in `inlineData`; a refusal
  (`promptFeedback.blockReason`) or text without a picture is shown.
  Parts marked `thought` (the notes and draft pictures a thinking model
  such as `gemini-3-pro-image-preview` sends before its final picture)
  are left out, so one picture is placed, and traced for Create vectors,
  not each draft too; a reply with drafts only gives its last one
  (#2042).
- An image model that cannot be used is said plainly, with what to do
  and then the service's own words (`ai_image::image_model_error`,
  #2042; the usual messages of `ai-drawing.md` for everything else): a
  429 whose message names a limit of 0 means the plan of the key gives
  that model no quota at all, which is how Google's free keys answer for
  the image models ("... Choose another image model, turn on billing for
  the key, or have the vectors made as an SVG drawing instead"); a 400
  or 404 that says the model takes no image output or does not answer
  `generateContent` means it is not an image model ("... Choose an image
  model in Tools > Options > AI > Service").
- OpenAI: `POST {address}/images/generations` (JSON: model, prompt, `n`
  up to 4, size 1024 x 1024, 1536 x 1024 or 1024 x 1536; 1792 x 1024 or
  1024 x 1792 for `dall-e-3`, which also gets `response_format
  b64_json`) and `POST {address}/images/edits` (multipart: model, prompt,
  `image`; `background transparent` and `output_format png` for Remove
  Background). Pictures come back as `b64_json`; a reply with links only
  asks for another model.
- Test Connection (Tools > Options > AI > Service) also lists the service's image models (`GET
  {address}/models`, names with "image" or starting with "dall-e"; of
  Gemini's, only those the service says answer `generateContent`, the
  call pictures are asked with, so the Imagen models, which take
  `predict`, stay out, #2039); they then fill the model lists.
- Replies up to 64 MB are read; PNG, JPEG and WebP pictures are taken
  and stored as PNG.

## The docker

On a first start AI Generate is open in front of the docker column
(`Settings::first_run`: the default strip holds AI Generate, Hints,
Properties and Objects, with the Fangcun Assistant panel beside them);
closed by hand it stays closed with the other dockers next time. At the
top, picture buttons pick the mode (Create image, Remix image, Create
vectors, Draw with words) and an information button at the right shows
a page instead of the settings: what each mode does, each service with
its model and whether it is ready, costs (each picture is one request
to the user's service, billed by it; local servers cost nothing), what
is sent, and Set Up AI.

The layout puts the prompt first:

- Prompt with Reset: a large box, its hint listing what to describe
  (characters and objects, what happens, the scene, important details).
  Under it at the right, the characters typed against the most that is
  sent, `N / 4000` (`aigen.chars`), in red past the limit (a prompt is
  cut at 4000 characters when sent).
- Under the prompt in Create image, six quick presets: Landscape to
  portrait, Fix text, Restore old photo, Cut out and redraw, Blurry to
  HD and Web image to design (`ai_image::QUICK_PRESETS`). The first
  three show, More opens the rest and Show fewer folds them again. A
  click fills an empty prompt or adds the template as a new paragraph
  unless the prompt already holds it; nothing is sent until Generate
  is pressed. Inspire me sits below them; Remix image shows its
  ready-made requests there instead.
- The reference picture: Reference (optional) for Create image and
  Create vectors, Source image for Remix (needed; the selected bitmap
  until another is chosen). Under its thumbnail, Use Selection (the
  selected bitmap as it is, or the selected objects drawn at about
  1024 px on the longer side) and Import File (PNG, JPEG, WebP, BMP,
  GIF, TIFF); Reset clears it.
- Generation settings: Make with (Create vectors: Picture + trace or
  SVG drawing); Model, the service's models (the usual ones until Test
  Connection lists its own), each shown in the list as a radio row with
  a line on what it is good at, and a ? button repeating the note of the
  model in use; Aspect ratio (not in Remix image; Square 1:1, Landscape
  5:4, 4:3 and 3:2, Wide 16:9, Ultrawide 21:9, Portrait 4:5, 3:4 and
  2:3, Tall 9:16, and Match reference image while there is one); Images
  (1 to 4) and Insert into drawing (on). Lists cut a name that does not
  fit with an ellipsis instead of growing past the panel.
- Style and Color palette tiles, each section with Reset; a second
  click on a tile turns it off. A chevron folds both away to make room
  for the results.
- Results (up to 12; a click inserts one) and the privacy note.

The footer stays at the bottom: how many requests go to which service,
Generate (while waiting, a greyed "Generation in progress..." button,
the progress when several pictures come, a spinner and Cancel), then
the outcome.

The panel follows its size (#2040), from a docker narrowed to about
180 points to a wide floating one, and in a low window:

- The footer is as high as its lines need and stays at the bottom
  while at least 140 points of settings fit above it; in a lower panel
  it scrolls with the settings, so nothing reaches past the bottom.
- The Style and Color palette tiles go as many to a row as fit (two at
  least, three and four at most), each as wide as the row allows up to
  84 points.
- Rows of several controls (quick presets, Make with, Images and
  Insert into drawing, the working button with Cancel) wrap; in a
  narrow panel the quick presets wrap onto more lines instead of
  passing the right edge.
- The banner shown while the service is not set up scrolls with the
  settings.

Modes:

- Create image: Inspire me fills in an idea; quick presets fill or
  extend the prompt; aspect ratio Square 1:1, Landscape 5:4, 4:3 and
  3:2, Wide 16:9, Ultrawide 21:9, Portrait 4:5, 3:4 and 2:3, Tall
  9:16, and Match reference image while there is one (the nearest of
  those to its shape). With an example image Gemini gets it with the
  prompt and the OpenAI API edits it (one request per picture).
- Remix image: ready-made requests (Mockup, Restore photo, Colorize
  sketch, Replace background, Change season, Recolor) fill in the
  prompt. The picture goes over the source bitmap at its place and
  height, with its own proportions (centred on the page when the source
  came from a file or from vectors).
- Create vectors, made with:
  - Picture + trace: a flat illustration on white from the service's
    image model, traced with the Clipart preset into a group of curves that
    replaces the picture.
  - SVG drawing: the service's text model (Tools > Options > AI >
    Service) is asked for one SVG document (`ai_image::SVG_PROMPT`: only
    shapes and solid colours or gradients, no text, images or scripts),
    imported as a group of editable shapes centred on the page within
    four fifths of it.
  Vector styles: Flat illustration, Line art, Comic book, Icon, Hand
  drawn, Kawaii poster.

Each Generate replaces the Results (up to 12); with Insert into drawing
on, each picture is also placed centred on the page within four fifths
of it, as its own undo step ("AI Generate"), and selected. A click on a
result inserts it. Pictures are named "AI-generated bitmap", vectors
"AI-generated vector".

Object > AI Generate opens the docker in each mode (Create Image, Remix
Image, Create Vector Graphic) and has Remove Background; a bitmap's
context menu starts with Edit Bitmap, Remove Background... (on this
computer), Remove Background, Automatic trace,
Crop Bitmap and Remix with AI (the bitmap becomes the source).

## Remove Background

The selected bitmap (one) is sent with an instruction to keep the
subject. With the OpenAI API the reply has a transparent background.
Gemini cannot answer with transparency, so it is asked to paint
everything but the subject flat pure green (#00FF00), which is then
keyed out here: a pixel whose green exceeds its red and blue by 120 or
more becomes transparent, by 40 or less stays, and in between keeps part
of its opacity with the green spill taken out (green lowered to the
larger of red and blue). The picture is replaced in place, as one undo
step ("Remove Background").

## Privacy

Only the prompt, and for Remix and Remove Background the selected
picture, go to the AI service set up, when the user presses Generate
or Remove Background. Keys stay in memory unless "Remember the key on
this computer" is on (then they are in the preferences file in plain
text).

## Checks

- Requests for both services: addresses, key headers, prompt, aspect
  ratio, `n` capped at 4, sizes, multipart body with the picture and
  transparency (`ai_image::tests::requests_are_built_for_both_kinds_of_service`).
- Prompts carry the style, palette and vector words and are cut at the
  limit (`ai_image::tests::prompts_carry_style_palette_and_vector_words`).
- Replies of both services, error replies, refusals, text without a
  picture, link replies and unreadable bodies
  (`ai_image::tests::replies_and_errors_are_read`).
- The key-out of green keeps colours, removes the key and softens edges
  (`ai_image::tests::green_is_keyed_out_and_edges_keep_part_of_their_opacity`).
- Nothing is sent while AI is off, not set up, or without a prompt
  (`ai_image::tests::nothing_is_sent_while_ai_is_off_or_not_set_up`).
- Pictures are placed centred, one request each with Gemini, one undo
  step each (`ai_image::tests::created_pictures_go_on_the_page_one_undo_step_each`);
  vectors replace the picture with a traced group
  (`ai_image::tests::vectors_are_traced_from_the_picture`); Remix and
  Remove Background work on the selected bitmap and undo
  (`ai_image::tests::remix_and_remove_background_work_on_the_selected_bitmap`);
  service and network errors are shown
  (`ai_image::tests::errors_of_the_service_are_shown_and_nothing_is_placed`).
- Create vectors with Picture + trace through a thinking image model
  places and traces the final picture only
  (`ai_image::tests::the_pictures_a_model_thought_with_are_not_placed`);
  a key with no quota for the image model and a model that makes no
  pictures are said plainly
  (`ai_image::tests::an_image_model_that_cannot_be_used_is_said_plainly`).
- Aspect ratios match the reference picture; unreadable files are
  refused (`ai_image::tests::aspect_ratios_match_the_reference_picture`).
- An example image goes with the prompt to Gemini and is edited by the
  OpenAI API (`ai_image::tests::an_example_image_goes_with_the_prompt`).
- Results replace the last ones and can stay out of the drawing
  (`ai_image::tests::results_replace_the_last_ones_and_can_stay_out_of_the_drawing`).
- Pictures come from the one service when it can make them, Gemini's
  at its own API, and the greyed commands say why
  (`ai_image::tests::pictures_come_from_the_one_service_when_it_can_make_them`).
- SVG vectors come from the service's text model as one fitted group of
  shapes and undo (`ai_image::tests::svg_vectors_come_from_the_drawing_service_as_shapes`).
- The docker draws in every mode and state
  (`ui::ai_generate_docker::tests::the_docker_draws_in_every_mode_and_state`).
- The prompt comes first with its character count, quick presets fill
  or extend it on a click without sending a request, and More shows the
  rest (`ui::ai_generate_docker::tests::the_prompt_comes_first_with_its_count_and_quick_presets_fill_it`);
  the presets and their templates stay in order and without
  duplicates
  (`ai_image::tests::quick_presets_fill_and_extend_the_prompt_without_duplicates`).
- The new layout fits narrow panels from 240 to 320 points wide with
  all six presets open and a filled prompt
  (`ui::ai_generate_docker::tests::the_prompt_first_layout_fits_narrow_panels_with_all_presets_open`).
- A first start opens AI Generate in front and it closes like any
  docker
  (`app::tests::a_first_start_opens_ai_generate_in_front_and_it_closes_like_a_docker`,
  `settings::tests::a_new_install_opens_ai_generate_in_front`).
- At widths from 180 to 560 points and heights down to 180, in every
  mode, set up or not, in English, German and Russian, nothing reaches
  past the panel's right edge or its bottom
  (`ui::ai_generate_docker::tests::the_panel_fits_its_width_and_height`);
  the connection's rows follow the room
  (`ui::ai_docker::tests::the_connection_rows_follow_the_room`).

## AI Art Styles

Image > AI Art Styles repaints the selection (a bitmap as it is,
other objects drawn as a picture first) in one of eight styles: Oil
Painting, Watercolour, Pencil Sketch, Ink Drawing, Chalk Pastel, Pop
Art, Woodcut and Stained Glass. Each is a Remix with a fixed request
that names the style and asks to keep the picture's subject and
composition; the AI Generate docker opens in Remix with that request,
no style or palette preset, and shows the results, which are placed
like any Remix result. Greyed out until the AI service makes pictures
(the hover tip says why), or while a request is under way.

## Draw with words

The fourth mode, Draw with words, holds what used to be the separate AI
Drawing panel: a request in words makes or changes objects of the
drawing through the AI service's text model (see `ai-drawing.md`). Drawings
whose docker column had AI Drawing open show AI Generate instead.
