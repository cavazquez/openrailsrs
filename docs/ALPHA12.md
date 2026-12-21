# Primer viaje y gráficos de alpha.12

La [alpha.12](https://github.com/cavazquez/openrailsrs/releases/tag/v0.1.0-alpha.12) está en el canal `latest/edge` de Snap Store, revisión 11. [Verificación del paquete y las fuentes](fixtures/compatibility/alpha12-20261221/release.json). La versión instalada se puede consultar con `snap list openrailsrs`. [Historial de paquetes y verificación](DISTRIBUTION.md).

La [verificación de la versión](fixtures/compatibility/alpha12-20261221/check.json) registró 2.418 pruebas de Rust aprobadas y 60 omitidas. En una instalación limpia del Snap firmado, el tren recorrió 995,95 m y completó las tres paradas sin penalizaciones.

## Para empezar

En el inicio se ve cuántos servicios se revisaron y cuántos se pueden jugar. **Jugar ahora** arranca el viaje seleccionado cuando tiene tren validado, modelo, paisaje y terreno. **Práctica rápida** identifica un ejercicio de laboratorio. Para elegir otra formación, horario o clima, usá **Nueva partida**. Si falta algo, abrí **Biblioteca** para ver los requisitos, importar por URL o vincular tu instalación original.

![Menú de desarrollo a 1024 por 600 durante la revisión del catálogo](fixtures/compatibility/alpha12-20261221/home.png)

- **F6** abre la guía. La primera indicación depende de la cabina actual. Consultá el servicio en **F7** y respetá las señales. La ayuda refleja tus teclas reasignadas.
- **F3** muestra adaptador, FPS, memoria, cargas pendientes y recomendaciones. El percentil 95 indica el tiempo que abarca el 95 % de los cuadros de conducción. Si aparece «s/d», el controlador no comunicó ese dato.
- **F10** abre los ajustes. En gráficos podés elegir la calidad del agua. La opción baja mantiene la corriente, la media añade ondas y reflejos, y la alta calcula oleaje y espuma. Ante presión de memoria, la calidad efectiva baja sin cambiar tu preferencia.

## Paseo de la Ribera

En una instalación sin descargas, **Práctica rápida** ofrece un recorrido ficticio de un kilómetro en un coche eléctrico propio. En Puerto Chico esperá la salida, orientá el inversor hacia adelante, soltá el freno y acelerá de a poco. Entre los 150 y los 230 metros la catenaria se queda sin tensión. Podés pasar por inercia. Frená en Los Sauces, esperá la hora de salida y seguí hasta la Terminal del Río. La velocidad máxima es de 80 km/h.

| Puerto Chico | Estación de noche | Llegada |
| --- | --- | --- |
| ![Salida junto al río](fixtures/compatibility/alpha12-20261221/ribera-dia.png) | ![Dos farolas iluminan el andén](fixtures/compatibility/alpha12-20261221/ribera-noche.png) | ![Resumen de las tres paradas](fixtures/compatibility/alpha12-20261221/ribera-llegada.png) |

El [ensayo con los recursos del paquete](fixtures/compatibility/alpha12-20261221/ribera.json) completó las tres paradas con conducción automática. La desviación máxima al detenerse fue de 4,06 m. El visor cargó las once piezas con textura, preparó las dos baldosas del tramo final y encendió las dos farolas de Puerto Chico a las 21. El trazado y los horarios sirven para practicar. Los edificios, el tren, el río y las vías son modelos sencillos generados en el proyecto. La ubicación aproximada del Río de la Plata da la hora y el ciclo solar del ejemplo.

Para reproducirlo con un paquete Linux o un Snap extraído, pasá la carpeta que contiene `bin` y `share/openrailsrs`. La prueba usa una pantalla privada de Weston y pide una GPU física.

```bash
python3 scripts/check_riverside.py /ruta/al/juego --out-dir tmp/primer-viaje
```

## Qué se integró

El código de [alpha.11](https://github.com/cavazquez/openrailsrs/releases/tag/v0.1.0-alpha.11) se recuperó del archivo de fuentes cuyo SHA-256 coincide con el [recibo de la revisión 10](fixtures/compatibility/snap-alpha11-playable-20261023/release.json). Se conservan los cambios posteriores de la rama principal, entre ellos Bevy 0.20 y rodio 0.23. Las pruebas de Chiltern trabajan en directorios privados y conservan las referencias de Open Rails.

Jiff maneja fechas y zonas horarias. En Linux, la [adaptación de Bevy Winit](../vendor/bevy_winit/OPENRAILSRS.md) utiliza Crossfont en Wayland. Se requieren los paquetes de desarrollo de Fontconfig y FreeType. La compilación ya prescinde de Chrono, chrono-tz y ttf-parser.

Con un perfil vacío, de 63 servicios empaquetados se pudieron preparar 53. Los otros diez quedan fuera de Nueva partida mientras les falten requisitos. La prueba inicia la preparación con el tren predeterminado y la repite para cada servicio visible. Un servicio preparado todavía puede tener limitaciones de simulación o de paisaje más adelante en su recorrido.

```bash
python3 scripts/check_playable_bundle.py
```

## Agua e iluminación

Para [#442](https://github.com/cavazquez/openrailsrs/issues/442) se implementaron ondas analíticas y un espectro propio mediante una transformada rápida inversa de Fourier de 32 × 32. La calidad alta comparte una textura periódica entre los paños, con hasta 20 actualizaciones por segundo de simulación. La calidad media es la predeterminada y el límite en software. Ambas funcionan sin un pase de cómputo de agua. El shader usa las coordenadas de la ruta y mantiene las alturas originales. El reflejo aproxima cielo, sol, luna y la luminaria cercana. La luz se vuelve cálida con el sol bajo y las luces de estación se encienden gradualmente.

La prueba crea un canal con dos paños contiguos, una pasarela, una orilla y otro paño a distinta altura en el laboratorio distribuible. Los colores de los objetos identifican materiales de prueba.

| Calma | Viento | Noche |
| --- | --- | --- |
| ![Canal en calma](fixtures/compatibility/alpha12-20261221/canal-high-day.png) | ![Espuma con viento](fixtures/compatibility/alpha12-20261221/canal-high-wind.png) | ![Luz junto al puente](fixtures/compatibility/alpha12-20261221/canal-high-night.png) |

Resultados en RX 7600 a 1280 × 720, con 103 cuadros medidos por caso después del calentamiento. Las columnas GPU corresponden al tramo de renderizado instrumentado más largo. El tiempo de cuadro completo también incluye CPU y esperas. Las mediciones se tomaron en desarrollo con otras pruebas simultáneas. No permiten clasificar tarjetas ni estimar FPS de una compilación de entrega.

| Caso | GPU p50 / p95 en ms | Cuadro p50 / p95 en ms | Pico VRAM en MiB | Carga en s |
| --- | --- | --- | --- | --- |
| Baja | 0,47 / 0,48 | 50,05 / 75,00 | 700 | 7,59 |
| Media | 0,27 / 0,48 | 46,60 / 65,66 | 715 | 6,79 |
| Alta | 0,27 / 0,27 | 52,00 / 78,94 | 728 | 7,42 |
| Alta con viento | 0,47 / 0,65 | 62,38 / 87,82 | 715 | 8,37 |
| Alta nocturna | 0,25 / 0,26 | 36,51 / 46,73 | 612 | 6,97 |

[Mediciones Vulkan](fixtures/compatibility/alpha12-20261221/agua.json) · [Pasada por software con llvmpipe](fixtures/compatibility/alpha12-20261221/software.json) · [Pruebas de menú](fixtures/compatibility/alpha12-20261221/menu-qa.json)

```bash
cargo test --locked --workspace --all-features --no-run
python3 scripts/check_water_render.py --out-dir tmp/agua
python3 scripts/check_water_render.py --software --out-dir tmp/agua-cpu
python3 scripts/check_water_render.py --stream --out-dir tmp/agua-recorrido
```

El visor del Snap se compila sin los contadores opcionales de desarrollo.
Si `JUEGO` apunta a la carpeta del paquete extraído, este comando prueba
las cinco escenas, el viento y la geometría del canal.

```bash
python3 scripts/check_water_render.py --viewer "$JUEGO/bin/openrailsrs-viewer3d" \
  --out-dir tmp/agua-paquete --visual-only
```

Las mediciones de cuadros y tiempos de GPU, así como el viaje de ida y vuelta
de la cámara con `--stream`, requieren un visor compilado con `dev-tools`.

El control visual de 640 × 360 conserva el umbral de 16 por canal y el límite del 2 %. En la comparación con la versión anterior, 7.514 de los 8.043 píxeles distintos pertenecían al agua, 521 al contador de FPS y ocho a la vía. Al repetir con la referencia revisada se obtuvo un 0,070 % de diferencia. Tras ajustar la iluminación puntual de las estaciones, otra pasada registró un 0,092 %.

La [prueba de ida y vuelta](fixtures/compatibility/alpha12-20261221/recorrido.json) coloca la unión del canal en el límite entre dos baldosas MSTS y crea un segundo canal lejano. La cámara recorrió 7.998 m de ida y volvió al tren. El visor mantuvo el reloj en pausa a las 12:00, desplazó el origen, cargó tres paños adicionales y liberó la baldosa lejana de CPU y GPU. Al volver, 27 de 921.600 píxeles superaron el umbral de 16 por canal (0,003 %), con las dos baldosas iniciales visibles.

## Memoria, guardados y cambios de ruta

Las [dos pasadas cortas en AMD](fixtures/compatibility/alpha12-20261221/adaptadores.json) usaron el mismo ejecutable. La RX 7600 completó 234 segundos, cuatro cambios y tres restauraciones desde disco. La integrada del Ryzen 5 9600X completó 156 segundos, tres cambios y dos restauraciones. Los picos de memoria residente del proceso fueron de 902 y 879 MiB, respectivamente. Se toma el máximo de todas las muestras y del cierre, incluso si un cambio de ruta reinicia los contadores. La memoria dedicada del proceso y la compartida se registran por separado cuando el sistema las informa.

Para repetir una sesión de dos horas en Linux con Weston, generá la lista de rutas en la raíz del repositorio. Indicá parte del nombre del adaptador real en `--expect-gpu`. El parámetro verifica cuál se usó. El controlador del sistema determina cuál se selecciona.

```bash
mkdir -p tmp
python3 - <<'PY'
import json
from pathlib import Path
lab = Path("examples/player_lab").resolve()
routes = [{"path": str(lab / file), "route_root": str(lab / route)} for file, route in [
    ("scenario_connections_curve.toml", "curve_route"), ("scenario.toml", "route")]]
Path("tmp/rutas.json").write_text(json.dumps(routes))
PY
python3 scripts/check_viewer_soak.py --scenario examples/player_lab/scenario.toml \
  --route-root examples/player_lab/route --routes-json tmp/rutas.json \
  --seconds 7200 --route-interval-s 180 --audio-null --water-quality high \
  --expect-gpu AMD --out-dir tmp/amd
python3 scripts/check_gpu_matrix.py tmp/amd
```

Repetí con Intel y NVIDIA y sus propios directorios. La comprobación `python3 scripts/check_gpu_matrix.py tmp/amd tmp/intel tmp/nvidia --require-all` exige las tres marcas, un ejecutable común y restauraciones válidas. La prueba corta se activa con `--smoke` y se distingue de una sesión completa de al menos 7200 segundos.

Las pruebas cortas no certifican sesiones prolongadas. Para verificar la resistencia consultá el informe de la sesión completa. Quedan por comprobar las GPU físicas Intel y NVIDIA, las rutas extensas de otros autores y la instalación confinada del Snap de esta versión.
