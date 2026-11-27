# Roadtrip Wallpaper — rendering upgrade for 0.2.x

This update is designed for the public `eigver/roadtripWallpaper` source layout at commit `7bb21be` / version 0.2.0.

## What changes

- Removes the hard-coded 1920×1080 wallpaper window request and the 1280×720 drawing-area minimum for layer-shell mode. The wallpaper surface is anchored to all four output edges, so its size should be negotiated from the selected monitor by the compositor. Preview mode keeps its normal window size.
- Logs the first `DrawingArea` allocation and GTK integer scale factor for each output. GTK sizes and Cairo drawing coordinates are logical units; a 2560×1440 output at fractional scaling may report a smaller logical allocation while still covering the physical output. Compare the log with `hyprctl monitors` before diagnosing a remaining size mismatch.
- Fixes road dash direction by removing the second multiplication by `car.direction`. `SceneClock.distance` is already signed.
- Adds signed world velocity to the simulation. Rain and snow now inherit horizontal drift from actual world travel, so left/right direction and speed affect their motion.
- Makes rain slower, denser, thicker and longer, with wind-dependent streak angle and a subtle wet-air veil.
- Gives snow multiple flake sizes, slower vertical movement, sway and car-relative drift.
- Makes fog broader and more visible, with several moving banks and lower-screen depth haze.
- Adds procedural facet shading to distant mountains and more structure/shading to broadleaf and conifer trees.

## Apply

Run from the repository root:

```bash
python scripts/apply-rendering-upgrade.py
cargo fmt
cargo check
cargo test
cargo build --release
```

The script is strict and makes timestamped backups in `.roadtrip-rendering-backup/` before writing either Rust file. If the expected 0.2.x source fragments are not found, it exits without writing source changes.

## Check the sizing result

Start the wallpaper in a terminal:

```bash
RUST_LOG=info ./target/release/roadtrip-wallpaper run
```

Look for a line similar to:

```text
Wallpaper drawing-area allocation (GTK logical units) width=... height=... gtk_scale_factor=...
```

On fractional-scale setups, logical dimensions can be smaller than the physical mode. What matters is that the layer surface fills the output; GTK handles the final device scale. The app log is a diagnostic, not a promise that every compositor reports dimensions in the same units.

## Visual limitation

This is a procedural geometry pass, not a replacement for a complete hand-authored pixel-art asset library. It makes the current Cairo art less flat, but a distinctly high-detail look will ultimately benefit from optional PNG/WebP prop packs (trees, rocks, roadside objects, buildings, mountain silhouettes) mixed with procedural placement. This update deliberately does not force external assets or new Cargo dependencies.

## Known follow-up

Car PNGs remain static in this update. Animated cars should be added as a documented frame sequence or sprite-sheet format in a separate change, rather than silently treating an ordinary PNG as animated.
