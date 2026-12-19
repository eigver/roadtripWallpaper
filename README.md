# Roadtrip Wallpaper

A procedural side-scrolling wallpaper for Linux/Hyprland, with a day cycle, weather, and optional pixel-art scenery.

## Build and run

Install Rust 1.90 or newer, GTK 4 (at least 4.8), Cairo, and gtk4-layer-shell development packages. On Arch Linux, `./scripts/check-arch.sh` checks the system dependencies.

```bash
cargo build --release
./target/release/roadtrip-wallpaper preview  # ordinary window
./target/release/roadtrip-wallpaper run      # Wayland layer-shell wallpaper
```

Use `init` to create `~/.config/roadtrip/config.toml`, `settings` for the settings window, or `--config PATH` to select another configuration. `install-service` installs a user systemd service. See `config/default.toml` for available settings and `docs/DEBUGGING.md` for troubleshooting.

## Artwork

The bundled PNGs are loaded at startup; if a scenery folder is empty, procedural artwork is used instead. Add transparent side-view cars to `assets/cars/`, or scenery to `assets/props/` and `assets/parallax/forest/`. See [the art pipeline](docs/ART-PIPELINE.md) for naming, asset provenance, and licenses. Restart the application after changing artwork.

```bash
cargo fmt --check
cargo test
```
