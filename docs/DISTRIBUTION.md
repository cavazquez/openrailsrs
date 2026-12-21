# Binario Linux trasladable y Snap

Los recursos originales se instalan por separado. Los paquetes incluyen tres
binarios, shaders, recursos versionados y ejemplos; excluyen descargas, datos del
jugador, salidas de simulación y credenciales. El manifiesto de recursos es una
lista explícita. El instalador y el catálogo de contenido están embebidos.

## Paquete Linux

```bash
CARGO_BUILD_JOBS=2 cargo build --locked --release -p openrailsrs-cli -p openrailsrs-viewer3d --bins
python3 scripts/package_linux.py --binaries target/release \
  --output tmp/dist/openrailsrs-linux --archive tmp/dist/openrailsrs-linux.tar.gz
```

Descomprimí el archivo completo y conservá `bin/` y `share/` junto a `Jugar.sh`.
En la carpeta extraída, incluso si su nombre contiene espacios:

```bash
./Jugar.sh --check  # dependencias, recursos y catálogo
./Jugar.sh          # menú, sin Rust ni Cargo
./Jugar.sh --cpu    # software Mesa/lavapipe
./Jugar.sh --gpu    # exigir una GPU compatible
```

`LEEME.txt` contiene los pasos y `BUILD.json` registra commit, estado de fuentes,
SHA-256 de binarios y `required_glibc`, obtenido de las versiones ELF con
`readelf` cuando está disponible. Desde cualquier carpeta también podés usar
la ruta absoluta de `bin/openrailsrs content --list`. Python 3 y las bibliotecas gráficas/audio del
sistema siguen siendo dependencias del paquete portátil. Un binario compilado
en una distribución reciente puede requerir su versión de glibc; para publicar
una descarga general, compilá en la distribución mínima soportada. La
construcción portátil del quinto lote usa los mismos binarios de core24 que
el Snap y requiere **glibc 2.39 o superior**, comprobado en ELF y en Ubuntu
24.04 de QA. Las construcciones históricas hechas en el host necesitan 2.43;
sus recibos conservan ese límite. El Snap incluye su base y bibliotecas.

En Ubuntu 24.04, el portátil necesita las bibliotecas de pantalla y Vulkan
del sistema. Esta prueba requirió instalar `libxi6`, `libxkbcommon-x11-0` y
`mesa-vulkan-drivers` en el entorno limpio. El resto ya estaba instalado:
`libx11-6`, `libxcursor1`, `libxrandr2`, `libwayland-client0`,
`libwayland-cursor0`, `libxkbcommon0`, `libvulkan1` y ALSA. El modo `--cpu`
también utiliza Vulkan/Mesa, mediante lavapipe. `Jugar.sh --check` comprueba
dependencias ELF y recursos; las bibliotecas que se abren dinámicamente y
el controlador se verifican al abrir la ventana. Los intentos fallidos del
sistema sin esas dependencias se conservan por separado de la prueba aprobada.

El visor resuelve los recursos junto al ejecutable. `OPENRAILSRS_RESOURCES`
permite indicar otra carpeta absoluta que contenga `assets/` y `examples/`.
Los datos del jugador conservan la ubicación XDG habitual, independientemente
del directorio de ejecución. `OPENRAILSRS_PLAYER_DIR` permite aislar una prueba.

## Snap y fuentes del mismo commit

El flujo manual [Build Snap and matching sources](../.github/workflows/snap.yml) parte de un commit limpio y entrega un Snap, el archivo de fuentes y un recibo con sus huellas SHA-256. No realiza una publicación en la tienda. El paquete se comprueba extrayendo su inventario de recursos y comparándolo con el usado por la [prueba de inicio](ALPHA12.md).

Para reproducirlo con Snapcraft y LXD, usá un directorio de salida nuevo en cada intento.

```bash
python3 scripts/release_snap.py tmp/entrega
(cd tmp/entrega/source && snapcraft pack --use-lxd)
python3 scripts/release_snap.py tmp/entrega --verify tmp/entrega/source/*.snap
```

El manifiesto dentro del archivo de fuentes registra los archivos del commit. El empaquetado verifica sus huellas antes de generar `BUILD.json`. La verificación final rechaza diferencias de commit, archivos alterados y recursos faltantes. Conservá juntos el Snap, `openrailsrs-source.tar.gz` y `receipt.json`.

