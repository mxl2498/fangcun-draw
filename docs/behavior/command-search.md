# Find Functions

Help > Find Functions (Ctrl+Shift+P, called Search Commands before
0.54.0) opens a small box at the top of
the window, over the rest of it, to find a menu command by typing part
of its name and run it, without looking through the menus.

- The list holds every command of the menu bar (the walk Options >
  Customization > Commands uses, `ui::menus::commands`), each with its
  name in the interface language, the menus it sits in and its
  shortcut (the user's own where one was given). It is gathered once
  when the box opens, not every frame.
- Typing narrows the list (`ui::command_search::ranked`): first the
  names that begin with what is typed, then the names that contain it,
  then the names that hold each typed word, then the commands whose
  name, menus or shortcut together hold each word ("object top"
  finds Object > Align and Distribute > Align Top), and last the
  names that hold the typed letters in order ("cnvcrv" finds Convert to
  Curves). Case does not count. An empty box lists every command in
  menu order.
- Up and Down move the highlight (it starts on the first row), Enter
  runs the highlighted command, a click runs the one clicked. The
  command runs as its menu row would (`ui::menus::run_command`); one
  that cannot run now (greyed in its menu) does nothing and the status
  bar says so.
- Settings are found too (live test of 0.41: "Fill open curves" took
  minutes to find). After the commands the list holds every setting of
  the Options (TraceDraw, Customization, Tools, Global, Workspaces, AI)
  and of Document Setup by its label, with the page it is on ("Options >
  Tools > Zoom/Pan", "Document Setup > General"), and each page by its
  name. A setting is also found by the words of its tip ("not closed"
  finds Fill open curves). The settings are gathered when the box opens
  by drawing each page once out of sight and keeping the labels it
  translates (`ui::options::settings_index`, `i18n::recording`), so a
  new option is found with no list to keep up; Options > Customization >
  Commands is left out (its rows are the menu commands). The Options
  dialog's page and tab are kept as they were.
- Choosing a setting opens the Options (or Document Setup) at its page,
  at its tab on Options > Text, and frames the setting's label in the
  accent colour, scrolled into view, for 2.5 seconds or until another
  page shows (`ui::options::open_at_setting`, `highlight_setting`).
- Esc or a click outside the box closes it without running anything.
- The key is free of every other command, panel and tool key, of the
  keys macOS keeps and of the keys browsers keep from a page
  (`ui::options::tests::no_two_default_commands_share_a_shortcut`,
  `no_default_shortcut_is_a_macos_system_key`,
  `ui::menus::tests::browser_alternatives_are_free`); it can be changed
  in Options > Customization > Commands like any other.

- Tools and panels are found too (#4574). After the settings come
  every panel (Window > Panels), placed as "Window > Panels", and every
  tool of the toolbox with its key, placed as "Toolbox". Choosing a
  panel opens it, or brings it to the front; choosing a tool picks it.
- The list is grouped by kind under small titles: Commands, Tools,
  Panels, Settings (`ui::command_search::rows`). Typed, the kind with
  the best match comes first and each kind lists its rows best first;
  among equals the commands come before the tools, the panels and the
  settings.
- A typing slip is forgiven: a word of four letters or more may be one
  edit (a letter added, left out, changed, or two swapped) away from a
  word of the name or its start, two from seven letters ("exprot" finds
  Export, "elipse" the Ellipse tool). A slip of the whole name ranks
  after the names that hold what was typed and before the looser
  matches. Shorter words must be typed right.
- In every interface language the English names are found too: typed
  in English, "transparency" finds the Transparency rows of a Portuguese
  interface (`Found::with_english`, `i18n::english`).
- With nothing typed, the list starts with the rows starred (the star
  at a row's right end, kept in `settings.search_favorites`), then the
  last eight rows chosen (`settings.search_recent`, newest first), then
  every row by kind.
- The field: a rounded "Find functions..." box with a magnifier and the
  key sits at the right end of the menu bar when the menu titles leave
  room for it; a click opens the box. Its right-click menu hides it, as
  do Window > Toolbars > Find Functions Field and Options >
  Customization > Command Bars (`settings.search_field`, on at first).
- In the browser version the rows show the alternatives of the keys a
  browser keeps (`shortcuts::shown`), tools and panels too: "Alt+Shift+X"
  for the Text panel, "Alt+Shift+N" for File > New. Typing such a key
  finds its row, a hint line under the list says the alternatives apply
  (`command_search.web_keys`), and the box leaves room for that line.
  The box keeps asking for the keyboard until its field has it, so the
  first letter typed after opening is not lost when the browser moves
  the focus; closing gives the keyboard back. While an input method
  composes text its keys stay with it (`web.md`, Keyboard). Checks:
  `ui::command_search::tests::the_browser_version_shows_the_keys_it_can_use`.

Tests: `ui::command_search::tests`.
