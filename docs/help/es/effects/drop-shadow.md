# Sombras

> *Traducción automática: esta página puede ir por detrás de la versión en inglés.*

Una sombra es una sombra suave bajo un objeto, como si flotara sobre la
página. Es una copia de la silueta del objeto en el color de la sombra,
desplazada y desenfocada.

## Para añadir una sombra {#create}

1. Elija la herramienta [[tool.drop_shadow]] en el menú desplegable Efectos.
2. Arrastre desde un objeto hasta donde debe caer la sombra.

Los marcos de recorte y los grupos también admiten sombras: un marco proyecta
la sombra de lo que muestra (su relleno y el contenido dentro de él), y un
grupo la sombra de cada uno de sus objetos. Un clic en una sombra con la
herramienta [[tool.pick]] selecciona su objeto; con la herramienta
[[tool.drop_shadow]] muestra los tiradores de la sombra, y arrastrar la sombra
la mueve. Las sombras aparecen en los PDF exportados e impresos, con su color,
opacidad y difuminado.

Un doble clic en una sombra con la herramienta [[tool.pick]] elige la
herramienta [[tool.drop_shadow]] para su objeto, con los tiradores de la sombra
en la página y sus ajustes en la barra de propiedades. Haga clic con el botón
derecho en un objeto con sombra y elija [[context.edit_shadow]], o use el mismo
botón en la sección de la sombra del panel Propiedades, para lo mismo. Un
objeto con sombra propia siempre se selecciona con un clic en él, también donde
cae encima la sombra de otro objeto.

## Ajustes {#settings}

En la barra de propiedades:

- el **desplazamiento** de la sombra (2 mm a la derecha y 2 mm hacia abajo de
  forma predeterminada);
- su **opacidad** (50% de forma predeterminada);
- su **calado**, la suavidad de su borde (15% de forma predeterminada);
- su **color** (negro de forma predeterminada).

[[menu.object > menu.object.effect_group > menu.object.clear_effect]] quita la sombra. Para copiar la
sombra de otro objeto, use
[[menu.object > menu.object.effect_group > menu.object.copy_effect > menu.object.copy_shadow_from]].

Seleccione una sombra separada. Arrastre con [[tool.interactive_fill]] para
aplicar un degradado de color, o con [[tool.transparency]] para variar la
opacidad a lo largo del arrastre. La sombra conserva sus bordes suaves.
