# Roadtrip Wallpaper — rendering upgrade

This bundle contains a strict source-upgrade script for the existing Roadtrip Wallpaper 0.2.x repository.

1. Copy `scripts/apply-rendering-upgrade.py` into the repository's `scripts/` directory.
2. From the repository root run `python scripts/apply-rendering-upgrade.py`.
3. Run `cargo fmt && cargo check && cargo test && cargo build --release`.

See `docs/RENDERING-UPGRADE.md` for the change list, sizing diagnostics, and limitations.


## Rendering upgrade 0.2.x

The rendering upgrade removes the old 1920×1080 wallpaper size request; the four layer-shell anchors now determine the output-sized surface. At startup, the renderer logs its GTK logical allocation and scale factor.

Road-marking phase now uses signed world distance directly. The simulation also publishes signed world velocity, which drives the opposite-direction airflow for rain and snow. Rain streaks are longer and denser, snow has layered flake sizes and drift, and fog uses broader, stronger depth layers. Mountain ridges and trees have additional procedural facets and shading.

After applying the upgrade, run `cargo fmt`, `cargo check`, `cargo test`, and `cargo build --release`. The new allocation log should report a drawing area covering the complete logical monitor size.
