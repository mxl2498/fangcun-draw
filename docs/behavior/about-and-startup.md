# About box and start-up

## About TraceDraw

Help > About TraceDraw opens the About box from the Welcome Screen as well
as from a drawing. It is a chrome dialog (white title bar with the close
button) 480 points wide:

- A banner across the top: a diagonal gradient from `#244475` (top left)
  through `#1A3158` (top right) to `#0E192D` (bottom), faint light blue
  (`#5CAEFF`) curves on the right with one selected node (a square node,
  two handles along the tangent, round handle ends), the 76 px
  application icon, the name in the bold face at 29 px ("Trace" white,
  "Draw" `#7FC3FF`), the tagline and the version in a rounded chip,
  then a green ALPHA badge whose tooltip says the program is at an
  early stage: most tools work, some features are missing or
  incomplete, keep copies of important files, report problems on
  GitHub.
- The description at 13.5 px with 20 px lines, a light separator, then
  the facts as two columns with dim labels: Author, License, Source code
  (a link that opens the repository), Developed with, Special thanks
  (two groups of `ui::thanks::Person`: `ORIGINAL`, the contributors of the
  original TraceDraw project, and `TEAM`, Fangcun Draw's developers and
  helpers; each shows a circular 64 px avatar from `assets/thanks/` and
  its @login linking to its GitHub page).
- The copyright line in small dim text and a Close button (Enter or Esc).

## Special thanks

The contributors of the original TraceDraw project (`ORIGINAL`) and the
people developing and helping Fangcun Draw today (`TEAM`) are thanked in
Help > About and, once, in a card on the Welcome Screen's Get Started
page, under the buttons: a gold star, the title, one line of thanks and
two groups (upstream contributors, then our developers and helpers), each
person shown with a circular avatar and its @login linking to its GitHub
page. The card shows on the first start that has it and stays for that
session until its cross closes it; it does not come back on later starts
(`thanks_card_seen` in the settings). It is a plain card: no animation,
nothing waits for it and nothing else moves.

- `ui::thanks::tests::the_card_shows_once_with_every_name`
- `ui::thanks::tests::closing_the_card_hides_it`
- `ui::thanks::tests::fifteen_distinct_people_with_avatars`

## Splash screen

While TraceDraw starts, a borderless 640 x 380 point window centred on
the primary monitor (where that monitor lies on the desktop, see below)
shows the same artwork as the About banner at a larger size
(two selected nodes on the main curve), the 96 px icon, the name at
46 px with the tagline, and a darker strip along the bottom with the
status line, a thin progress bar and the footer (copyright on the left,
the version on the right).

