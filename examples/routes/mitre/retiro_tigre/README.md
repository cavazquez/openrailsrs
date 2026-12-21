# Retiro–Tigre: preparación del Toshiba

Corredor de práctica de 27,93 km, con las 17 estaciones por Belgrano C,
Victoria, San Fernando y Carupá. La geometría procede de OpenStreetMap:
© [OpenStreetMap contributors](https://www.openstreetmap.org/copyright),
[ODbL 1.0](https://opendatacommons.org/licenses/odbl/1-0/).
`provenance.json` registra los extractos, su hash y la proyección. Los límites
de velocidad, pendientes cero, horarios y alimentación de práctica son
ajustes propios; este ejemplo no contiene el paisaje nativo de FCGBM ni un
horario oficial. El antiguo enlace artificial por Talar y Delta se excluye.

El material original es [TBA Toshiba de Diego Rivera](https://www.trensim.com/lib/msts/index.php?act=view&id=364).
El paquete requiere la cabina y sonidos `TRAINS/TRAINSET/SERIES2000` de
Microsoft Train Simulator 2001. Es la cabina de la Serie 2000 japonesa usada
por el autor. El instalador no contiene una cabina Toshiba argentina propia.
Estos recursos de terceros se instalan aparte y no se incluyen en la alpha.

Desde el repositorio, después de compilar la CLI:

```bash
python3 scripts/prepare_mitre_service.py \
  --installer /ruta/Tba-Toshiba.exe --output /ruta/nueva/mitre
```

Con una instalación original de MSTS disponible, agregá `--msts-root /ruta/MSTS`.
Se copian los archivos intactos y se registran sus hashes. Sin esos archivos,
la preparación produce `scenario.toml`, `audit.json` y el estado
`pending_original_resources`. El menú conserva el diagnóstico de recursos
faltantes y no habilita una formación incompleta. No se sustituye la cabina.
