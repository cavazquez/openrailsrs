<div align="center">

# openrailsrs

**Simulador ferroviario en Rust y Bevy** — conducción desde cabina y exterior, escenarios originales y servicios con estaciones, pasajeros y tráfico; núcleo de simulación independiente de los gráficos.

[![CI](https://github.com/cavazquez/openrailsrs/actions/workflows/ci.yml/badge.svg)](https://github.com/cavazquez/openrailsrs/actions/workflows/ci.yml)
[![codecov](https://codecov.io/gh/cavazquez/openrailsrs/graph/badge.svg)](https://codecov.io/gh/cavazquez/openrailsrs)
[![License: GPL v3](https://img.shields.io/badge/License-GPLv3-blue.svg)](https://www.gnu.org/licenses/gpl-3.0)

</div>

## Qué es

Núcleo de simulación **sin gráficos** (Linux-first, Rust ≥1.97.1). CSV para series temporales; TOML para escenarios. Viewer 2D (`minifb`) y 3D (Bevy 0.20.1) en crates aparte. Referencia de paridad fijada en **Open Rails 1.6.1**; commit y hashes en [`oracles/openrails-reference.toml`](oracles/openrails-reference.toml).

Fases y prioridades: [`ROADMAP.md`](ROADMAP.md). Docs: [`docs/README.md`](docs/README.md).

El escenario incorpora descarte de instancias por cámara, oclusión conservadora
y carga progresiva de mipmaps. La biblioteca suma búsqueda Unicode, navegación
por teclado, orden por nombre/favoritos y recuperación de descargas. La
[guía de los veinte issues](docs/NEXT_TWENTY_20261016.md) explica cómo probar
estas mejoras y el bloque de fuzzing de archivos externos.
Las [campañas prolongadas de fuzzing](docs/FUZZING.md) se ejecutan una por vez,
con corpus persistente, reanudación y casos de fallo reproducibles.

El inicio abre directamente **Crear partida**, con búsqueda y elección de ruta,
servicio y tren. **Avanzadas** reúne editores, filtros y diagnósticos. Las
formaciones disponibles y las que tienen impedimentos aparecen en listas
separadas, con sus motivos. [Cómo usar el menú](docs/VIEWER3D.md#crear-una-partida).

La cuarta entrega amplía los equipos por vehículo: motores, pantógrafos, puertas, cabinas, alimentación entre coches, propulsión dual, frenos y auxiliares de vapor. También incorpora recorridos de mercancías, circulación por interiores permitidos y mejoras de iluminación, protección bajo techos, niebla y vidrio mojado. La [guía de los treinta cambios](docs/PLAYER_30_4_MANUAL.md) explica cómo probarlos y distingue los perfiles originales verificados de los modelos propios.

La quinta entrega incorpora uniones flexibles y bogies compartidos, pasajeros visibles, espejos, pasos a nivel con tránsito original, nieve con espesor y huellas, encuentros, maniobras, patios y jornadas. La biblioteca permite instalar desde una URL original y elegir una carpeta de contenido escribible. La [guía manual de los cuarenta cambios](docs/MANUAL_FIFTH40.md) indica qué abrir, qué hacer y qué observar en cada caso; las [mediciones de rendimiento](docs/PERFORMANCE_FIFTH40.md) separan carga, conducción, memoria y audio. El [seguimiento del lote](docs/PLAN_40_5.md) distingue implementación de aceptación pendiente.

Las capturas públicas y los modelos de práctica usan material propio. Los gráficos del Pullman se instalan desde el catálogo del autor. Ver [origen de las imágenes y pruebas locales](docs/RECURSOS_VISUALES.md).

La [web del proyecto](https://cavazquez.github.io/openrailsrs/) presenta el recorrido,
capturas reales, la experiencia, instalación y estado de compatibilidad. Su fuente
está en [`website/`](website/README.md), con layout y contenido separados y páginas de experiencia, contenido, instalación y compatibilidad.

## CI local

```bash
./check.sh   # fmt → clippy → tests → build
```

GitHub Actions: mismo `check.sh` + cobertura Codecov + visual smoke (xvfb/lavapipe).

## Inicio rápido

[Guía de la versión en desarrollo](docs/ALPHA12.md) con práctica rápida, ayuda de cabina, diagnóstico gráfico y mediciones de agua y memoria.

La alpha Linux amd64 está en [Snap Store](https://snapcraft.io/openrailsrs), canal
**edge**. Instalá el juego y abrí **Biblioteca** para descargar las rutas originales:

```bash
sudo snap install openrailsrs --edge
openrailsrs
```

Para trabajar desde las fuentes:

```bash
cargo build
cargo test
cargo run -p openrailsrs-cli -- sim examples/smoke/scenario.toml
```

```bash
# Servicio completo: seis estaciones Northolt Park → Gerrards Cross (15,32 km).
# Necesita el Content Chiltern instalado; CHILTERN_ROUTE permite cambiar su ubicación.
./scripts/run_chiltern_service.sh  # menú de inicio
./scripts/run_chiltern_service.sh --direct  # servicio predeterminado
./scripts/run_chiltern_service.sh --autodrive --cab

# La misma partida y conductor automático sin ventana.
target/debug/openrailsrs play-service examples/chiltern_extended/scenario.toml --out-dir tmp/service

# Verifica versión/hashes y compara física con las capturas OR congeladas.
python3 scripts/run_oracles.py
```

`1` cabina, `Alt+1` alterna 2D/3D, `2` exterior; `W/S` llevan el inversor un paso hacia adelante/atrás, pasando por **neutro**; `A/D` regulador, `;/'` freno, `Q` puertas, `P`/`Esc` pausa. `F5` información de conducción, `F4` monitor de vía. En cada estación: detenerse a ≤0,1 m/s dentro de ±10 m, abrir puertas, completar el embarque y cerrar puertas; el HUD separa pasajeros y horario. **F10 → General → Práctica rápida en estaciones** permite probar paradas en 5 s. Omitir una parada permite continuar con 1000 puntos de penalización; F10 permite activar la evaluación estricta. El frenado asistido ante tráfico es opcional y aparece en el HUD cuando interviene; el modo habitual deja regulador y freno al conductor, manteniendo el TCS original cuando está activo. El menú conserva también el servicio corto de tres estaciones. Detalles y límites de paridad: [`examples/chiltern_local/README.md`](examples/chiltern_local/README.md).

Pruebas de menús, guardado, monitor, libreta, formación, despachador, HUD, clima, sonido y ratón en cabina: [`docs/PLAYER_MANUAL_TESTS.md`](docs/PLAYER_MANUAL_TESTS.md). Cada sección indica qué hacer y qué observar en la partida.

El [lote de física, patios y multijugador](docs/TWENTY_ISSUES_20261015.md) reúne veinte issues y sus criterios de validación. Los ejercicios propios de [patios](docs/OPERATIONAL_YARDS.md) y [multijugador](docs/MULTIPLAYER_VIEWER.md) se eligen desde Nueva partida. Las guías distinguen implementación, pruebas ejecutadas y límites de compatibilidad.

La [validación física dirigida del 16 de octubre](docs/fixtures/compatibility/twenty-20261015/physical-final14/result.json) pasó Chiltern completo, cuatro ensayos cortos, Class 47, tres paradas jugables, LIRR y el ciclo nativo acotado de vapor. LIRR12 registra **0,03602 m/s** de error RMS y **12,355 m** de error máximo de odómetro. Vapor10 completa sus **1.600 ticks** dentro de los límites anteriores. El [check completo del lote](docs/fixtures/compatibility/twenty-20261015/final-check/result.json) también pasó: **2.346 pruebas Rust**, cero fallos, contratos Python, oráculos y servicio completo.

Guías: [`docs/CHILTERN.md`](docs/CHILTERN.md) · [`docs/VIEWER3D_TESTING.md`](docs/VIEWER3D_TESTING.md) · [`docs/BEVY.md`](docs/BEVY.md).

## Funciones implementadas

El lote de [treinta mejoras de octubre](docs/PLAN_30.md) amplía luces originales y marcadores de cola, arena visible, movimiento de cabina, modos de limpiaparabrisas, iluminación por sector, luna, temperatura y pronóstico. Incorpora mezcla SMS continua entre cámaras, cinco grupos de volumen, diagnósticos físicos/sonoros, perfiles de dificultad e historial con buscador. La guía indica cómo probar cada cambio a mano y qué recursos necesita.

El [segundo lote de treinta mejoras](docs/PLAN_30_2.md) incorpora tutoriales con repetición, prácticas en estaciones, exploración libre, desafíos meteorológicos, informe de conducción y asesor de frenado. Añade equipos de cabina y carteles compatibles, ajustes por versión de vehículo, sombras de contacto, agua animada y una biblioteca con cola, comparación de ediciones, recuperación, respaldos y reportes revisables. Cada punto tiene instrucciones de prueba y límites concretos.

El [tercer lote](docs/PLAN_30_3.md) añade campañas por jornadas, conexiones y obras temporales, decisiones ante demoras, tutorial de vapor y retroceso de práctica. Desde el menú se pueden crear formaciones y servicios propios, comprobar gálibo declarado, vincular instalaciones originales y exportar partidas portátiles. Incorpora clima por sectores y aguanieve, luces de coches y ventanas de edificios compatibles, acústica contextual, anuncios autorizados, LOD proyectado, calidad adaptativa, geometría compartida y mandos analógicos. Incluye grabación/reproducción de incidencias Rust, contratos de rendimiento y un ejemplo de API de vehículos. La [guía manual de los treinta cambios](docs/PLAYER_30_3_MANUAL.md) indica qué elegir, qué observar y qué recursos se necesitan; el seguimiento distingue implementación de aceptación pendiente.

Para probar la quinta entrega, consultá las guías de [operaciones](docs/TRAIN_OPERATIONS_FIFTH40.md), [tren y escenario](docs/PLAN_40_5_VISUAL_QA.md) y [contenido](docs/OFFICIAL_CONTENT.md). Los [ensayos y sus límites](docs/PERFORMANCE_FIFTH40.md) distinguen recursos disponibles, sistemas contrastados y resultados medidos.

### Partida, contenido y controles

- Inicio con **Nueva partida, Continuar, Biblioteca y Ajustes**. Nueva partida se organiza en **País → Ruta y servicio → Tren → Hora y clima**, con resumen y **Jugar** siempre visibles. El detalle de recursos, los recorridos alternativos y las opciones de hora/clima del lugar se abren por separado. Ajustes tiene pestañas y guardado visible; las auditorías de formaciones se hacen en segundo plano. [Cómo probar cada pantalla](docs/PLAYER_MANUAL_TESTS.md#40-inicio-con-cuatro-opciones-y-nueva-partida-en-cuatro-pasos).
- **Nueva partida empieza por el país**, con elecciones directas, Todos los países y Sin dato de país. Después se eligen ruta y servicio, tren, hora y clima. Las listas tienen buscador y filtros por trocha, tracción, recursos y favoritos; el país del tren se puede filtrar por separado. Las formaciones de los paquetes instalados y los ejemplos se ofrecen en todos los mapas, conservando los recursos de su propio paquete. Recursos faltantes aparecen en gris **y siguen siendo seleccionables**; trocha y alimentación tienen avisos independientes. La preview 3D muestra la formación completa, permite girar, acercarse y enfocar cada vehículo. La ruta alterna su imagen original con un mapa del servicio: paradas, distancia, pendientes y alimentación por sector. [Prueba manual](docs/PLAYER_MANUAL_TESTS.md) · [Pruebas de diez rutas](docs/fixtures/compatibility/community-routes-2026-10-11/README.md).
- **Contenido oficial** desde el menú: descarga, progreso, cancelación y auditoría de actividades. **Chiltern v4** se instala desde el repositorio original de DocMartin, conservando las copias anteriores y el piloto local; los enlaces antiguos del autor ya redirigen a v4. Actualizaciones del autor junto a copias anteriores, identificadas por fecha y commit/hash; recursos fuera de Git en datos del usuario, con almacenamiento persistente para Snap. Instalador y catálogo embebidos, sin necesitar el checkout; requiere Python 3. Biblioteca con **Abrir carpeta** y **Copiar diagnóstico** de referencias y destinos absolutos. Búsqueda y actualización solo en el repositorio original identificado del catálogo. [Catálogo web de rutas y autores](https://cavazquez.github.io/openrailsrs/contenido.html) · [Uso, licencias y límites](docs/OFFICIAL_CONTENT.md).
- **Actividades originales comprobadas**: Chiltern v4, inversiones de LIRR y lectura heredada de Zig Zag; final del PAT sin inventar una parada terminal. Los límites de velocidad conservan el sentido de los carteles de OR: Brooklyn–Hempstead llega con 11,2 s de retraso y su formación original. Los horarios nativos admiten reutilización/inversión y división/unión de una sección propia estática. Se documentan las maniobras y eventos ACT todavía fuera de alcance. [Guía de prueba](docs/NATIVE_CONTENT_UPDATE.md).
- **Vehículos con `Include` nativo**: expande `.inc` anidados antes de leer física, cabinas, luces y efectos, con límites y confinamiento al paquete. Demo Model 1 permite la formación original de siete vehículos, cabina 3D y servicio nativo de Edimburgo a Linlithgow con sus tres paradas; la auditoría acepta una cabina válida y avisa si la alternativa falta.
- Las actividades nativas siguen el orden original del PAT y sus cambios de vía. La ubicación inicial y el destino usan la geometría de las vías curvas; el punto inicial de la cola de Open Rails se convierte a la cabeza del tren usando la longitud de la formación elegida. Los escenarios TOML ya preparados conservan sus posiciones.
- **Itinerarios originales con inversiones y esperas**: conservan vehículos, combustible, frenos, reloj y odómetro al cambiar de tramo; la cola debe despejar la aguja. Las secciones desacopladas conservan su vía y ocupación aun después de invertir. Un cambio que desplazaría físicamente el tren se rechaza con un diagnóstico.
- **Horarios `.timetable_or`** en el selector y mediante `import-timetable`: composición nativa con `$reverse`, servicios sucesores con `$forms`, espera de salida, división estática posterior y recogida de la misma sección. Las operaciones usan los controles físicos de F9, conservan estado al guardar y no trasladan coches entre vías. Comandos no admitidos, porciones ajenas y operaciones de pools se diagnostican; no se afirma compatibilidad completa con los horarios OR.
- Hora visual y clima actuales del lugar, opcionales e independientes: fecha/zona IANA y horario de verano de la ruta; Open-Meteo en segundo plano con caché y respaldo manual. Tormentas elegibles con rayos ramificados, destellos y truenos demorados por distancia; F10 permite elegir manual y desactivar destellos. [Guía y límites](docs/LIVE_ENVIRONMENT.md).
- Servicio Chiltern de **seis estaciones / 15,32 km**: Northolt Park → South Ruislip → West Ruislip → Denham → Denham Golf Course → Gerrards Cross. También está disponible el servicio corto de tres estaciones.
- Chiltern v4 permite el viaje **Banbury General → Bicester North → Princes Risborough → High Wycombe**, con la actividad RS_Football Special y la formación Birmingham Pullman. Se comprueba el recorrido completo y la carga de sectores; las tolerancias físicas del piloto no se extienden automáticamente a v4.
- El conductor automático aplica la precaución de la próxima señal normal, evitando mantener restricciones de señales ya superadas o situadas después de una verde. El horario propio de la extensión conserva el límite nativo de 15 mph y permite completar sus seis paradas a tiempo.
- Conducción manual y automática, embarque/desembarque, puertas, horario, puntuación y resumen final. Pasajeros y espera de horario tienen contadores separados; F10 permite práctica de cinco segundos sin espera de horario. Una salida anticipada con puertas cerradas se registra y permite continuar.
- Pausa, guardado/carga del jugador y tráfico, libreta F7, formación F9, mapa/despachador M, ajustes F10 y controles con ratón en cabina.
- Operaciones F9: frenos de mano, mangueras y llaves de freno, batería, tracción y mando múltiple; desacoplar una sección posterior asegurada y volver a acoplarla sobre el mismo recorrido. Retroceso con el tren detenido y protección contra operaciones inválidas.
- Mapa M con red, itinerario, estaciones, jugador y tráfico; órdenes de señales, cambios libres y recálculo del recorrido. Las órdenes sobre vías ocupadas se rechazan.
- HUD de conducción F5, monitor gráfico de vía F4, ayuda F6 y diez páginas de HUD avanzado F8: formación, locomotora, potencia distribuida, alimentación, frenos, fuerzas, despachador, clima y diagnóstico, además de la vista general. El botón **km/h ↔ mph** de la barra inferior y la tecla **U** alternan las unidades de velocidad y límites durante la partida; F10 permite reasignar la tecla y guardar la preferencia. Los instrumentos originales conservan la escala indicada por su modelo.
- Ajustes persistentes de distancia, campo visual, escala de interfaz, unidades, sombras, niebla, volumen, puesto de conducción y controles. Las asignaciones rechazan conflictos; Q opera puertas sin mover la cámara. Texto con tildes y caracteres españoles.

### Cabina, escenario y clima

- Cabinas originales **2D y 3D**, vistas de pasajero y cámaras exteriores. Instrumentos CVF, palancas, iluminación nocturna, **luz interior con I** y perfiles de asiento/barrido por cabina. El manómetro de cilindro lee el vehículo principal.
- Indicadores CVF 2D de barra, líquido y puntero, con `Area`, sentido y rango originales; fuego y carbón de la cabina de vapor. Iluminación 2D/3D con las texturas `NIGHT`/`CABLIGHT` del autor y respaldo diurno; la cabina 3D prepara sus variantes en segundo plano, libera sus píxeles de RAM después de subirlos a la GPU y reutiliza los recursos al cambiar la luz. Las referencias a cabinas compartidas resuelven también diferencias de mayúsculas en sus carpetas.
- Relojes OR y relojes antiguos de Chiltern sincronizados con la hora de la partida. Abastecedores de agua, carbón y diésel operados desde **B**: requieren una toma compatible al alcance, respetan depósito, caudal y reservas, y se detienen en pausa. Las grúas regresan al reposo al cancelar o terminar.
- Preparación de cabina en segundo plano, texturas únicas por archivo y reutilización de mallas e instrumentos al volver de la cámara exterior. La carga espera también al interior de la locomotora.
- Terreno, vías, edificios, árboles, cercos, carreteras, vehículos y señales de los recursos MSTS/Open Rails. Streaming de sectores durante el viaje, origen flotante, agrupación de objetos en GPU y cambios de detalle con transición para geometría rígida.
- La publicación de objetos está repartida por cuadro también para instancias GPU y partes animadas, con medición de tirones y memoria durante el viaje.
- Paquetes independientes como **Demo Model 1** resuelven su propia carpeta `global/`, aunque el nombre del paquete difiera del de la ruta. Los buffers de alturas y huecos del terreno admiten los nombres Windows con mayúsculas distintas, también en la carga asíncrona de Bevy, conservando los archivos originales.
- Cámara exterior con altura mínima sobre el terreno; ruedas, bogies y señales semafóricas animados con la sesión. Cielo y efectos excluidos de las sombras; edificios y vegetación conservan las transparencias de los materiales originales. La carga de terreno se coordina con el origen flotante para mantenerlo alineado con la vía.
- Sol según ubicación/hora/estación y entorno original, faros sobre la vía, cielo nocturno con estrellas en tiempo despejado, nubes y niebla atmosférica y de suelo.
- **Lluvia y nieve seleccionables**: intensidad leve, moderada o intensa desde **Nueva partida → Hora y clima** y **F10 → Hora y clima**, con precipitación exterior, gotas/copos sobre el vidrio y barrido del limpiaparabrisas. El tablero y el HUD conservan su legibilidad. También hay nieve acumulada sin precipitación. **Los edificios conservan sus materiales y texturas**; la cobertura irregular se limita a superficies superiores, sin blanquear fachadas ni cristales. El mojado por lluvia alcanza terreno, materiales originales opacos, PBR e instancias GPU.
- Copos irregulares con tamaños, rotación, viento y caída variados; campo estable en el mundo, máscara conservadora bajo techos y cobertura irregular sobre superficies superiores. Nubes con ruido 3D sin bandas de proyección. Lluvia y nieve con **Hanabi 0.20.0** en GPU, con cálculo **GPU/CPU/Mixto/Auto** con adaptación por tiempo de cuadro y presión de VRAM.
- **Perfiles de clima** con estado compartido: llovizna, lluvia sostenida/intensa, nieve leve/moderada/intensa/posterior y tormenta con aproximación, actividad y despeje. Viento, cielo, niebla, sonido y partículas responden a la misma intensidad, con semilla reproducible y transiciones suaves. Calidad y presupuesto combinado CPU/GPU en F10. [Guía y pruebas](docs/WEATHER_RENDERER_QA.md).
- **Clima aleatorio durante el viaje**, además del fijo y el actual del lugar. Alterna condiciones secas y húmedas con transiciones graduales, ritmos de 1/4/10 minutos de simulación y una secuencia seleccionable. Puede nevar en invierno o si se inicia con nieve. La pausa congela la evolución; guardar/continuar conserva el pronóstico y su fase. El clima efectivo también modifica la adherencia. [Prueba manual](docs/PLAYER_MANUAL_TESTS.md#51-intensidad-de-lluvia-y-nieve-y-clima-aleatorio).
- **Escenografía mejorada opcional**: pasto instanciado por sectores, exclusiones según textura/geometría originales, LOD gradual, variación del terreno y respuesta al viento, lluvia y nieve. Auténtica sigue siendo el perfil predeterminado. Baja/Media/Alta limita la vegetación a 2.048/8.192/16.384 matas y acompaña el streaming.
- **Niebla cercana y faros**: visibilidad de 120 m, dispersión de los haces en el volumen local y modo automático en GPU. Distancia, 32 o 64 pasos seleccionables en F10.
- **Suspensión visual ajustable**: carrocería y cabina reaccionan a aceleración, frenada y curvas; ruedas y bogies mantienen su pose sobre la vía. Suave por defecto, con opción de apagarla.
- Renderizador seleccionable al iniciar: GPU, automático o software CPU. Telemetría separada de RSS, VRAM del proceso, GTT y memoria global; percentiles de partida separados de la carga inicial. [Uso, mediciones y límites](docs/WEATHER_EXECUTION.md).
- Preparador de pilotos nativos de tres estaciones desde PAT/TDB/CON y SIGSCR originales, formación auditada, tráfico opcional y procedencia. El menú conserva el escenario y material rodante propios de cada ruta. [Belgrano CC: preparación y límites de recursos](docs/NATIVE_ROUTE_PILOT.md).
- Menú con descubrimiento de escenarios completos en todo `examples/`, también en subdirectorios y variantes de ensayo. Reportes, overlays, campañas y horarios se operan con sus herramientas propias. Los ejemplos Mitre utilizan el recorrido importado; necesitan los modelos del CAF 6000 para jugar en 3D y no incluyen el paisaje MSTS argentino original. El menú informa las formaciones incompletas.
- **Texturas ACE/DDS/KTX2 y caché persistente**: se conservan los bloques DXT1/3/5 originales, mipmaps, sRGB y transparencia, con alternativa RGBA para dispositivos sin BC. KTX2 nativo y derivados sin pérdida de ACE/DDS, comprimidos con Zstd en datos del usuario; se invalidan al cambiar el original y se reconstruyen si se dañan. Conversores `textures-dds` y `textures-ktx2`, sin reemplazar recursos del autor. [Uso y límites](docs/GPU_TEXTURES.md).
- Escape diésel y vapor desde emisores ENG originales: heredan el movimiento de cada coche y después se desvían con el mismo viento que la lluvia y la nieve. **Hanabi 0.20.0** calcula las estelas en GPU; **F10 → Imagen y cabina → Humo y vapor** permite Auto, GPU, CPU o Mixto durante la partida. Bordes irregulares, turbulencia, pulsos de vapor ligados a las ruedas y límites opacos para techos y vehículos. Presupuesto compartido de hasta 512 partículas, sin sombras, con pausa y tiempo acelerado coherentes; alternativa CPU sin cómputo GPU utilizable. [Cómo comparar los modos](docs/PLAYER_MANUAL_TESTS.md#46-humo-y-vapor-con-hanabi-gpu-cpu-y-mixto).
- Sonido original SMS/WAV por vehículo: RPM y frenos propios, disparadores y atenuación por distancia de OR 1.6.1, referencias `Include`, interiores por coche y paso de sonido exterior declarado por el autor. Oráculo capturado de las DLL originales y comprobador WAV con lista de recursos ausentes. [Pruebas y límites](docs/NATIVE_AUDIO.md).

### Simulación y señales

- **Porciones y actividades originales**: varias secciones desacopladas con identidad, frenos, ocupación y guardado; recogida por ambos extremos y transferencias de porciones entre servicios. Eventos ACT, formaciones estáticas, códigos operativos PAT y carga finita se detallan en las guías de [porciones](docs/PORTIONS_AND_SERVICE_TRANSFERS.md) y [actividades](docs/NATIVE_ACTIVITY_OPERATIONS.md).
- **Rodadura por coche**: regiones WORLD/TDB, catálogo `ttype.dat` y SMS/WAV originales; las transiciones siguen a cada coche en ambos sentidos y después de reagruparlo. Cien sondas nativas y una conducción de siete coches contrastan la selección. [Sonidos de vía](docs/TRACK_SOUND_REGIONS.md).
- **Bogies y ejes**: orientación visual separada de fuerzas laterales, peralte, apoyo compartido y límites por modelo. Cuarenta y ocho casos de DLL originales y pruebas propias de suspensión, conducción y guardado. [Mecánica y alcance](docs/BOGIE_DYNAMICS.md).
- **Señales enlazadas**: unión y vector originales de cada cabezal, estados de bloqueo libre/ocupado/obstruido y permiso del grupo físico. [28 casos nativos y auditoría de 8.995 enlaces](docs/OPERATIONAL_SIGNALS.md).
- **Comparación visual de las seis estaciones**: doce vistas de cabina/exterior con cámara y sol equivalentes a OR 1.6.1, corrección de cascadas de sombras y prueba de cámara con física pausada. Se conservan las mejoras de iluminación de Bevy. [Capturas y procedimiento](docs/STATION_VISUAL_COMPARISON.md).

Las [diez pruebas manuales del lote](docs/TEN_OPERATIONS_MANUAL.md) indican qué elegir y qué observar. El tutorial 6 de Zig Zag sigue pendiente por un Include de frenos ausente en la distribución original; el diagnóstico conserva el nombre exacto del archivo.

- **Operación del tren**: freno independiente neumático, emergencia con rearme, depósito/compresor, cargas de pasajeros y auxiliares con efecto en potencia/energía, temperatura diésel con protección optativa y diagnóstico visible. Vapor comparte fase de ruedas, bielas, emboladas y escape. Enganches y suspensión conservan el apoyo de ruedas/bogies y las secciones estacionadas. Audio exterior con balance/Doppler, respetando interiores y SMS del autor. Tres ejemplos nuevos elegibles: consumo eléctrico, protección térmica y patio guiado con cinco objetivos. [Qué cambió y cómo probar los diez objetivos](docs/TRAIN_OPERATION_UPDATE.md).

- Dos servicios de tráfico vivo con paradas, reloj compartido, ocupación de la formación completa y restauración de partidas.
- [Patios operativos](docs/OPERATIONAL_YARDS.md): encuentros y porciones móviles, reservas de material en depósitos, rodeo AI, mesas giratorias, plataformas de transferencia y clasificación por gravedad. F9 reúne las órdenes de los ejercicios propios; los vehículos conservan sus identidades, frenos, consumibles y posición física.
- [Multijugador del visor](docs/MULTIPLAYER_VIEWER.md): conductores, despachador, fogonero y espectadores en una sala TCP con autoridad del servidor, reconexión y guardado compartido. Se abre desde el menú o F10; requiere el mismo contenido y no equivale al protocolo de red de Open Rails.
- [Equipos físicos declarados](docs/PHYSICS_SEVEN_SYSTEMS.md): convertidor hidráulico con pérdidas y temperatura, cremallera, contacto vertical sobre irregularidades y consecuencias opcionales de descarrilamiento. B muestra controles y diagnóstico; son extensiones propias con alcance explícito.
- [Ciclo de vapor OR 1.6.1 en Rust](docs/NATIVE_STEAM161.md): perfil opcional para una locomotora tanque de carbón, simple y manual, con tablas originales, inyectores y vacío. Las capturas caliente/fría y una conducción de 80 segundos se comparan con las DLL fijadas; el alcance y las tolerancias están documentados. Las calderas independientes y el receptor compound propios conservan sus perfiles separados.
- Los servicios nativos incorporan **SIGSCR y dirección TDB originales**, incluidos los programas de MidEast Coast, Portugal 79 y Coals to Newcastle. Admite selectores MR/LR, grupos físicos de cabezas, máscaras de aspectos básicos, señal de aguja y autorización restringida de maniobra; conserva los ocho aspectos nativos y la protección por ocupación/reserva. 419 casos de funciones y 256 máscaras se contrastan con las DLL fijadas de OR 1.6.1. Los programas se compilan una vez y comparten una caché acotada. F8 muestra esperas, bloqueos y cambios de itinerario; guardar conserva las concesiones. [Alcance y pruebas](docs/NATIVE_CONTENT_UPDATE.md).
- Tracción, resistencia Davis, pendientes y límites por posición/sentido; un aumento de velocidad espera a que pase la cola. Frenos por vehículo, parámetros originales EP/aire, diésel, vapor básico y dinámica opcional de acopladores.
- [Freno independiente de vacío, cajas diésel y topes](docs/ROLLING_STOCK_DYNAMICS.md): controles desde el HUD, curvas y límites por vehículo, guardado del embrague y del historial de acopladores, referencias de Open Rails 1.6.1 y ejercicios para probar cada sistema.
- Adherencia de la vía según la **intensidad efectiva** de lluvia, niebla densa y nieve, compartida por el jugador y el tráfico. La vía se moja y recupera agarre gradualmente al despejar; la intensidad alcanza tanto la tracción como el límite de frenado. Patinaje físico visible en las ruedas y el HUD; **X** activa el arenado y **B** muestra la arena restante, velocidad de ruedas y esfuerzo transmitido. Los depósitos son finitos por vehículo y se conservan al guardar o desacoplar. [Prueba de conducción](docs/PLAYER_MANUAL_TESTS.md#52-viaje-completo-con-clima-cambiante).
- Pantalla ETCS/DMI y `BasicEtcsTcs` en Rust, con estado, planificación y controles. Host C# opcional en proceso .NET separado, API OR 1.6.1 acotado, ocho aspectos y hasta 32 señales/postes por delante, máxima del tren, ACK/menú y freno conectado a la sesión; errores y timeouts provocan intervención. **Save/Restore** para scripts que implementan ambos hooks, identidad SHA-256 y restauración preparada antes de modificar la partida. [Contrato, límites y prueba Linux](docs/TCS_CSHARP_HOST.md).
- Auditoría de formaciones por vehículo: recursos gráficos y SMS/WAV, subsistemas/scripts declarados, avisos de compatibilidad en menú, trocha y déficit de peralte. Diagnóstico de confort en curvas nativas en F8 → Locomotora, con diez casos de la fórmula original C# de OR 1.6.1 congelados y probados en Rust. [Alcance y comprobaciones](docs/SIGNALS_AND_CONTENT_SCOPE.md).
- **Peralte automático** en curvas compatibles: estándares de ruta y transiciones del algoritmo fijado de OR 1.6.1; perfil compartido por mallas originales de vía, tren y cámara. Conserva UV y peralte escrito; excluye agujas, vías múltiples y tablas antiguas sin validar. F10 permite desactivarlo para la próxima partida. Diez perfiles del código C# original forman un segundo oráculo independiente.
- **Frenos y alimentación en Rust**: vacío en Class 121, Hall/King y ténderes, EP antiguo en 1960/R Stock y ajustes OpenRails por vehículo. Principal, auxiliar, batería, cabina y pasajeros con retardos, controles y guardado; las luces y el limpiaparabrisas responden a la alimentación real. 1007 puntos/estados nuevos contrastados con DLL originales 1.6.1, además de las regresiones Pullman/Class 47. [Alcance y oráculos](docs/NATIVE_BRAKES_POWER.md).
- **Class 47 + seis Mk2 de Demo Model 1**: lectura de parámetros `Include` originales, mínimo de 450 RPM para alimentación, freno de servicio neumático con carrera de pistón y deslizamiento de ruedas. Cabina y manómetros contrastados con OR 1.6.1; segundo oráculo físico fijo de 250 s. El depósito/compresor y el independiente neumático tienen un circuito acotado; las válvulas avanzadas de emergencia y otros sistemas requieren validación adicional.
- **Amperímetros CVF**: corriente calculada desde esfuerzo motor y velocidad de los ejes; `AMMETER`, `AMMETER_ABS` y `LOAD_METER` conservan rango y transformaciones originales. 48 casos independientes de las DLL de OR validan la conversión. El mando utiliza la primera locomotora aunque haya un vagón delante; patinaje y frenado se distinguen del esfuerzo transmitido a la vía.
- Validación de consistencias, importación MSTS, escenarios TOML, simulación sin ventana, CSV/JSON, comparación de trazas y oráculos fijados en Open Rails 1.6.1.
- Presupuesto flexible de subida a GPU de **8 MiB por cuadro**, con reintento de las mallas preparadas tarde; trabajo progresivo del escenario y telemetría de RAM/P50/P95/P99. La pantalla de carga espera recursos y shaders de GPU; el reloj de la partida empieza después.
- Siete vistas visuales fijas, máscaras sobre píxeles de cabina/formación, comparación con capturas OR 1.6.1 y pruebas de fallos reales del renderer. [Goldens y comando de validación](docs/fixtures/visual/player_goldens/README.md).

### Alcance y pruebas

La compatibilidad se valida por función y contenido: **no se afirma paridad completa con Open Rails**. SIGSCR cubre las funciones contrastadas con sus DLL; enlaces particulares y actores de maniobra requieren validación por actividad. Las inversiones y operaciones de horarios admitidas se detallan en [la guía de contenido nativo](docs/NATIVE_CONTENT_UPDATE.md); los eventos ACT, pools y coordinación completa entre formaciones distintas siguen acotados. El peralte generado usa la velocidad de diseño de la ruta; falta validar límites locales por categoría y tablas antiguas. El API C# sigue siendo opcional y acotado. Vapor y frenos tienen subsistemas parciales; la paridad física se certifica por ensayo. Completar un recorrido nuevo no certifica sus tiempos ni todos sus sistemas. La nieve reduce el agarre mediante un perfil de juego; la temperatura ambiente ya participa en refrigeración diésel y condensación, pero todavía no hay deshielo ni formación de hielo.

La tracción eléctrica requiere tensión y un captador compatible: catenaria, tercer o cuarto riel. Bajar el pantógrafo, abrir el disyuntor o entrar en un sector sin tensión corta el esfuerzo; el tren sigue por inercia. Con un modelo animado compatible y altura de catenaria válida, el captador ajusta su recorrido original al hilo; puede haber un arco breve al perder o recuperar contacto bajo carga. `O` acciona el pantógrafo y `J` el disyuntor; F8 muestra cada coche motor. Los ejemplos `electric_supply` permiten comprobarlo en un recorrido corto.

Los diésel tienen arranque y parada con RPM, depósitos finitos y consumo también en ralentí. `K` acciona el primer motor; `B` permite controlar cada motor. En vapor, `B` abre el fogonero automático o manual: corte, pala, tiro, dos inyectores, soplador y purgas. El ténder, la caldera y el fuego conservan reservas distintas; agotar agua o carbón tiene consecuencias. Los instrumentos, humo y eventos SMS siguen esos estados. `examples/traction_operation` contiene recorridos de 1 km y pruebas de agotamiento en segundos, disponibles desde el menú. [Cómo probarlos](docs/PLAYER_MANUAL_TESTS.md#38-vapor-y-diésel-reservas-arranque-y-fogonero). El modelo termodinámico por caldera y el receptor compound se activan mediante perfiles declarados; no certifican paridad del ciclo completo de OR. La cremallera incorpora engrane y frenado propios en los tramos compatibles de los ejercicios `physics_lab`; es una extensión Rust. [Estado de diésel, vapor y electricidad](docs/TRACTION_SUPPORT.md).

La prueba de pulido del 5 de octubre completa Chiltern con formación original,
dos servicios de tráfico y seis paradas a horario. En RX 7600/Vulkan,
1280×720 y radio 450 m, la preparación asíncrona de cabina reduce el peor
cuadro inicial de **4,37 a 1,48 s**. En partida quedan **dos cuadros mayores a
100 ms**, máximo **122,52 ms**, P50/P95/P99 **25/25/51 ms**, pico RAM **2089 MiB**
y VRAM **1644 MiB**. Las doce cámaras de las seis estaciones pasan sus límites;
esto no certifica iluminación idéntica por píxel.

El banco del 11 de octubre completa las mismas seis estaciones con despejado,
lluvia intensa y nieve intensa, ocho coches y partículas Hanabi. En RX 7600,
1280×720, radio 2 km y reloj ×16, la conducción registra P95 **25–26 ms**,
P99 **55–57 ms**, entre **dos y cuatro cuadros mayores a 100 ms** y un máximo
de **269 ms**. El pico RSS es **2.491 MiB** y el de VRAM **2.794 MiB**, medidos
por separado. Es una prueba de estrés acelerado, no FPS de conducción normal.
[Resultados, hashes y alcance](docs/fixtures/compatibility/community-routes-2026-10-11/README.md).

El [oráculo físico Pullman actualizado](docs/fixtures/compatibility/twenty-20261015/physical-final14/chiltern-service/report.json)
registra RMS **0,01379 m/s**, pico **0,04307 m/s** y odómetro máximo **5,803 m**,
con los **750,1 s** completos de la referencia. El [ensayo Class 47 de 250 s](docs/fixtures/compatibility/twenty-20261015/physical-final14/class47/report.json)
obtiene **0,13408 m/s / 0,50507 m/s / 17,911 m**. Ambos pasan los límites previos
**0,75 m/s / 2 m/s / 45 m**, con referencias y controles intactos. Estas
comparaciones físicas y los viajes gráficos completos tienen alcances distintos.

Pruebas manuales y resultados verificables: [PLAYER_MANUAL_TESTS.md](docs/PLAYER_MANUAL_TESTS.md), [PLAYER_POLISH_QA.md](docs/PLAYER_POLISH_QA.md) y [OR_PARITY.md](docs/OR_PARITY.md). Las capturas nativas y sus poses están en [las referencias de estaciones](docs/fixtures/visual/or_reference/chiltern_station_views/README.md). No se ajustan tolerancias para hacer pasar diferencias conocidas.

Para probar nieve, elegí **Origen del clima → Elegido por el jugador** y **Clima manual / respaldo → Nieve** en el menú, o iniciá directamente:

```bash
OPENRAILSRS_WEATHER=snow ./scripts/run_chiltern_service.sh --direct
```

Desde el menú también podés elegir noche, lluvia, niebla, nublado o tormenta, y optar por hora y/o clima actuales del lugar. F10 permite cambiar su origen y elegir clima durante la partida; el reloj del servicio sigue independiente. **V** recorre Apagado, Intermitente, Lento y Rápido en el limpiaparabrisas; las teclas de faros, luces y demás acciones se consultan en **F6** y se reasignan en **F10**.

## CLI

El [paquete Linux y la receta Snap](docs/DISTRIBUTION.md) incluyen los binarios,
shaders y ejemplos necesarios para ejecutar desde otra carpeta. El contenido
original se instala por separado y queda en los datos del usuario; no se
incorpora al paquete ni al repositorio. El paquete agrega `Jugar.sh --check`,
`Jugar.sh`, `LEEME.txt` y metadatos/hashes de compilación. No requiere Rust ni
Cargo para jugar. El portátil probado en esta tanda usa binarios construidos en
**core24** y requiere **glibc 2.39**. Las pruebas portátiles anteriores, compiladas
en el host, requieren 2.43; consultá `required_glibc` en el `BUILD.json` de cada
paquete. El Snap aporta su propia base core24 y sus bibliotecas gráficas.

```bash
cargo install --path crates/openrailsrs-cli   # binario `openrailsrs`

openrailsrs inspect path/file.eng
openrailsrs sim examples/smoke/scenario.toml
openrailsrs play-headless examples/smoke/scenario.toml
openrailsrs compare run1.csv run2.csv --max-velocity-rms 0.5
openrailsrs audit-vehicle examples/chiltern/trains/RF_Blue_Pullman/RF_WP_DMBSA.eng
```

También hay importación de rutas MSTS y OSM, inspección de formatos, exportación GeoJSON, replay 2D/3D, despachador sin ventana, horarios con varios trenes y campañas con progreso guardado. Consultá `graph`, `export-geojson`, `replay --watch`, `cab`, `dispatch`, `timetable`, `campaign`, `import-msts`, `import-osm`, `compare-or` y `oracle-suite` mediante `openrailsrs --help`.

## Crates (resumen)

| Crate | Rol |
|-------|-----|
| `formats` / `scenarios` / `route` / `track` / `train` | Datos MSTS + grafo + consists |
| `sim` / `game` / `validate` / `export` / `cli` | Headless + CLI |
| `viewer` | Replay 2D |
| `or-shader` / `bevy-scenery` / `viewer3d` / `render3d` | Capa 3D Bevy — [`docs/BEVY.md`](docs/BEVY.md) |

## Notas de paridad visual (OR)

Bugs reales ya cubiertos por tests en `check.sh` (no “arreglar” a ojo):

- Terreno: patches 16×16 / 17×17; diagonal OR; UV `W/B/C/H`; no sumar `CenterX/Z` encima del placement local.
- Shapes: `prim_state_idx` intercalado con trilists; alpha por ShaderName/`AlphaTestMode`/ACE (no solo nombre “glass”).
- Tren live: no forzar LOD lejano cerca de cámara; forests: `TreeSize` del WORLD.

Física vs OR: [`docs/OR_PARITY.md`](docs/OR_PARITY.md). Trazas: [`docs/OR_TRACE_COMPARISON.md`](docs/OR_TRACE_COMPARISON.md).

Herramientas opcionales del visor: `dev-tools` (FPS, gráfico, renderer, picking y exportación), `dev-inspector` (primitivas/materiales de sólo lectura) y `experimental-framepace` (Off/30/60/sin límite, apagado por defecto). No se agregan al núcleo headless ni al build normal del Snap. [Comandos, alcances y evidencia](docs/WEATHER_RENDERER_QA.md).

## Licencia

GPL-3.0 — ver `LICENSE`.
