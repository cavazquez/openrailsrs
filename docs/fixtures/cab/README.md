# Cab fixtures (CI-safe)

Redistributable `.eng` snippets for cab/viewpoint unit tests. These always run in CI.

| File | Purpose |
|------|---------|
| `orts3d_viewpoints.eng` | `ORTS3DCab` + `RotationLimit` + `StartDirection` + alternate rear viewpoint + `HeadOut` |
| `speed.ace` | La prueba genera un atlas temporal con la muestra sintética `rgba8_4x4.ace`. Para jugar se usa la instalación local. |

Content-heavy Pullman `.s` / ACE tests live in `openrailsrs-viewer3d` and are marked:

```text
#[ignore = "requires OPENRAILSRS_MSTS_CONTENT with Chiltern RF_Blue_Pullman …"]
```

They use `OPENRAILSRS_MSTS_CONTENT` (no hardcoded `/home/...` paths, no silent `return`).

CI always runs redistributable cab logic tests (canonical UV / needle offset, cab shape resolve temp dirs, `orts3d_viewpoints.eng`).

Run Content-heavy tests locally with:

```bash
export OPENRAILSRS_MSTS_CONTENT="/path/to/Open Rails/Content"
cargo test -p openrailsrs-viewer3d --lib -- --ignored
```