## Snap de desarrollo

`snap/snapcraft.yaml` usa core24, amd64 y confinamiento estricto. Usa Python y
certificados TLS del paquete o de core24; incluye bibliotecas gráficas y mapas
XKB, y declara interfaces de red, audio, pantalla y GPU. El lanzador configura
los directorios de Vulkan y teclado y evita un `PYTHONHOME` incompatible con
el intérprete de la base.
Para un checkout con descargas/builds locales, prepará primero una copia limpia:

```bash
python3 scripts/package_snap.py --source-dir tmp/dist/snap-source
cd tmp/dist/snap-source
snapcraft pack --use-lxd
sudo snap install --dangerous openrailsrs_0.1.0-alpha.12_amd64.snap
openrailsrs.cli content --list
openrailsrs
```

Snapcraft necesita su entorno LXD configurado. `--refresh` actualiza las fuentes
de una copia preparada para reintentar la construcción. La herramienta filtra
archivos por Git y las adiciones explícitas de empaquetado; nunca copia `target/`,
`tmp/`, `.git` ni recursos descargados no versionados.

Las descargas, guardados, ajustes y caché se almacenan en
`$SNAP_USER_COMMON/openrailsrs`, conservado entre revisiones. `$SNAP` es de solo
lectura. Para contenido de un disco externo, conectá explícitamente
`sudo snap connect openrailsrs:removable-media`; la carpeta debe seguir siendo
accesible al usuario. La construcción local no publica en Snap Store: la subida
se hace con un comando separado.

## Audio dentro del Snap

