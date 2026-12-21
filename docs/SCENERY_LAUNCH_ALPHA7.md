# Paisaje, actividades originales y alpha.7

Las actividades nativas se preparan con la base TDB completa de su propia
instalación. Los corredores compactos y la red de referencia de Chiltern,
cuyas longitudes se ajustaron para ensayos de física, no sustituyen esa base.
Los archivos derivados se guardan en la caché del jugador y los originales
permanecen intactos. Las posiciones PAT fuera de la red se rechazan. Si una edición posterior añadió
desvíos después del último punto original, se conserva el recorrido conectado
hasta su vector terminal; no se proyecta el final sobre una vía ajena.

El menú identifica los laboratorios mediante `player-content.json`, tanto
los ejercicios sin paisaje como los que usan un decorado de prueba. Las rutas
requieren archivos WORLD y terreno, además de la formación y sus recursos.
La presencia de esos archivos no certifica todos los kilómetros del paisaje.
Las actividades originales conservan su formación y hora de salida por defecto.
Los bosques nativos con población cero no crean mallas vacías; así se evita
un error del asignador gráfico al cargar sus sectores del paisaje.
Las matrices de instancias usan atributos de vértice separados de los colores,
UV adicionales y tangentes de las mallas nativas. Esto evita una colisión de
índices de atributos al cargar sectores de LIRR, en el dibujo y en las sombras.

El lector de horarios respeta el orden de los registros, los campos retenidos
y los valores repetidos. El tráfico TRF admite relojes negativos y aplica la
corrección de Open Rails 1.6.1. Los andenes ajenos al PAT de un tren AI generan
un diagnóstico y no eliminan ese tren. Las formaciones estacionadas no requieren
tracción; los trenes AI no requieren la cabina del jugador, pero conservan sus
modelos y sonidos originales. Las ubicaciones de eventos que no existen en la
red se mantienen sin activar y se identifican en el diagnóstico de la actividad.

El importador reutiliza una copia inmutable de la red identificada por sus
bytes, e invalida la copia si cambia el archivo. La caché de derivados permite
entradas de 128 MiB dentro del límite total previo de 256 MiB, suficiente para
la red nativa completa de Chiltern.

La alpha.7 es una preparación local, sin publicación en Snap Store. No incluye
rutas descargadas, cabinas SERIES2000, sonidos ni otros recursos comerciales de
MSTS. La instalación privada de Mitre usa el Toshiba y paisaje RET-TIG originales.
Las cinco prácticas Mitre incluidas en los ejemplos requieren completar su
paisaje antes de iniciarse desde el menú.

Los recibos locales de comprobación se guardan en
`tmp/followup-four-20261017/`. El alcance de cada viaje, captura y paquete se
registra junto a su resultado; una importación correcta no equivale a un viaje
completo ni a paridad gráfica con Open Rails.

Las pruebas de conducción sin render completaron Retiro–Tigre (17 paradas),
Northolt Park–West Ruislip (3) y Brooklyn–Rockaway Park (2, con 12 trenes de
tráfico). El tren AI `rpvbt0-4` omite FAR ROCKAWAY durante la preparación previa:
el mismo fallo se reprodujo con la alpha.6 y sus archivos de lanzamiento previos.
Sigue siendo una limitación conocida del conductor AI, aunque el viaje del
jugador termina. No se eliminó ese tren para obtener el resultado.
