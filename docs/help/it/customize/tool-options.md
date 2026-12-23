# Opzioni degli strumenti

> *Traduzione automatica: questa pagina può essere meno aggiornata della versione inglese.*

[[menu.tools > menu.tools.options > menu.tools.options_tools]] imposta come si
comportano gli strumenti e quali nuovi oggetti disegnano. La maggior parte di
questi valori si trova anche nella barra delle proprietà di ciascuno
strumento.

## Selezione {#pick}

![Le opzioni dello strumento Selezione](../../img/customize-tool-options-pick.png)

- [[options.crosshair_cursor]]: il puntatore è un mirino a croce.
- [[options.treat_all_filled]] (attivo): fare clic all'interno di un oggetto
  senza riempimento lo seleziona.
- [[options.marquee_touching]] (disattivato): un riquadro di selezione
  seleziona anche gli oggetti che tocca soltanto; <kbd>Alt</kbd> seleziona
  allora solo quelli completamente all'interno.

- [[options.ctrl_shift_keys]] [[options.keys_traditional]]: [[options.keys_traditional_tip]]
  [[options.keys_windows]]: [[options.keys_windows_tip]]

## Gomma {#eraser}

![Le opzioni dello strumento Gomma](../../img/customize-tool-options-eraser.png)

[[options.eraser_width]] (6,35 mm in partenza), e [[options.eraser_round]] o
[[options.eraser_square]].

[[options.eraser_reduce_nodes]]: [[options.eraser_reduce_nodes_tip]]

## Zoom e spostamento {#zoom-pan}

![Le opzioni di zoom e spostamento](../../img/customize-tool-options-zoom-pan.png)

- [[options.zoom_right_button]]: [[options.zoom_out]] (in partenza) o il
  [[options.context_menu]].
- [[options.wheel_action]]: [[options.wheel_zoom]] o [[options.wheel_scroll]].
- [[options.zoom_relative_1to1]] (attivo): lo zoom 100% è la dimensione reale alla
  risoluzione dello schermo calibrata; disattivo, sono 96 pixel per pollice.
- [[options.wheel_center_mouse]] (disattivo): uno zoom con la rotellina porta il punto
  sotto il puntatore al centro della vista, insieme al puntatore.
- [[options.smooth_zoom]] (attivo): uno scatto della rotellina zooma con un breve
  scorrimento invece di un salto; più veloce gira la rotellina, più è breve.
  Disattivo, ogni scatto zooma subito.