La revisión 3 incluye el puente ALSA–PulseAudio, el descubrimiento del socket de la sesión y la ruta de carga de `libpulsecommon`. El paquete final abrió el dispositivo y reprodujo una voz de limpiaparabrisas hacia un sumidero silencioso de QA, bajo el perfil estricto y sin avisos. La prueba anterior también abrió el contenido original en cabina y exterior. Estas pruebas no sustituyen la escucha manual. [QA de audio](NATIVE_AUDIO.md#audio-dentro-del-snap).

## Alpha.12 y recursos visuales

La revisión 11 del canal `latest/edge` incluye Paseo de la Ribera y permite
hacer la práctica completa con el tren y la ruta incluidos. El menú en un
contenedor Ubuntu 24.04 con confinamiento estricto ofreció los mismos
53 servicios jugables que al comprobar los recursos del paquete extraído.
Se prepararon las 53 combinaciones de tren y servicio. El Snap firmado de
la tienda y el visor extraído completaron las tres paradas de la práctica eléctrica.

Las [fuentes de esta compilación](https://github.com/cavazquez/openrailsrs/releases/tag/v0.1.0-alpha.12) corresponden al commit
[`cf95054`](https://github.com/cavazquez/openrailsrs/commit/cf950549a2291097f17be8bcfa904746bc2e9c6e). El
[recibo](fixtures/compatibility/alpha12-20261221/release.json) registra la
descarga de la tienda y los hashes de ambos archivos. Consultá la
[guía de recursos visuales](RECURSOS_VISUALES.md) para la procedencia y
las pruebas opcionales con originales.

## Entrega alfa.11: escenarios con trenes disponibles

`0.1.0-alpha.11` muestra en Nueva partida sólo rutas y servicios que pueden
iniciarse con al menos una formación instalada. La revisión se hace en segundo
plano y comprueba paisaje, recursos del tren, alimentación, trocha, gálibo y
el inicio del servicio con su tráfico. Al elegir un servicio queda seleccionada
una formación que pasó esas comprobaciones. Los datos desconocidos de
infraestructura conservan sus advertencias; esta revisión no certifica toda
la ruta ni su física.

Los paquetes incompletos se conservan en Biblioteca. Importar contenido,
vincular una instalación original, guardar una formación o reauditar vuelve
a comprobar la disponibilidad. Así, una instalación limpia no ofrece como
partida una ruta que depende de cabinas o paisaje que no trae el Snap.

La corrección también unifica el criterio del catálogo, las listas de trenes
y el lanzamiento, y respeta los captadores eléctricos declarados por coche.
El [recibo de publicación y QA](fixtures/compatibility/snap-alpha11-playable-20261023/release.json)
registra el paquete probado y la revisión publicada en **latest/edge**.

```bash
sudo snap refresh openrailsrs --edge
```

## Entrega alfa.10: paquetes por URL

`0.1.0-alpha.10` agrega la importación por URL HTTPS de paquetes con sólo
`ROUTES`, sólo `TRAINS` o ambas carpetas. El manifiesto
`openrailsrs-package.json` declara autor, versión, licencia y dependencias;
un manifiesto externo permite verificar el SHA-256 del ZIP. La biblioteca
permite vincular instalaciones originales para resolver cabinas y sonidos
locales sin incorporarlos al paquete. [Guía y ejemplos](CONTENT_PACKAGES.md).

Se distribuye en **latest/edge**, para Linux amd64, con base core24 y
confinamiento estricto. El [recibo de publicación](fixtures/compatibility/snap-alpha10-url-20261018/release.json)
registra la revisión de la tienda, los hashes y las comprobaciones del paquete.
Para recompilar esta entrega, usá el archivo `openrailsrs_0.1.0-alpha.10_source.tar.gz`
adjunto a las [fuentes de alpha.10](https://github.com/cavazquez/openrailsrs/releases/tag/v0.1.0-alpha.10).

```bash
sudo snap install openrailsrs --edge
# Si ya está instalado:
sudo snap refresh openrailsrs --edge
```

## Entrega alfa.9

La entrega `0.1.0-alpha.9` está destinada a **latest/edge**, con base core24 y
confinamiento estricto. Incluye las correcciones de escenario y menú de las
alfas locales anteriores y las [mejoras de actividades nativas](ALPHA9_NATIVE_ACTIVITY.md).
Las rutas descargadas y las cabinas comerciales se mantienen fuera del paquete.
La revisión asignada por la tienda y el hash de la descarga se registran después
de subir y comprobar el archivo validado.

## Publicaciones anteriores

**0.1.0-alpha.5**, revisión **6**, se publicó en **latest/edge**. Incluyó las
entregas recientes de equipos independientes, alimentación, frenos, cabinas,
puertas, peralte, clima e iluminación. Los [treinta cambios más recientes](PLAYER_30_4_MANUAL.md)
incluyen ejemplos y pasos para probarlos desde el menú.

El Snap mide **164.024.320 bytes**; SHA-256
`90406cf3cb4fd160e8b4d3c6952f6eb956d15c1eeff7e3ede93a20bfe7e65f12`.
La descarga de la revisión 6 desde la tienda coincide byte por byte con el
paquete probado. Se verificaron 1.545 archivos de entrada y 301 recursos
distribuidos contra el commit `979d959`; pasaron 15 pruebas de empaquetado y
toda su CI. Los binarios usan glibc 2.39, provista por core24.

CLI, HTTPS, menú, ejemplos de motores y mercancías, equipos eléctricos, niebla,
lluvia/nieve intensas y conservación de datos comunes pasaron bajo Snap estricto
y usuario sin privilegios. Las ocho escenas usaron X11 virtual y Vulkan por
software; los mandos L y O se comprobaron con eventos de teclado. La auditoría
de archivos propios no encontró datos privados. Las rutas descargadas siguen
fuera del paquete. [Recibo y alcance de QA](fixtures/compatibility/snap-alpha5-revision6/README.md).

### Publicaciones anteriores

La revisión **5**, **0.1.0-alpha.4**, se publicó el **11 de octubre de 2026**.
Incluyó las [mejoras de contenido nativo](NATIVE_CONTENT_UPDATE.md):
actividades y PAT originales, inversiones, horarios con reutilización de la
formación y división/unión de una sección propia estática, funciones SIGSCR
contrastadas con OR, instrumentos, filtros, previews y mapas de servicio.
La revisión 5 sustituye a la 4 y corrige la dirección de los carteles de velocidad
y la geometría de vías procedurales detectadas durante la validación final.

El paquete mide **160.522.240 bytes** y su SHA-256 es
`4db105c16296a579674c754cbd2aec98364bf48de5a05ab52d4a61af2cd51c48`.
Se descargó la revisión 5 desde Snap Store: coincide byte por byte con el paquete
probado. Los **509 archivos** de fuentes e insumos de empaquetado coinciden con
el commit `7230f0e` y con la copia compilada en core24. Los binarios requieren
glibc 2.39, provista por la base. El paquete no contiene las rutas descargadas,
trazas locales ni datos personales examinados por la auditoría.

CLI, HTTPS, menú, geometría del patio, lluvia/nieve intensas y audio del
limpiaparabrisas pasaron con usuario sin privilegios y confinamiento estricto,
X11 virtual y Vulkan por software. El viaje completo con Hanabi/GPU física
se probó por separado con las mismas fuentes; esta prueba no certifica todos
los sonidos WAV originales ni un recorrido original completo dentro del Snap.
[Recibo, hashes y alcance de QA](fixtures/compatibility/community-routes-2026-10-11/release.json) ·
[Resultados y capturas](fixtures/compatibility/community-routes-2026-10-11/README.md).

La revisión **3**, publicada el **11 de octubre de 2026**, incorporó las
[diez mejoras de conducción y operación](TRAIN_OPERATION_UPDATE.md):
carga gradual de escenario, movimiento por coche, audio espacial, independiente
y emergencia, depósito/compresor, cargas eléctricas, vapor sincronizado,
temperatura diésel, tráfico curado y un patio guiado.

El paquete mide **159.780.864 bytes** y su SHA-256 es
`6fb1e19e239c2063c74456261a5add7b1e1de0f82bccd93b3bcccffbc6ab7e36`.
Se descargó nuevamente desde edge: el archivo de la tienda tiene el mismo hash.
Se verificaron 51 archivos de fuentes, receta y lanzador contra la copia
compilada. CLI, menú, ejemplos, HTTPS, audio y persistencia pasaron en una
instancia LXD sin privilegios, con confinamiento estricto, X11 virtual y
Vulkan por software. La prueba no certifica GPU física, Wayland ni un viaje
original completo dentro del Snap. [Resultados y capturas](fixtures/compatibility/train-operation-2026-10-11/README.md).

La revisión **2**, del 9 de octubre, corrigió el arranque en Wayland y el aviso
falso de NVIDIA: resuelve el socket de la sesión, conserva el directorio privado
de Snap y usa X11 si Wayland no responde y hay una conexión X11 disponible.

El **9 de octubre de 2026** se publicó **0.1.0-alpha.1**, revisión **1**, para
Linux amd64 en [Snap Store](https://snapcraft.io/openrailsrs), canal **latest/edge**.
Tiene `grade: devel`, `confinement: strict` y base core24. Stable, candidate y
beta todavía no tienen revisiones publicadas.

```bash
sudo snap install openrailsrs --edge
openrailsrs
# Si ya está instalado:
sudo snap refresh openrailsrs --edge
```

El menú permite descargar las rutas y trenes originales desde **Biblioteca**.
El Snap no incluye ese contenido ni datos del jugador. La actualización
conserva las descargas, ajustes y partidas en `$SNAP_USER_COMMON/openrailsrs`.

Snap Store ofrece stable, candidate, beta y edge, sin un riesgo llamado alpha.
Una versión devel no puede publicarse en stable o candidate. Ver
[canales de Snapcraft](https://ubuntu.com/docs/snapcraft/9/reference/channels/).

El paquete de la primera revisión mide **120.311.808 bytes**. Se descargó nuevamente desde
edge y su SHA-256 coincide con el archivo probado:
`1135d595164cbe13298bb511dacff1ffbb5f6f159e2f40a7a225efc908125bd0`.
Se construyó con Snapcraft 9.1.4 y Rust 1.99.0 en Ubuntu 24.04/core24; sus
binarios requieren glibc 2.39, provista por la base.

La instalación real en una instancia LXD con confinamiento estricto comprobó
la CLI y sus quince entradas de catálogo, HTTPS con validación de certificados,
el menú y escenas de lluvia y nieve. Se usaron X11 virtual, Vulkan por software
y partículas CPU. Los datos comunes sobrevivieron a las actualizaciones locales.
Las ocho pruebas de empaquetado y la auditoría de archivos propios pasaron.
Esta prueba no certifica GPU física, audio, Wayland ni un recorrido original
completo dentro de Snap; HTTPS verifica conectividad, no la instalación completa
de una ruta. [Capturas, hashes y alcance de QA](fixtures/compatibility/snap-edge-2026-10-09/README.md).

El paquete de QA anterior, `0.1.0`, precede los cambios de Hanabi y no corresponde
a esta publicación.

La revisión 2 también mide **120.311.808 bytes**; su SHA-256 es
`ad8ef7086b46b85afbf0cb16537f7ac051fd54b348b08f0155b875af0a7ab8ad`.
El paquete completo se instaló en confinamiento estricto y abrió el menú con
Wayland, con el respaldo X11 y con X11 explícito. El binario y lanzador extraídos
también abrieron con Wayland y RX 7600 dentro de la instalación estricta anterior
del equipo, sin sustituirla. Pasaron 13 pruebas de empaquetado, nueve pruebas
Rust del binario, formato y Clippy. [Capturas y alcance de esta corrección](fixtures/compatibility/snap-wayland-2026-10-09/README.md).
Para elegir el backend explícitamente, consultá [VIEWER3D.md](VIEWER3D.md#snap-waylanderrorconnectionnocompositor-antes-del-menú).

Para inspeccionar una distribución extraída, sin subirla ni imprimir valores
sensibles:

```bash
python3 scripts/package_linux.py --audit /ruta/al/paquete-extraido
```

El ensamblador aplica esa comprobación automáticamente a los archivos propios
y binarios: rechaza rutas personales de Linux/macOS/Windows, claves privadas y
formatos comunes de tokens. También excluye configuraciones del jugador,
repositorios Git, credenciales y descargas. No es un detector universal de
secretos. Los baselines, capturas, logs, CSV y replays de desarrollo no se
distribuyen. Se conservan los escenarios jugables, shaders, licencias y
créditos públicos; los contactos de una licencia no se censuran.

Para una nueva revisión, reconstruí y probá el Snap antes de subirlo. Si la
cuenta todavía no está autenticada, iniciá sesión:

```bash
snapcraft login
snapcraft upload openrailsrs_0.1.0-alpha.9_amd64.snap --release latest/edge
```

No se guardan credenciales de Snapcraft dentro del repositorio ni del paquete.
La tienda muestra el usuario y nombre público del publicador, tomados de la
cuenta de Ubuntu One; revisalos antes de publicar. Esos datos son ajenos al
binario. Ver [datos del publicador](https://dashboard.snapcraft.io/docs/reference/v1/snap.html#about-publisher).
El comando de publicación sigue la
[guía oficial de revisiones y releases](https://documentation.ubuntu.com/snapcraft/8.9.0/how-to/publishing/manage-revisions-and-releases/).

## Revisión de empaquetado del 7 de octubre de 2026

La inspección del Snap anterior encontró una ruta personal en la descripción
de `examples/chiltern/scenario.toml` y cuatro registros de ensayos incluidos.
No detectó claves privadas ni los formatos de tokens examinados en los archivos
propios y binarios. La descripción se corrigió y los registros quedan fuera
del ensamblado. Los 205 recursos actuales incluyen los shaders de Hanabi,
34 candidatos de escenarios TOML y las licencias. Se comprobó esa selección
con los binarios anteriores para auditar archivos, sin presentarla como una
alpha nueva ni como una prueba del juego actualizado dentro de Snap.

Snapcraft validó la receta con `expand-extensions`; las siete pruebas de
empaquetado pasaron y `check.sh` completó 1.681 pruebas Rust y 67 Python.
En esa fecha el Snap no estaba instalado en el host y no se había publicado en
tienda. La prueba y publicación del 9 de octubre se registran arriba.

## Estado de las pruebas del 5 de octubre de 2026

Se construyó el Snap real con Snapcraft 9.1.3 en core24, Rust estable 1.99.0.
El paquete portátil de QA, compilado en el host con Rust 1.97.1, se trasladó y
abrió desde una carpeta vacía. El menú mostró sus escenarios empaquetados,
fuentes con tildes y los botones de carpeta/diagnóstico. La CLI listó los quince
registros sin utilizar el checkout.

La instalación del Snap en el host requiere la autenticación del administrador:
`snap install` devolvió «access denied» y `sudo` pidió una terminal para
introducir la contraseña. No se presenta la construcción como certificación
del confinamiento. Cuando esté instalado, falta comprobar el menú, una partida,
red/descarga original, portapapeles y persistencia entre revisiones.
El usuario pospuso la instalación hasta volver a su equipo. El `.snap` de QA
queda en `tmp/five-items/snap-source/openrailsrs_0.1.0_amd64.snap`; los resultados
del paquete portátil y del renderizador se registran en [PLAYER_POLISH_QA.md](PLAYER_POLISH_QA.md).
