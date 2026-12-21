# Bevy Winit 0.20.1

The sources and both licenses come from the bevy_winit 0.20.1 crate.
The wayland feature in Cargo.toml selects winit/wayland-csd-adwaita-crossfont
in place of winit/wayland-csd-adwaita. This keeps Wayland, X11, client-side
decorations and window titles while rendering titles with the platform font
library. Linux builds need fontconfig and FreeType development packages.
Remove this override once upstream supports selecting the font backend.
