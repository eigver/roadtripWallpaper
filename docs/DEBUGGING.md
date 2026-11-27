# Debugging guide

## Build issues

Run the environment check first:

```bash
./scripts/check-arch.sh
pkg-config --modversion gtk4 gtk4-layer-shell-0 cairo
rustc --version
cargo --version
```

Then use:

```bash
cargo clean
cargo check -vv
```

If a GTK-related dependency fails in `build.rs`, inspect `pkg-config --cflags --libs gtk4-layer-shell-0` and `pkg-config --modversion gtk4`.

## Runtime logging

```bash
RUST_LOG=debug cargo run -- preview
RUST_LOG=debug cargo run -- run
```

For the installed systemd service:

```bash
systemctl --user status roadtrip-wallpaper.service
journalctl --user -u roadtrip-wallpaper.service -b -e
systemctl --user show-environment | grep -E 'WAYLAND_DISPLAY|XDG_RUNTIME_DIR|HYPRLAND_INSTANCE_SIGNATURE'
```

## Hyprland layer-shell checks

```bash
hyprctl layers
```

The wallpaper namespace is `roadtrip-wallpaper`. `preview` is not a layer-shell surface and will appear as an ordinary window.

## Image asset checks

- PNGs must decode as PNG, not merely have a `.png` filename.
- Use transparent backgrounds when possible.
- Keep the vehicle oriented to the right in source art.
- For a custom car, verify that `car.sprite` resolves from the project directory or is an absolute path.
- A `.toml` sidecar is optional; malformed metadata falls back to `speed_multiplier = 1.0`.

## Performance checks

Try a lower FPS cap and larger pixel blocks before changing the renderer:

```toml
[render]
fps_limit = 30
pixel_scale = 3
parallax_strength = 0.8
```

If CPU use remains high, profile repeated terrain/feature rendering. The present renderer redraws the scene for each output and does not yet have a GPU backend or cached static layer surfaces.
