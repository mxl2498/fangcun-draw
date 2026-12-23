# Plugins (#1802)

A plugin is a JavaScript script, written against the object model of the
Scripts panel (`behavior/scripting.md`), that adds commands to
Tools > Plugins (`plugins.rs`, `scripting::plugin_info`,
`scripting::run_plugin`). It defines one global object:

```js
const TraceDrawPlugin = {
  name: 'Boxes',                 // required
  description: 'Packaging boxes.', // optional
  version: '1.0',                // optional
  commands: [                    // or one run() of its own
    { name: 'Square box', run() { ActiveLayer.CreateRectangle(20, 20, 50, 50); } },
  ],
};
```

- **Installing**: Tools > Plugins > Install Plugin (a `.js` file) or the
  Scripts panel's **Install as Plugin**. The script is checked first: it
  runs against an empty drawing with the limits of AI Drawing scripts and
  nothing it does is kept, then `TraceDrawPlugin` must have a name and at
  least one command with a `run()` function (a command without a name is
  called "Command n"; a plugin with a `run()` and no `commands` is one
  command named after the plugin). It is kept in the preferences
  (`plugins`) with its source; a plugin of the same name is replaced and
  keeps whether it was on.
- **The menu**: Tools > Plugins lists each plugin that is on, a submenu of
  its commands (a lone command as an item), then Plugin Manager, New
  Plugin and Install Plugin.
- **Keyboard shortcuts**: each command is a menu command with a key of
  its own (`plugins::command_key`, `menu.plugin_command.<plugin>|<command>`),
  so Options > Customization lists it under Tools by its name and gives it
  a shortcut like any other; the menu row shows it (#3519).
- **Running a command**: the plugin's script runs as the user's own
  script, then its command's `run()`; the changes are one undo step named
  "Plugin". What it prints goes to the Scripts panel's output. An error
  keeps what ran before it (as a script does) and goes to the status bar.
- **Plugin Manager**: each plugin with its version, description and
  commands; On (off keeps it installed and takes its commands out of the
  menu), Edit (its source into the Scripts panel, JavaScript chosen) and
  Remove; Install Plugin and New Plugin.
- **New Plugin**: an example plugin of two commands in the Scripts panel
  (`plugins::TEMPLATE`).

## Layer context commands

An installed plugin can also declare `layerCommands`. These commands appear
under **Plugins** in a layer's context menu in the Objects panel. A plugin
can declare both menu commands and layer actions, or just layer actions.

```javascript
const TraceDrawPlugin = {
  name: "Layer tools",
  layerCommands: [
    {
      name: "Count objects",
      run(layer) {
        print(layer.Name + ": " + layer.Shapes.Count);
      }
    }
  ]
};
```

The callback receives the clicked scripting `Layer`, even if a different
layer is active or several layers are selected. Opening or using the
command does not activate the clicked layer. Effects of the script
follow the same undo and error behavior as regular plugin commands.
Disabling the plugin removes the actions from the layer menu.

## Interactive canvas tools

A plugin can declare `canvasTools` alongside its regular commands or on
its own. Choose the tool under **Tools > Plugins**. The pointer label
accepts `{x}` and `{y}`, replaced with page coordinates in millimeters.
A click calls `onClick(event)`, with `x`, `y`, and the previous clicks
in `points`. Return a nonempty string to label a marker at that click.
Return nothing to skip the marker.

```javascript
const TraceDrawPlugin = {
  name: "Reference points",
  canvasTools: [{
    name: "Pick reference points",
    pointerLabel: "X {x} mm, Y {y} mm",
    onClick(event) {
      if (event.points.length < 3) return String(event.points.length + 1);
    }
  }]
};
```

Wheel zoom and middle-button pan remain available. Markers stay at the
same page coordinates and the readout follows the pointer. Escape,
choosing another tool, or disabling the plugin clears the session.
The overlays are not artwork and are not saved or exported.

Each click runs with a temporary scripting host. Document mutations
and JavaScript globals do not persist between clicks. Use the event's
previous points for session input. The host processes at most 64
clicks per activation and limits marker and pointer text to 128 characters.

Tests: `plugins::tests`.

## Window buttons (#2574)

Options > General, "Minimize, Maximize and Close buttons on the menu bar"
(off by default; desktop only, `settings.window_buttons`) puts the three
buttons at the right end of the menu bar, 40 points each
(`window_buttons.rs`), for a window without the desktop's title bar.
Minimize and Maximize/Restore send the window commands; Close does what
File > Exit does, asking about drawings not saved. The empty part of the
menu bar between the last title and the buttons acts as a title bar: a
drag moves the window, a double click maximizes or restores it.

Tests: `window_buttons::tests`.
