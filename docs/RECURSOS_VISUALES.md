# Imágenes, trenes y capturas de prueba

## Para jugar

Paseo de la Ribera usa un coche eléctrico, estaciones, paisaje y texturas creados
para openrailsrs. Podés hacer las tres paradas sin descargar otra ruta.
La [galería del juego](https://cavazquez.github.io/openrailsrs/experiencia.html)
muestra ese escenario. Las [capturas originales](fixtures/compatibility/alpha12-20261221/)
y su [procedencia](../website/assets/provenance.json) se pueden comparar byte por byte.

Para manejar el Pullman con sus modelos y cabina originales, buscá **Chiltern v4**
en **Biblioteca** e instalá el paquete desde el origen del autor. Revisá
[las condiciones de Chiltern](https://github.com/DocMartin7644/Chiltern-Route-v4#legal).
El autor distingue el material rodante de terceros, sujeto a
[CC BY-NC-ND 4.0](https://creativecommons.org/licenses/by-nc-nd/4.0/deed.es).
El proyecto mantiene por separado esos modelos y sus texturas. Las formaciones
de prueba conservan parámetros de simulación y referencias a sus archivos.
El selector de partidas muestra servicios con al menos un tren disponible.

Para agregar una ruta o un tren desde una URL propia, seguí la
[guía de paquetes](CONTENT_PACKAGES.md). Confirmá el permiso de distribución
de cada recurso antes de publicar el enlace. Las instalaciones comerciales se
vinculan a la copia local del jugador.

## Para comparar capturas

Las imágenes históricas de terceros o de procedencia pendiente se conservan
en una carpeta privada fuera del repositorio. Los documentos históricos
describen el resultado del ensayo original. Las rutas de los informes y los
hashes del [manifiesto](fixtures/visual/player_goldens/manifest.json)
permiten identificar los archivos de referencia.

Para repetir las comparaciones con una copia autorizada, conservá la estructura
de carpetas desde la raíz del proyecto dentro del archivo local.

- `docs/fixtures/visual/player_goldens/` contiene siete PNG de la partida.
- `docs/fixtures/visual/or_reference/` contiene las referencias de Open Rails.
- `examples/chiltern/trains/RF_Blue_Pullman/` contiene `SHAPES/` y `TEXTURES/`.

```bash
export OPENRAILSRS_PRIVATE_VISUALS="/ruta/a/archivo-visual"
python3 scripts/run_oracles.py --verify-only
python3 -m unittest discover -s scripts -p test_visual_goldens.py
cargo test --locked --workspace --all-features --lib --test shapes_world -- \
  --ignored decode_chiltern_simisa_f_ace parse_chiltern_pullman_sd \
  dmb_sa_exterior_vertex_uv_indices_diversity chiltern_binary_shape_opens_via_bbr \
  binary_shape_direct_payload_matches_from_path_chiltern_fixtures \
  parse_compressed_binary_shape_from_open_rails_content parse_current_chiltern_binary_shape_fixtures \
  build_mesh_from_binary_shape_resolves_vertex_table build_mesh_parts_from_binary_shape_groups_by_prim_state \
  chiltern_pullman_shape_bounds_are_vehicle_sized
```

El verificador de Open Rails comprueba los diez informes de cámara y que el
hash declarado por cada uno coincida con la referencia fijada. Al configurar
la carpeta privada exige también las diez imágenes y calcula el hash de cada
una. Una referencia faltante o modificada en ese modo interrumpe la prueba.

Las pruebas públicas usan geometría y texturas sintéticas, verifican las máscaras
y comparan píxeles de la Ribera. Para actualizar las referencias del Pullman,
`--record` guarda las capturas en la carpeta privada y actualiza sus hashes
en el manifiesto del proyecto. Respaldá las referencias antes de reemplazarlas.

## Para publicar

1. Documentá el origen y las condiciones de cada recurso. Si hay dudas, mantenelo en la carpeta privada.
2. Para una captura de la web, registrá la ruta del PNG original y su SHA-256 en
   `website/assets/provenance.json`. Conservá la misma imagen en `website/assets/` y `docs/assets/`.
3. Registrá los archivos revisados y sus hashes en [el inventario público](../packaging/public-media.json).
   La lista de [recursos del juego](../packaging/resources.json) controla por separado qué necesita el ejecutable.
4. Ejecutá `./scripts/sync_website_to_docs.sh`, revisá y agregá los archivos a Git y corré
   `python3 scripts/public_media.py` y `python3 -m unittest discover -s scripts -p test_website.py`.
   Pages prepara un directorio vacío y copia únicamente las páginas y sus recursos.
   El empaquetado verifica los hashes de los medios antes de preparar las fuentes y el Snap.

Este control detecta cambios de archivos y de procedencia registrada. La revisión
de los permisos es manual. Las versiones y los commits anteriores conservan
los archivos con los que se publicaron.
