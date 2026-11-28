# Roadtrip Wallpaper — Art Upgrade

This is an additive upgrade for the existing `roadtripWallpaper` repository. It does not replace the project or introduce new Rust crates.

## Apply to your working tree

Run from the root of your local repository (currently `~/.../roadtripWallpaper`):

```bash
unzip ~/Downloads/roadtrip-wallpaper-art-upgrade.zip -d ~/Downloads
cd /mnt/data/GitHub/roadtripWallpaper
python ~/Downloads/roadtrip-wallpaper-art-upgrade/scripts/apply-art-upgrade.py
```

The patch script targets the `53f0ad6`-era source layout. It checks all required code anchors before writing and refuses to apply if the source differs unexpectedly. It creates `.roadtrip-art-backup/` and adds that directory to `.gitignore`.

## Download starter art

```bash
./scripts/fetch-forest-assets.sh
```

This downloads two CC0 packs and organizes their PNGs into the renderer's directories. Original ZIPs remain under `assets/source/`. A few files may need manual mapping depending on the names used in the upstream archives; the script prints unmapped paths.

## Validate and build

```bash
cargo fmt
cargo check
cargo test
cargo build --release
```

Restart the app to load the cached assets:

```bash
RUST_LOG=info ./target/release/roadtrip-wallpaper run
```

The art layer loader is optional. If no external PNGs are present, procedural fallback drawing remains enabled.

See `docs/ART-PIPELINE.md` for layer rules, asset naming, scaling, and source licenses.


## Art assets and visual pipeline

The renderer can combine procedural scenery with optional transparent PNG prop sprites and layered parallax backgrounds. See [`docs/ART-PIPELINE.md`](docs/ART-PIPELINE.md). Run `./scripts/fetch-forest-assets.sh` to download the starter CC0 forest parallax pack.
