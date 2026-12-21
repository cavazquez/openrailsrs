# Continuación: recursos, vapor, Mitre y alpha

El menú muestra disco, RAM y VRAM estimados antes de iniciar, incluyendo
modelos, cabina, sonidos e includes de la formación revisada. Los tamaños se
obtienen en el trabajador de auditoría; no requieren abrir la preview. Son
rangos de planificación, no mediciones de residencia. Un inventario limitado
o recursos ausentes se identifican como parciales. Un rango superior a la RAM
disponible al revisar muestra un aviso. Distancia y detalle cambian el rango.
F8 conserva las mediciones de la partida.

El [ciclo de vapor OR 1.6.1](NATIVE_STEAM161.md) admite ahora un ténder
adyacente declarado por el WAG, purga de caldera y arenero a vapor cuando
corresponde. Respeta las posiciones originales de los mandos de tiro y fuego.
Hay ensayos de separación, persistencia, rechazo de coches que no son ténder
y una regresión de 1.601 filas del B1 original con los límites previos.

El [Retiro–Tigre preparado](../examples/routes/mitre/retiro_tigre/README.md)
usa 17 estaciones y el Toshiba original de Diego Rivera instalado aparte.
El corredor OSM y horario de práctica no equivalen al paisaje nativo de FCGBM.
La entrega alpha.6 quedó pendiente de la cabina SERIES2000 de MSTS.
La continuación local posterior ya usa la ruta nativa RET-TIG y esa cabina
original instaladas por separado; ver [la continuación de paisaje y actividades](SCENERY_LAUNCH_ALPHA7.md). El script de preparación extrae el instalador identificado
sin ejecutarlo, conserva hashes y produce una auditoría de los faltantes.

La versión de empaquetado es 0.1.0-alpha.6, core24/amd64. Esta preparación
local no publica en Snap Store. Los recibos finales y paquetes se guardan en
`tmp/followup-3-5-9-10/distribution/`. El manifiesto registra el commit base,
los cambios locales y los hashes del árbol realmente compilado; no se presenta
como una construcción del commit base sin cambios.
