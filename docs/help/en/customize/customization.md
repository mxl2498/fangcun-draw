# Customization options

[[menu.tools > menu.tools.options > menu.tools.options_customization]] sets the
look of the interface, your own keyboard shortcuts, which bars show and how
the color palette behaves.

## Appearance {#appearance}

![The Appearance page of the customization options](../../img/customize-customization-appearance.png)

- [[options.center_dialogs]]: dialog boxes open in the middle of the window;
  off, they open where you left them.
- [[options.ui_shadows]] (fewer shadows help slower graphics).
- [[options.translucent_menus]]: open menus let the drawing show through them, at the [[options.menu_opacity]] beside the box (off by default).
- [[options.colored_icons]]: each group of tools gets a color of its own.
- [[options.docker_tabs_icons_only]]: the panel tabs at the window's sides
  show their pictures alone, the name in the tip. Off, each tab shows its
  picture and name, and a column with more tabs than fit slides.
- [[options.ui_size]]: how large menus, bars, icons and panels are, relative
  to the scaling your system gives the monitor (100% at first).
  [[options.reset_to_default]] goes back to 100%. The interface size never
  changes the size of your drawing. [[options.follow_text_size]] makes it
  grow with the desktop text size.
- [[options.color_section]]: the [[options.theme]] (Light, Medium Light,
  Medium Dark, Dark or High Contrast), [[options.follow_high_contrast]], and
  the [[options.desktop_color]] around the page. The button at the right end
  of the status bar switches between light and dark.

## Commands {#commands}

![The Commands page of the customization options](../../img/customize-customization-commands.png)

The page lists every command of the menus, with its shortcut, and the tool
keys. Type in [[options.find_command]] to filter the list.

To give a command your own shortcut:

1. Click the command's shortcut button.
2. Press the keys, such as <kbd>Ctrl+Alt+K</kbd>. <kbd>Esc</kbd> stops waiting.

Your shortcuts come before the built-in ones: when you take a key another
command uses, the page says which command lost it. The menus show your
shortcut. The **x** beside a shortcut removes it, and resetting to the
defaults removes them all. Tool keys are a letter or <kbd>Shift</kbd> and a
letter. See [Keyboard shortcuts](../reference/keyboard-shortcuts.md).

A command can have several shortcuts: a new key joins the ones it has (a
built-in key keeps working beside it), and each key has its own delete
button. The buttons of the bars that run a menu command (New, Open, Save,
Undo, Zoom In and others) take shortcuts too, the same keys as their menu
command, and so do rows the menus show only at times (such as Finish Editing
Contents). A **Toolbar buttons** list holds every button of the Standard and
Zoom toolbars: drag a button you removed from a bar back onto it from there.

The **Property bar buttons** list holds the property bar's buttons the bars
have shown (the Shape tool's node buttons, the page buttons and the rest),
by the name their tip gives. A shortcut given to one clicks that button on
the property bar, when the bar shows it and it can be used; otherwise the
status bar says the command cannot run now.

A command dragged onto a toolbar shows its picture there, or its name when
it has none. On the **General** tab, **Icon** shows the command's picture:
**Choose...** opens the pictures of the other commands and of the tools, and
a click gives the command that one, in the menus and on the toolbars;
**Reset to Default** gives it its own back.

## Command Bars {#command-bars}

![The Command Bars page of the customization options](../../img/customize-customization-command-bars.png)

[[options.command_bars_hint]] [[menu.window.toolbar_menu_bar]],
[[menu.window.toolbar_standard]], [[menu.window.toolbar_property_bar]],
[[menu.window.toolbar_toolbox]], [[menu.window.toolbar_status_bar]],
[[bars.palette]], and the [[menu.window.toolbar_text]],
[[menu.window.toolbar_zoom]] and [[menu.window.toolbar_transform]] toolbars.
[[options.reset]] puts the bars back. Under [[options.other]]:
[[bars.lock]], [[bars.property_wrap]], [[bars.property_icons]] (a property bar longer than the
window goes on to a second and a third row; off, it slides on one row)
and [[options.show_outline_flyout]].

[[options.toolbar_drag_hint]]

## Color Palette {#color-palette}

![The Color Palette page of the customization options](../../img/customize-customization-color-palette.png)

- [[options.palette_auto_update]] and [[options.palette_show_document]] (both
  on).
- [[options.palette_position]] (Top, Bottom, Left, Right or Floating),
  **Rows** (1 to 8, or Fit) and **Swatch size** (Extra Small to Extra Large)
  of the default palette, as its own menu sets them: a floating palette
  takes the rows at its length. The position stays while the toolbars are
  locked.
- [[options.palette_swatches]]: [[options.palette_no_color]] (on), and what
  the [[options.palette_right_button]] does: [[options.palette_set_outline]]
  (at first) or open the [[options.palette_context_menu]].

See [Color palettes](../color/palettes.md).

## Context Menus {#context-menus}

Choose [[options.context_menus]] under Customization to manage 32 right-click
menu locations independently. Select a location with [[options.context_menu_scene]], then use
[[options.context_menu_search]] to find an operation and clear its checkbox
to hide it there. Operations remain in this list when the current selection
cannot use them.

All operations are visible by default. Each location has its own choices:
hiding an object operation on the canvas does not hide it in the Objects panel.
Dynamic lists such as target layers and font collections are managed as one
operation, so changing their names does not reset your choices.

[[options.context_menu_reset]] restores the selected menu;
[[options.context_menu_reset_all]] restores all menus. [[dialog.ok]] saves the
choices with application settings; [[dialog.cancel]], Escape or the close
button restores the choices from when Options opened. Main menus, shortcuts and command
search continue to offer the original commands.

Expand a submenu to see its indented children. Drag a row's handle, or use [[options.context_menu_move_up]] and [[options.context_menu_move_down]], to reorder items at the same level. Moving a parent carries its children with it; items cannot move into another parent. Search keeps the parents of matching items visible. Restoring a menu resets both visibility and order, and cancelling Options restores both to their values when the dialog opened.

The document palette's swatch menu and its entry in Palette Manager have
separate settings. Dynamic targets retain their own order; in Object Styles,
the list of document styles keeps its position between the static actions.
New operations added by a later version remain visible and follow saved
items in a customized sibling list.