- The bundled interface font is installed at once. The system font list
  is read on a worker thread that starts with the program, before the
  window and the graphics driver are set up, so the two run side by side.
  The editor cannot be built without the list (its font lists, text in a
  drawing), so the splash stays up, drawn and answering, until the list
  is in; the window's thread never waits for the read. With thousands of
  fonts or a slow disk the read can take minutes, and the editor used to
  wait for it on the window's thread: the window stayed blank (or was not
  shown at all) for that long and then showed the splash broken for a
  moment (#1388). Without the splash screen the window is drawn plain
  until the list is in, then the editor appears in it. The log says
  `system fonts read in N ms`. The system fonts for Chinese,
  Japanese, Arabic, Hindi and Bengali are read on a second worker thread.
  When the interface language is one of those, its texts appear once
  those fonts are in and the splash waits for them; in every other
  language the editor starts without waiting and takes the fonts in when
  they arrive (a name in those scripts, in the recent drawings, shows as
  boxes for a moment). The name and version always show.
- Status: "Loading fonts..." while the system font list is read, or while
  a language that needs a system font waits for it, else "Opening <file>..." for a file named on the command
  line, or "Preparing the workspace...".
- The bar is full as soon as nothing is waited for; while fonts load it
  eases towards 80 % over 1.6 s, then creeps on towards 97 % (two thirds
  of the way in 30 s) so that it never stands still. Nothing holds the
  splash back: it stays up for as long as the start takes (it used to
  stay at least 1.6 s), one frame with the last status after the fonts it
  waits for are in, and goes with the editor built. The editor is built
  only once the splash has been drawn on at least three frames over at
  least 0.1 s (`splash::SHOWN_FRAMES`, `splash::SHOWN_SECONDS`), so that
  it is on the screen while the editor is built: the windowing layer
  draws the first frame with the window hidden and shows it after, and
  on X11 a frame presented before the window manager has mapped the
  window never shows. With the fonts in at once (a second start) the
  editor was built on the second frame and the window stayed white
  until it was, the splash never seen (#1911,
  `splash::tests::the_splash_is_on_the_screen_before_the_editor_is_built`).
- Each start logs `the editor was built in N ms` and `first frame N s
  after the start` (the start of the program to the first frame of the
  editor), the numbers to compare when a start seems slower.
- Then the editor is built and the window becomes the main window:
  decorations, resizable, the maximize button, a minimum of 800 x 500
  (never more than four fifths of the monitor, so it fits a 1366 x 768
  or 1280 x 720 screen with a taskbar at any interface size), the size
  kept from the last session (1600 x 950 the first time, never larger
  than 95 % of the monitor) centred on the monitor, then maximized in
  the next frames when it was left maximized or when that size does
  not fit the monitor (a small screen; see Window state below).
- The monitor is the primary one, at its own place on the desktop all
  monitors share: its top-left corner plus half of what its size leaves
  around the window, in system points (the windowing layer's
  rectangle of the primary monitor, `eframe::primary_monitor`). Until
  #1800 both windows were centred by the monitor's size from the
  desktop's top-left corner, so a primary monitor that does not hold
  that corner (X11, four monitors: the primary 5120 x 2880 at (1544,
  2160) below two others) got none of them: the window opened on the
  top-left monitor. Where the windowing layer tells no monitor
  (Wayland, which places windows itself) the monitor egui reports is
  taken at the desktop's corner, as before.
- The window system applies that size a few frames later. The frame
  that asks for it and every frame until the window has its size (or,
  when it starts maximized, until it is maximized and fills the screen)
  are drawn plain in the interface's background colour, for at most one
  second (`splash::GROW_SECONDS`), and so are two more frames once it
  has its size (`splash::GROWN_FRAMES`); the editor's first frame is
  drawn at the window's final size, with a plain frame of that size on
  the screen while it is. The editor's first frame came in the very
  frame the window first reported its new size, so nothing had been
  presented at that size, and the grown window showed torn blocks of
  leftover pixels for the half second to a second that frame took
  (#1911,
  `splash::tests::the_grown_window_is_drawn_plain_before_the_editors_first_frame`).
  The editor used to draw at once: its first
  frames came at the splash's size while the window grew, so the grown
  window showed the last splash frame in its top left corner, the
  editor squeezed below it and torn, leftover pixels over the rest for
  half a second to a second on X11 (#1673,
  `splash::tests::the_main_window_is_drawn_plain_until_it_has_grown`,
  `splash::tests::a_window_that_starts_maximized_is_drawn_plain_until_it_fills_the_screen`,
  `splash::tests::a_window_that_never_grows_gets_the_editor_after_a_second`).
- The splash window is made resizable too, though it has no frame to
  drag: a window made not resizable stays at its size for good under
  some window managers (Xfwm4), and the main window could then neither
  be resized nor maximized
  (`splash::tests::small_screens_get_a_window_that_fits_and_starts_maximized`,
  `splash::tests::the_main_window_offers_the_maximize_button`).
- Options > General > Show the splash screen at start-up turns it off.
  `--no-splash` or `TRACEDRAW_NO_SPLASH=1` skip it for one run and open a
  plain 1600 x 950 window (automation and the visual checks use this).
- `--x11` (Linux) opens the window through the windowing layer's X11
  backend (XWayland on a Wayland desktop), where a graphics tablet's pen
  moves the pointer and reports its pressure (#850); a Wayland window
  reads the pen too since #1841 (see `pen-pressure.md`), so this is
  needed only for a compositor without the tablet protocol. The
  environment is left unchanged; `GDK_BACKEND=x11` does not change the
  window's backend. With no
  `DISPLAY` it prints that `--x11` needs XWayland or an X11 session and
  exits with status 2 instead of trying every renderer.
- The title bar (Linux, #2070): on X11 the window manager draws it, and
  on a Wayland desktop that offers title bars to programs (the
  `xdg-decoration` protocol: KDE Plasma, Sway and most others) the
  windowing layer asks for the desktop's. A compositor without it
  (GNOME's) leaves the title bar to the program, and the windowing
  layer draws a plain one; it answers a finger and a pen as it does the
  mouse (vendor/README.md). Options > General > Use the desktop's title
  bar (on by default since #2486) opens the window through XWayland on
  such a desktop from the next start, where the desktop draws its own
  title bar and files dropped from the file manager arrive (the native
  Wayland window took none there); on a desktop that offers title bars,
  on X11 or without `DISPLAY` it changes nothing. Turned off, or with
  `--wayland` for one start, the window stays native Wayland. Before
  the window is made, one connection to the compositor asks whether it
  offers title bars (`title_bar::compositor_offers_title_bars`); the log says
  `opening the window through X11 for the desktop's title bar` when it
  goes through XWayland (`title_bar::tests`). Through XWayland a monitor
  scaled by a fraction shows the window slightly blurred, which is what
  turning the option off is for. Preferences saved before 0.47 get it
  on once (`Settings::upgrade`, step 8); turned off afterwards it stays
  off.
- The browser build has no splash: the page shows its own loader.

## One window for every start (#646)

A file opened from the file manager, a shortcut or the command line while
TraceDraw runs opens in a tab of the running window (or shows its tab
when it is open already, see `documents.md`), which comes to the front;
the new start ends at once, before its log would replace the running
one's (`instance.rs`). Several files selected together all go there (the
Linux launcher passes them to one start, `Exec=tracedraw %F`). A start
with no file, one with `--new-instance`, and the `--mcp`, `--mcp-window`
and `--reset-settings` starts open windows of their own.

- The running window holds a lock on `instance.lock` in the settings
  folder for as long as it runs; the system lets go of it when the
  process ends, a crash included, so nothing stale is left in the way.
- It listens on a port of this computer (127.0.0.1) named, with a random
  token, in `instance.json` (readable by this user only on Linux and
  macOS). A start sends one line `{"token":…,"files":[…]}` with absolute
  paths and the window answers `{"ok":true}`; a wrong token or garbage
  reaches nothing. A start waits up to three seconds for a window that is
  just starting, then opens its own.
- The window takes the files between frames from a channel (one
  `try_recv` a frame when none came), waiting while a dialog or a question
  is up or the drawings are being closed. Wayland does not let a window
  raise itself: it asks for attention instead.
- The window comes to the front in the frame the files arrive, restored
  when it was minimized, before it reads them and whatever it shows
  (#2129). Windows lets only the program the user last started or
  clicked bring a window to the foreground, which is the start made for
  the double-clicked file and not the running window: the start passes
  that right to the window's process (`AllowSetForegroundWindow` with the
  process `instance.json` names) once it reaches the window and before
  it sends the files
  (`instance::tests::the_start_lets_the_window_come_to_the_front_before_it_sends_the_files`,
  `instance::tests::the_window_comes_up_when_the_files_arrive_and_before_they_are_read`;
  the Windows call itself is not covered by a test). It is asked to
  come up once more when the files have been opened, as before.
- A minimized window comes up for the files too: it draws nothing, so
  it runs the app's logic and no ui, and the files are taken and the
  window restored from the logic (`instance::bring_up_for_handed_over`).
  When this ran with the ui, a minimized window took nothing until the
  user restored it from the taskbar (#2129, still so on 0.44.0;
  `instance::tests::a_minimized_window_comes_up_for_the_files_from_its_logic`).
- A start with the next renderer after a failed one (see below) takes the
  place over. Portable copies and `TRACEDRAW_CONFIG_DIR` each have their
  own window.
- macOS does not put a file opened from Finder (double click, Open With,
  a file dropped on the Dock icon) on the command line: it sends the
  running program an "open documents" event, at launch and later. The
  windowing layer's application delegate takes it
  (`application:openURLs:`, in the patched winit copy, see
  `vendor/README.md`) and hands the paths to the handler TraceDraw sets
  before the window opens (`winit::platform::macos::set_open_files_handler`);
  they join the files handed over above and open in tabs of the window.
  Files that come before the handler is set wait for it. They are kept
  too: a start with the next renderer (see below) gets them on its
  command line (`instance::with_files_opened_by_system`), since the
  window that failed had them only in its inbox. The
  `CFBundleDocumentTypes` of `packaging/macos/Info.plist` offer TraceDraw
  for `.tdraw` and `.cdr` by content type, not by extension only: Finder
  keeps the default program of a file per content type (Get Info >
  Open with > Change All, and a double click go through it), and a type
  given by extension only matches none of the system's. The system types
  `.cdr` files as disk images (`com.apple.disk-image-cdr`, kind
  "DVD/CD-R Master Image", opened by the disk image mounter), so the
  `.cdr` entry names that type and `dev.tracedraw.cdr` (imported, for
  systems without a `.cdr` type of their own), as an Editor with the rank
  Alternate: TraceDraw never takes `.cdr` files over by itself, but Change
  All makes it their default program and a double click then opens them
  in TraceDraw. `.tdraw` is TraceDraw's own type (`dev.tracedraw.tdraw`,
  exported, Owner). The same two formats as the Linux launcher and the
  Windows installers (#1504). Checked by
  `macos_package::tests`; the association itself is not yet tried on a
  Mac.
- Android: the app is offered for opening, editing and sharing drawings,
  pictures, SVG and PDF from other apps (a file manager's Open with, a
  mail's attachment, Share; the intent filters of
  `packaging/android/AndroidManifest.xml`). The activity runs once
  (`singleTask`): a document opened while the app runs comes through
  `onNewIntent`, the one that started the app waits until the editor is
  ready (`readyForDocuments`; not again when the app comes back from the
  recent apps, which hands the first intent over once more), and each
  opens in a tab of its own (request code `OPENED_ELSEWHERE`, `files.rs`),
  waiting, like the files handed over on the desktop, while a dialog or a
  question is up. The intent filters take pictures as `image/*`, which
  also covers the types file managers give `.cdr` files.
- Browser: the installed app (see `web.md`) is offered for `.tdraw`,
  `.cdr`, `.svg` and `.pdf` by the system (`file_handlers` of
  `web/manifest.webmanifest`, in browsers that support them); with
  `launch_handler` `focus-existing` the files go to the window already
  open, where each opens in a tab of its own (`index.html` reads them
  from the launch queue, `web::take_launched_files`).
- Checks: `instance::tests::a_second_start_hands_its_files_to_the_first`,
  `a_crash_leaves_nothing_in_the_way`, `strangers_are_refused`,
  `starts_at_the_same_time_make_one_window`,
  `a_handed_over_file_opens_in_a_tab_once_no_question_is_up`,
  `the_linux_launcher_starts_once_for_several_files`,
  `winit_opened_files::tests::files_before_the_handler_wait_for_it_and_later_ones_go_straight_to_it`,
  `android_package::tests::documents_opened_from_other_apps_reach_the_editor`,
  `instance::tests::files_the_system_opens_reach_the_inbox_and_a_restart`; checked by hand on
  X11 with two starts (the second ended in 12 ms, its file in a new tab of
  the first window).

## The renderer (#445, #439)

- The desktop window is drawn with wgpu (Direct3D 12, Vulkan or Metal).
  Options > General > Use hardware acceleration (on) picks the graphics
  card named beside it, or with Fastest available a separate card before
  a built-in one, a virtual one, then others; never a software adapter
  (#616). On Windows a card wgpu offers through both Direct3D 12 and
  Vulkan is taken through Direct3D 12, whose swap chain the desktop
  compositor presents; a Vulkan swap chain there made the window blink
  when another window or a dialog came over it or it came back to the
  front, on Intel and NVIDIA drivers (#1579,
  `gpu::tests::windows_takes_a_card_through_direct3d_12`). Off, the software adapter (WARP on Windows, a CPU Vulkan driver
  elsewhere). Options shows what draws the window in this run; the
  choice takes effect at the next start.
- A start that cannot open the window that way runs TraceDraw again with
  the next renderer, the other arguments kept; the first process waits
  for it. With hardware acceleration on the order is the graphics card,
  then `--renderer=gl` (OpenGL, as earlier versions drew), then
  `--renderer=software`: the software adapter draws every frame on the
  CPU and always opens, so it is the last resort. With it off: the
  software adapter, then OpenGL. A computer whose card no wgpu backend
  accepts (an old driver, no Direct3D 12) thus draws with OpenGL instead
  of on the CPU (#616). The renderer that opened the window when the
  first choice did not is kept in the settings (`working_renderer`) and
  used straight away next time (and OpenGL from there falls back to the
  software adapter); changing the choice in Options clears it
  (`gpu::tests::a_renderer_that_fails_hands_over_to_the_next`,
  `gpu::tests::hardware_mode_never_draws_on_the_software_adapter`).
  So a virtual machine without a usable graphics card opens.
- The OpenGL renderer asks the driver for OpenGL 3.3 core, then OpenGL
  ES, then a compatibility context of any version. A card whose driver
  offers OpenGL 2.1 only (Intel HD Graphics of the Ironlake generation,
  which has no Direct3D 12 and which wgpu's OpenGL backend refuses below
  3.3) gets the last one and draws on the card through `--renderer=gl`,
  with the fixed-function painter of the next item
  (`TRACEDRAW_GL_PAINTER=shaders` keeps egui's GLSL 1.20 shaders),
  instead of on the CPU (#616). eframe 0.36
  stopped after OpenGL ES; the likely reason the reporter's
  `--renderer=gl` did not start is that Windows drivers of that age
  cannot make an OpenGL ES context (WGL needs an extension they do not
  offer), which the log of a build with this fallback will confirm.
  TraceDraw carries eframe 0.36.2 with the fallback of eframe 0.37
  (`vendor/README.md`,
  `gpu::tests::opengl_falls_back_to_a_compatibility_context`,
  `gpu::eframe_context_fallback::tests`). Checked
  under Mesa forced to OpenGL 2.1 and GLSL 1.20: the window, the page,
  gradients and text draw as on the other renderers.
- On desktop OpenGL below 3.0 the OpenGL renderer draws with the
  fixed-function pipeline of OpenGL 1.x (client-side vertex arrays,
  texturing that multiplies the vertex colour, premultiplied alpha
  blending; no shaders, buffer objects or vertex array objects), the
  painter TraceDraw carries in its eframe copy (`vendor/README.md`,
  `TRACEDRAW_GL_PAINTER=fixed` or `=shaders` overrides the choice). The
  2012 driver of the Intel HD Graphics of 2010 PCs (8.15.10.2900, OpenGL
  2.1, #616) opened the window with egui's shaders and drew everything
  after the first mesh of each frame as black boxes and stray triangles,
  so the window came out nearly black; the fixed-function pipeline is the
  path such drivers were made for. The log says `drawing with the
  fixed-function pipeline`, the driver's texture limit and extension
  count, the first frame's mesh count, and any OpenGL error the driver
  reports (up to twelve). Textures are kept to 8192 px a side at most,
  as on wgpu; mipmaps are not made (OpenGL 3.0), so a shrunk picture
  filters without them. Checked under Mesa forced to OpenGL 2.1
  (`TRACEDRAW_GL_CONTEXT=compat`, which asks for the compatibility
  profile first, as Mesa would otherwise answer the OpenGL ES attempt):
  the window matches the one egui's shaders draw
  (`gpu::eframe_fixed_function_geometry::tests` cover the scissor,
  index and texture-limit arithmetic).
- The OpenGL renderer is also checked once it draws (#616,
  `Shell::check_renderer`): at the main window's frame
  `gpu::CHECKED_FRAME` a read-back is asked for, and the frame after it
  is read back from the renderer with a probe drawn last in it, a light
  square `gpu::PROBE_SIDE` points wide near the bottom right corner, on
  the topmost layer (the reporter's driver drew only the first meshes of
  a frame right). The frame says the renderer is blind
  (`gpu::renderer_blind`) when the probe is missing and the frame is
  nearly black: below its top quarter fewer than one pixel in
  `gpu::BLIND_ONE_IN` (50) has a channel at `gpu::BLIND_BRIGHTNESS` (40 of
  255) or more; the reporter's recording has one in 200 to 500, a drawn
  window more than one in 2 in the light and dark themes and one in 30
  in the high-contrast theme with the welcome screen, which the probe
  settles. A read-back of a window another window is in front of does
  not count (a desktop without composition leaves covered pixels
  undrawn) and is logged as `came back nearly black from the renderer
  while another window is in front; checking again`; one that counts is
  logged as `came back nearly black from the renderer: it draws nothing
  that can be seen (1 of 2)`, and `gpu::RECHECK_FRAMES` (30) frames
  later another is asked for. After `gpu::BLIND_READS` (2) such
  read-backs the window closes whatever the documents hold, and the
  start goes on with the next renderer, which is remembered as usual
  (`working_renderer`, Options > General shows and changes it), so the
  next start takes it at once; a start again that fails is reported the
  way a window that would not open is. When no renderer is left to try
  (hardware acceleration off: the chain ends with OpenGL) the log says
  `no other renderer is left to try; the window stays`. A window drawn
  is logged as `read back drawn`
  (`gpu::tests::a_nearly_black_frame_is_a_blind_renderer`,
  `gpu::tests::the_probe_decides_with_the_frame`).
- A panic while a renderer starts (eframe's OpenGL set-up panics when
  the driver offers no matching pixel format) is caught and logged, and
  the next renderer is tried; it is not written to `crash.log` or shown.
  When no renderer is left, the reason is logged and shown in a message
  box naming the log (a panic of the last one is shown as a crash, with
  `crash.log`), and TraceDraw ends with an error.
- A renderer can also end the program without an error to hand on: a
  graphics driver that crashes the process, or hangs it until it is
  closed, inside wgpu's set-up. So before the window is opened the start
  writes the renderer it tries to `renderer-attempt` in the settings
  folder, and removes the file only once a frame of the window reached
  the screen (`gpu::note_frame`: the root window's second frame begins,
  so eframe drew and presented the first). The window being made is not
  enough: eframe keeps it hidden until its first frame is drawn, and a
  driver that hangs drawing or presenting that frame (Vulkan on a
  GeForce GT 750M beside an Intel HD 4600, #1999) left it hidden for
  good while the start already counted as working. A start that finds
  the file logs "the last start did not show the window with ..." and
  begins with the renderer after that one (after the last one, the
  first choice again); `--renderer=` from a hand-over still wins.
  The renderer that then opens the window is remembered as above, so a
  computer whose card crashes in wgpu opens with OpenGL from the second
  start on, without `--renderer=gl` typed (#570,
  `gpu::tests::a_start_that_never_opened_its_window_is_followed_by_the_next_renderer`,
  `gpu::tests::a_window_whose_first_frame_never_shows_goes_on_with_opengl`).
  The renderer that works is remembered (`working_renderer`) only then
  too, once its first frame is on the screen
  (`gpu::tests::a_frame_counts_as_shown_once_the_next_one_begins`).
- A start that stands in for a renderer that showed nothing (the last
  start left `renderer-attempt` behind and this one draws with another
  renderer than Options asks for, `gpu::fell_back`) says so once in the
  status bar as soon as its first frame is shown: "The last start could
  not show the window, so TraceDraw now draws with ...", and a click on
  it opens Options > General to choose the graphics card or hardware
  acceleration again; a new choice there is tried afresh at the next
  start (`gpu::tests::the_fallback_is_said_only_after_a_failed_start`).
  `--renderer=gl` typed with nothing failed says nothing.
- A start that has shown no frame 20 seconds after it began
  (`gpu::WINDOW_WAIT`: the driver hung it inside wgpu's set-up or while
  it drew the first frame, so it never comes back to hand over; logged
  as "no frame on the screen after 20s with ...") starts TraceDraw again with the next
  renderer itself, the other arguments kept, and ends. Before that it
  answers no to later starts, so a file opened meanwhile goes to a window
  of its own instead of to the window that never shows. With the last
  renderer it only logs and keeps waiting, which may just be slow. So the
  first start opens too, not only the one after it (#570,
  `gpu::tests::a_start_hung_without_its_window_goes_on_with_the_next_renderer`,
  `instance::tests::a_start_without_its_window_declines_files`).
  A start that already handed the window to the next renderer (that
  renderer failed at once and it waits for the new start) is settled:
  its watch stops, so no second TraceDraw opens 20 seconds later beside
  the one in use
  (`gpu::tests::a_start_that_handed_over_is_not_started_again`).
- The log names every graphics adapter wgpu offers (backend, type,
  vendor and device ids, driver) with why it was taken or left, the
  renderer each start tries, the one the window was made with ("the window
  was made with ...; waiting for its first frame") and "the first frame
  reached the screen with ..." once it is shown; an
  OpenGL start adds the driver's vendor, renderer and versions.
- The log goes to `tracedraw.log` in the settings folder as well as to
  the console (written afresh each start; a start handed over to the
  next renderer adds to it). A panic is written to `crash.log` there and
  shown in a message box naming that file, once; the Windows build has
  no console, so a start that failed showed nothing (#570,
  `startup_log::tests::the_log_and_the_crash_report_go_in_the_settings_folder`).
- A TraceDraw that closed with an error offers its report at the next
  start; a step that takes long never brings a message
  (`hang_watch.rs`, desktop and Android; not in the browser). The frame
  marks when it begins and ends and the steps it passes
  (`frame_stats::mark`); a watch thread looks every second, and a frame
  still being built after 10 s has `hang.log` written in the settings
  folder, once: the version, the system, the renderer, the last step
  the frame got through, the tool, the last command, how many drawings
  are open and how many pages, objects and pictures the active one
  holds (never its name or contents), and the last 40 lines of
  `tracedraw.log`; the log gets a warning line. A frame that comes
  through adds "Responding again after N s.". That file is there for a
  report the user chooses to make: no message is shown for it, in that
  run or at the next start, where it is moved to `last-hang.log`. From
  0.50.3 to 0.51.0 a message offered it, which made every long step (a
  big file saved, a heavy effect) read as a crash (#4011, #4018, #4025,
  #4035, #4048). A `crash.log` (a panic) is offered at the next start,
  once: it is moved to `last-crash.log`; one older than 14 days, or
  written by another version (#4042), is moved aside without asking.
  The first panic of a run starts `crash.log` and is the one shown;
  one that follows it is added under "After that:" (on macOS a panic
  in the window's code is followed by "panic in a function that cannot
  unwind", which alone reached the reports of #4017 and #4042). The
  message (Help: "When TraceDraw closes with an error") has Send Report
  (a new issue on GitHub from the bug report form, with the title, the
  summary, the system and the version filled in, never the log, and
  the folder holding the report opened for it to be attached), Show
  Report (the report in the system's viewer) and Not Now. Nothing is
  sent by itself (#3687, #3665, #3883,
  `hang_watch::tests::a_long_step_is_noted_in_the_file_once`,
  `only_a_crash_of_this_version_is_offered`,
  `the_issue_is_filled_in_with_the_summary`,
  `startup_log::tests::a_second_error_is_added_under_the_first`).
- At start the log names the processor and its threads (and on Windows
  the version and build, from `RtlGetVersion`), and wgpu's own lines on
  which backends started and which adapters it left out
  (`wgpu_core::instance` at debug; the default filter is
  `info,wgpu_core::instance=debug`, `RUST_LOG` replaces it). The first
  frame logs how long the start took, the window's size in pixels, the
  pixels per point and the monitor's size. With `RUST_LOG=debug` (or
  `info,tracedraw=debug`) a line every 10 s while frames happen gives
  their count, how many had input, the mean and longest time to build
  one, the mean and longest gap between them, and the five most frequent
  reasons a frame was asked for; an idle window logs nothing, and with
  debug off nothing is measured (#616,
  `frame_stats::tests::frames_are_summed_up_every_ten_seconds`,
  `startup_log::tests::the_log_names_the_computer`).
- Slow frames are logged at every level (d#2729, d#2670: a delay after
  every click on some Windows computers): a frame that took 250 ms or
  more to build names its slowest steps (before the interface, the
  menus, the bars, the dockers, the drawing, the dialogs, after the
  interface), and a frame asked for at once that came 250 ms or more
  after the one before says how long that one took to reach the screen
  (drawn on the graphics card and shown) and which renderer draws the
  window. At most one line every 5 s, counting the slow frames in
  between ("slow frame: built in 1946 ms (the drawing 1900 ms, ...)";
  `frame_stats::tests::slow_frames_name_their_slowest_steps`).
- The Windows builds link the C runtime statically (`.cargo/config.toml`,
  `+crt-static`): they do not need `vcruntime140.dll` (#570).
- The browser build draws with WebGL.
- A software adapter drawing the window (wgpu's CPU adapter, WARP on
  Windows, or an OpenGL renderer named GDI Generic, llvmpipe, softpipe,
  lavapipe or SwiftShader) rasterizes every frame on the CPU, and every
  pointer move is a frame, so the window then keeps lighter (#616):
  frames begin at least 1/30 s apart (the pointer moves in between are
  merged into the next frame), menus, dialogs and dockers cast no
  shadows, and the drawn pointers (cross hair, I-beam, hands, magnifiers
  and the others) give way to the system's nearest, as a drawn one
  trails the real pointer by a slow frame. The status bar says it once,
  naming the adapter, and the log says it at start. With Use hardware
  acceleration off in Options that is the reason, so the note says so
  ("Drawn on the CPU (...): hardware acceleration is off. Click to turn
  it on in Options > General.") and a click on it opens Options at the
  General page; with it on, the note says the card's own driver makes it
  faster, and is not a link. Nothing is turned on by itself: some cards
  draw wrongly with acceleration
  (`pick_drag_tests::the_software_renderer_note_says_hardware_acceleration_is_off`).
  A graphics card is
  never paced (`gpu::tests::frames_are_paced_to_the_cap`,
  `gpu::tests::software_renderers_are_recognised`,
  `ui::cursors::tests::a_software_adapter_shows_the_system_pointers`).
- With Use hardware acceleration off, when working on the drawing turns
  out slow on the software adapter and this computer has a graphics
  card, TraceDraw says so once a run (`ui::gpu_hint`): of the last 60
  frames of a drag, a scroll or a zoom (a frame following another one of
  work, gaps over a second left out as pauses), 30 or more came over
  0.1 s apart (under ten a second). The card is the first separate or
  built-in one the system lists, never a virtual or software adapter,
  looked for on a thread of its own (`gpu::card_found`). The message
  shows once the work stops and no other dialog is open; it names the
  card and offers Turn On (ticks the option, from the next start), Options
  (Options > General) and Not Now, with "Do not show this message again",
  which clears "When drawing is slow and hardware acceleration is off" in
  Options > Global > Warnings (on by default, desktop only). With the
  option on and the window still on the CPU, the card's driver failed, so
  no hint shows (`ui::gpu_hint::tests`).

## Back to the defaults

Pressing F8 while the splash screen shows asks, once the editor is up,
whether to reset every preference to how TraceDraw comes (Options >
Global > Reset all settings... asks the same). Reset keeps the recent
drawings, the last folder and the window's size; Cancel changes
nothing. `tracedraw --reset-settings` resets without asking (scripts,
support). Drawings are never touched.

- `splash::tests::f8_while_starting_asks_to_reset_the_settings`
- `settings::tests::a_reset_keeps_history_and_nothing_else`
- `app::tests::resetting_the_settings_brings_back_the_defaults`

## Window state

On Linux the window (splash and main window alike) gives the application
id `tracedraw` (`splash::APP_ID`): the Wayland `app_id` and the class of
its X11 `WM_CLASS`, which docks and task bars match to the installed
`tracedraw.desktop` (its file name and `StartupWMClass=tracedraw`) to show
TraceDraw's icon. It was the window's name, "TraceDraw", and a dock such as
Plank showed a blank icon (#1718,
`splash::tests::the_window_says_which_desktop_file_it_belongs_to`).

The main window's state is kept in the preferences on exit: maximized or
not, and its inner size while it was neither maximized nor minimized.
The size is kept in system points (pixels over the system's scaling of
the monitor), not in interface points, which shrink as the interface
size (Options, or the system's text size) grows: the splash opens the
window before the interface size applies, and a size kept in interface
points came back smaller at every start (#787,
`splash::tests::the_window_comes_back_at_its_size_with_a_larger_interface`).

The splash turns into the main window by asking for its decorations,
its kept size and its position only. A window that should start
maximized (it was left maximized, or its kept size does not fit this
monitor) is maximized from the main window's first frame on, once the
window system has applied that size: on Windows a size applied after
the maximize left the window at its normal size in the corner of the
screen with the maximized button state (#787, seen with the interface
in Chinese and a new drawing at start, whose slow first frames change
the timing).

Without the splash screen the main window is made at its kept size and
maximized from the start when it was left maximized, and it opens at the
screen's size with no step in between. The kept size is the size it
restores to. The patched eframe (`vendor/README.md`) does not ask for the
size and position again once it has made a maximized window: egui-winit
did, and on Windows a size asked for after the maximize clears it, so
the window was restored to its normal size (shown while it was) and then
maximized again, and it opened at that size first and grew to the screen
after (#787, seen with the splash screen turned off in Options,
`splash::tests::without_the_splash_a_maximized_window_opens_at_the_screen_size`).

For the first 30 frames of the main window and at least its first 3
seconds (`splash::SETTLE_FRAMES`, `splash::SETTLE_SECONDS`) its state is
not kept: the window system may still report the splash's state then.
Meanwhile, every quarter of a second, a window that should start
maximized is checked against the monitor, not only by the state it
reports: one that reports it is not maximized is asked to maximize, and
one that reports it is maximized but has not filled at least 96 % of
the monitor's width or height (a taskbar sits on one side; a window at
its normal size starts at 95 % at most) for a quarter of a second is
restored and then maximized again (a second maximize does not change
such a window). It stops once the window is maximized and fills the
screen, and after 6 requests; each request is logged (#787,
`splash::tests::a_maximized_window_left_at_its_normal_size_is_maximized_again`,
`splash::tests::the_window_settles_for_its_frames_and_its_time`,
`splash::tests::a_dropped_maximize_is_asked_for_again_and_a_large_window_fills_the_screen`).

## Checks

- `ui::about::tests::the_about_box_draws_on_the_welcome_screen`
- `ui::brand::tests::the_embedded_icon_decodes`
- `ui::brand::tests::cubic_helpers_follow_the_curve`
- `ui::brand::tests::the_main_curve_spans_the_right_part`
- `splash::tests::progress_waits_for_the_fonts_and_holds_nothing_back`
- `splash::tests::the_status_names_the_file_being_opened`
- `splash::tests::the_main_window_keeps_a_sensible_size`
- `splash::tests::the_main_window_is_centred`
- `splash::tests::the_main_window_opens_on_the_primary_monitor_where_it_lies`
- `splash::tests::without_a_primary_monitor_the_reported_one_is_used`
- `splash::eframe_monitor_place::tests::a_window_is_centred_where_the_monitor_lies`
- `splash::tests::the_main_window_is_drawn_plain_until_it_has_grown`
- `splash::tests::a_window_that_starts_maximized_is_drawn_plain_until_it_fills_the_screen`
- `splash::tests::a_window_that_never_grows_gets_the_editor_after_a_second`
- `splash::tests::a_splash_frame_draws_and_then_starts_the_editor`
- `splash::tests::the_editor_does_not_wait_for_system_fonts_the_language_does_not_need`
- `splash::tests::a_language_that_needs_a_system_font_waits_for_it`
- `splash::tests::the_editor_waits_for_the_font_list_with_the_splash_drawn`
- `splash::tests::the_font_list_is_read_in_the_background`
- `start_tests::the_editor_starts_once_the_fonts_are_in`

## Recent drawings on the Welcome Screen

Get Started lists the drawings opened or saved last (ten at most), each
with a thumbnail of its first page, its name and its folder; a click
opens it, a drawing whose file is gone is greyed out, and Clear list
forgets them.

- While the pointer is on a row an x shows at its right; a click on it
  takes that drawing off the list, and so does Remove from list in the
  row's right-click menu (for a drawing whose file is gone too). The
  other drawings stay in their order, the drawing's thumbnail is
  deleted, and the file itself is left alone (#1152).
  `pick_drag_tests::a_recent_document_comes_off_the_list_by_itself`
- Whether a drawing's file is still there is asked of the disk on a
  worker thread, once and then again at most every 2 s while the list
  shows; the list draws with the last answer, a file not looked at yet
  counting as there. The list asked the disk about every drawing every
  frame on the window's thread, so a drawing on a network share that did
  not answer, or a drive waking up, held the window, at start-up too
  (#1388). `file_presence::tests::a_disk_that_hangs_never_holds_the_window`,
  `file_presence::tests::the_answer_comes_from_the_disk`,
  `file_presence::tests::an_old_answer_is_asked_again`

- The thumbnail is made when a drawing is opened or saved: the first
  page rendered with a white background, 160 pixels on its long side,
  kept as PNG in the preferences folder under `thumbnails/`, named by a
  hash of the drawing's path (FNV-1a, the same from one run to the next).
  Saving again makes it again.
- Clear list removes the thumbnails too. The browser version records no
  recent drawings, so it makes no thumbnails.
- `thumbnails::tests::opened_and_saved_drawings_get_a_thumbnail`