- [[options.light_zoom]]: [[options.light_zoom_tip]]
- [[options.pan_reuse]]: [[options.pan_reuse_tip]]
- [[options.sharpen_reduced]]: [[options.sharpen_reduced_tip]]
- [[options.tiny_text_strips]]: [[options.tiny_text_strips_tip]]
- [[options.wheel_zoom_step]] di quanto uno scatto ingrandisce o riduce, da 1 a
  100 per cento (15 % all'inizio).
- [[options.pan_right_button]] [[options.zoom_out]] o il [[options.context_menu]] (all'inizio).
- [[options.pan_inertia]] (disattivo): una panoramica rilasciata mentre il
  puntatore si muove ancora fa scorrere la vista nella stessa direzione,
  rallentando fino a fermarsi. Un clic o la rotellina la ferma. Vale per lo
  strumento Panoramica, il pulsante centrale e due dita.

## Mano libera/Bézier {#curves}

![Le opzioni degli strumenti Mano libera/Bézier](../../img/customize-tool-options-curves.png)

- [[options.freehand_smoothing]]: da 0 a 100 (50 in partenza).
- [[options.join_within]]: quanto vicino a un nodo finale deve iniziare una
  linea per continuare la curva (5 pixel dello schermo in partenza). Vedi
  [Continuare una curva](../lines-shapes/lines.md#continue).

- [[options.pen_preview]] e [[options.pen_auto_add_delete]] (entrambe attive)
  per lo strumento [[tool.pen]]; vedere [Penna](../lines-shapes/lines.md#pen).
- [[options.pen_tablet]]: [[options.pen_pressure]] (attiva); vedere
  [Disegnare con una tavoletta grafica](../lines-shapes/pen-pressure.md).

- [[options.corner_threshold]]: [[options.corner_threshold_tip]]
- [[options.straight_threshold]]: [[options.straight_threshold_tip]]

## Riconoscimento forme {#shape-recognition}

![Le opzioni dello strumento Riconoscimento forme](../../img/customize-tool-options-shape-recognition.png)

[[recognize.recognition]] e [[recognize.smoothing]] dello strumento Riconoscimento
forme, da disattivato a massimo, come nella sua barra delle proprietà.

## Rettangolo {#rectangle}

![Le opzioni dello strumento Rettangolo](../../img/customize-tool-options-rectangle.png)

[[options.rectangle_corners]]: [[toolbar.corner_round]],
[[toolbar.corner_scallop]] o [[toolbar.corner_chamfer]], le dimensioni dei
quattro angoli e [[toolbar.corners_together]]. [[options.scale_corners]]:
[[toolbar.relative_corners]].

## Ellisse {#ellipse}

![Le opzioni dello strumento Ellisse](../../img/customize-tool-options-ellipse.png)

[[options.ellipse]], [[options.pie]] o [[options.arc]], con
l'[[options.starting_angle]] e l'[[options.ending_angle]].

[[options.arc_direction]]: [[options.counterclockwise]] / [[options.clockwise]].
[[options.arc_direction_desc]]

## Poligono {#polygon}

![Le opzioni dello strumento Poligono](../../img/customize-tool-options-polygon.png)

[[options.number_of_points]] e [[options.sharpness]].

## Carta millimetrata {#graph-paper}

![Le opzioni dello strumento Carta millimetrata](../../img/customize-tool-options-graph-paper.png)

[[options.rows]] e [[options.columns]] della griglia.

## Spirale {#spiral}

![Le opzioni dello strumento Spirale](../../img/customize-tool-options-spiral.png)

[[options.revolutions]], e [[options.symmetrical_spiral]] o
[[options.logarithmic_spiral]].

[[options.spiral_expansion]]: [[options.spiral_expansion_tip]]
[[options.spiral_preview_tip]]

## Tabella {#table}

![Le opzioni dello strumento Tabella](../../img/customize-tool-options-table.png)

[[options.rows]] e [[options.columns]] delle nuove tabelle.

## Quota {#dimension}

![Le opzioni dello strumento Quota](../../img/customize-tool-options-dimension.png)

Come si legge l'etichetta delle nuove quote: [[dimension.precision]],
[[dimension.units]], [[dimension.show_units]], [[dimension.prefix]] e
[[dimension.suffix]]. Le quote già disegnate mantengono la loro etichetta;
selezionatene una e usate la barra delle proprietà per cambiarla.

[[options.dimension_style]]: [[options.decimal]] / [[options.fractional]].
[[options.dimension_style_tip]]

## Quota angolare {#angular-dimension}

[[dimension.precision]], [[dimension.show_units]], [[dimension.prefix]] and
[[dimension.suffix]] of new angular dimensions.
[[options.angular_units_tip]]

## Connettore {#connector}

![Le opzioni dello strumento Connettore](../../img/customize-tool-options-connector.png)

[[connector.radius]] dei nuovi connettori arrotondati (3 mm all'inizio).

[[options.connector_gap]]: [[options.connector_gap_tip]]

[[options.connector_geometric_anchors]]: [[options.connector_geometric_anchors_tip]]

## Riempimento a maglia {#mesh-fill}

![Le opzioni dello strumento Riempimento a maglia](../../img/customize-tool-options-mesh-fill.png)

[[options.columns]] e [[options.rows]] della griglia con cui inizia un nuovo
riempimento a maglia (2 per 2 all'inizio).
