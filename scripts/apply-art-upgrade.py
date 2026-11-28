#!/usr/bin/env python3
"""Apply the Roadtrip Wallpaper art-pipeline upgrade to the current project.

Designed for the 53f0ad6-era layout and newer compatible revisions. It makes
backups and refuses to apply ambiguous or partially matching edits.
"""
from __future__ import annotations

import datetime as dt
import re
import shutil
import sys
from pathlib import Path

ROOT = Path.cwd()
SCENE = ROOT / "src" / "scene.rs"
WORLD = ROOT / "src" / "world.rs"


def fail(message: str) -> None:
    raise SystemExit(f"ERROR: {message}")


def replace_once(source: str, old: str, new: str, label: str) -> str:
    count = source.count(old)
    if count != 1:
        fail(f"{label}: expected exactly one matching block, found {count}. No files were written.")
    return source.replace(old, new, 1)


def replace_regex_once(source: str, pattern: str, replacement: str, label: str) -> str:
    result, count = re.subn(pattern, replacement, source, count=1, flags=re.MULTILINE | re.DOTALL)
    if count != 1:
        fail(f"{label}: expected exactly one matching block, found {count}. No files were written.")
    return result


if not (ROOT / "Cargo.toml").is_file() or not SCENE.is_file() or not WORLD.is_file():
    fail("run this script from the roadtripWallpaper repository root")
if "name = \"roadtrip-wallpaper\"" not in (ROOT / "Cargo.toml").read_text(encoding="utf-8"):
    fail("the current directory is not the roadtrip-wallpaper Cargo project")

source = SCENE.read_text(encoding="utf-8")
if "struct PropBank" in source or "draw_parallax_layers" in source:
    fail("art pipeline already appears to be installed; inspect src/scene.rs before retrying")

# 1. Add cached environment and foreground asset collections.
anchor = """struct CarSprite {
    path: PathBuf,
    image: ImageSurface,
    speed_multiplier: f32,
}
"""
addition = anchor + r'''

/// Optional PNG props. The procedural renderer remains the fallback when a folder is empty.
struct PropBank {
    trees: Vec<ImageSurface>,
    rocks: Vec<ImageSurface>,
    bushes: Vec<ImageSurface>,
    lamps: Vec<ImageSurface>,
}

impl PropBank {
    fn load() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/props");
        let bank = Self {
            trees: load_png_folder(&root.join("trees")),
            rocks: load_png_folder(&root.join("rocks")),
            bushes: load_png_folder(&root.join("bushes")),
            lamps: load_png_folder(&root.join("lamps")),
        };
        let count = bank.trees.len() + bank.rocks.len() + bank.bushes.len() + bank.lamps.len();
        if count > 0 {
            tracing::info!(trees = bank.trees.len(), rocks = bank.rocks.len(), bushes = bank.bushes.len(), lamps = bank.lamps.len(), "Loaded scenery prop PNGs");
        }
        bank
    }
}

struct ParallaxLayer {
    name: String,
    image: ImageSurface,
    speed: f64,
    order: u8,
}

fn load_png_folder(folder: &Path) -> Vec<ImageSurface> {
    let mut paths = std::fs::read_dir(folder)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png")))
        .collect::<Vec<_>>();
    paths.sort();
    let mut images = Vec::new();
    for path in paths {
        let Ok(mut file) = File::open(&path) else { continue };
        match ImageSurface::create_from_png(&mut file) {
            Ok(image) if image.width() > 0 && image.height() > 0 => images.push(image),
            _ => tracing::warn!(path = %path.display(), "Could not decode scenery prop PNG"),
        }
    }
    images
}

fn parallax_profile(stem: &str) -> Option<(u8, f64)> {
    let name = stem.to_ascii_lowercase().replace(' ', "_").replace('-', "_");
    if name.contains("cloud") { return Some((0, 0.055)); }
    if name.contains("mountain") || name.contains("mount") {
        let number = name.chars().filter_map(|c| c.to_digit(10)).last().unwrap_or(1).clamp(1, 3) as u8;
        return Some((10 + number, 0.105 + number as f64 * 0.065));
    }
    if name.contains("rock") { return Some((40, 0.39)); }
    if name.contains("tree") { return Some((50, 0.57)); }
    None
}

fn load_parallax_layers() -> Vec<ParallaxLayer> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/parallax/forest");
    let mut paths = std::fs::read_dir(&folder)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png")))
        .collect::<Vec<_>>();
    paths.sort();
    let mut layers = Vec::new();
    for path in paths {
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else { continue };
        let Some((order, speed)) = parallax_profile(stem) else { continue };
        let Ok(mut file) = File::open(&path) else { continue };
        match ImageSurface::create_from_png(&mut file) {
            Ok(image) if image.width() > 0 && image.height() > 0 => layers.push(ParallaxLayer {
                name: stem.to_ascii_lowercase(), image, speed, order,
            }),
            _ => tracing::warn!(path = %path.display(), "Could not decode parallax PNG"),
        }
    }
    layers.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
    if !layers.is_empty() {
        tracing::info!(count = layers.len(), "Loaded external parallax background layers");
    }
    layers
}

/// Paint a sprite bottom-centred at a world feature's ground contact point.
fn draw_prop_sprite(ctx: &Context, images: &[ImageSurface], variant: u8,
                    x: f64, ground: f64, target_height: f64) -> bool {
    if images.is_empty() { return false; }
    let image = &images[variant as usize % images.len()];
    let iw = image.width() as f64;
    let ih = image.height() as f64;
    if iw <= 0.0 || ih <= 0.0 { return false; }
    let draw_h = target_height.clamp(8.0, 460.0);
    let factor = draw_h / ih;
    let draw_w = iw * factor;
    let _ = ctx.save();
    let _ = ctx.set_source_surface(image, x - draw_w * 0.5, ground - draw_h);
    ctx.source().set_filter(Filter::Nearest);
    let _ = ctx.paint();
    let _ = ctx.restore();
    true
}

/// Repeat each layer in alternating mirrored tiles to avoid hard gaps at screen edges.
fn draw_parallax_layers(ctx: &Context, w: f64, h: f64, distance: f64,
                        parallax: f64, forest_weight: f64,
                        rocky_weight: f64, foreground: bool,
                        layers: &[ParallaxLayer]) {
    for layer in layers {
        // Far clouds/mountains must sit behind biome terrain; rocks/trees belong in front.
        if (layer.order > 30) != foreground { continue; }
        let layer_alpha = if layer.name.contains("tree") {
            (0.12 + forest_weight * 0.88).clamp(0.0, 1.0)
        } else if layer.name.contains("rock") {
            (0.18 + rocky_weight * 0.82).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let iw = layer.image.width() as f64;
        let ih = layer.image.height() as f64;
        if iw <= 0.0 || ih <= 0.0 { continue; }
        let tile_h = h;
        let tile_w = (iw / ih * tile_h).max(1.0);
        let shift = (distance * layer.speed * parallax).rem_euclid(tile_w);
        let mut tile_x = -shift - tile_w;
        let mut tile_index = 0_i64;
        while tile_x < w + tile_w {
            let _ = ctx.save();
            ctx.translate(tile_x, 0.0);
            if tile_index.rem_euclid(2) != 0 {
                ctx.translate(tile_w, 0.0);
                ctx.scale(-1.0, 1.0);
            }
            ctx.scale(tile_w / iw, tile_h / ih);
            let _ = ctx.set_source_surface(&layer.image, 0.0, 0.0);
            ctx.source().set_filter(Filter::Nearest);
            let _ = ctx.paint_with_alpha(layer_alpha);
            let _ = ctx.restore();
            tile_x += tile_w;
            tile_index += 1;
        }
    }
}
'''
source = replace_once(source, anchor, addition, "insert scenery asset types")

# 2. Add fields and initialize the asset caches.
source = replace_once(source, "    weather_seed: u64,\n}", "    weather_seed: u64,\n    props: PropBank,\n    parallax_layers: Vec<ParallaxLayer>,\n}", "add asset caches to SceneRenderer")
source = replace_once(
    source,
    "            weather_seed: config.world.seed ^ 0xD00D_F00D_2026,\n        };",
    "            weather_seed: config.world.seed ^ 0xD00D_F00D_2026,\n            props: PropBank::load(),\n            parallax_layers: load_parallax_layers(),\n        };",
    "initialize scenery asset caches",
)

# 3. Use imported layered art when available; retain the procedural mountains as fallback.
old_background = """        draw_sky(ctx, w, h, phase, daylight, dawn, self.clock.elapsed);
        draw_clouds(ctx, w, h, world_offset, parallax, daylight);
        draw_mountain_layer(
            ctx,
            w,
            h,
            world_offset,
            parallax,
            config.world.seed,
            0.18,
            0.0,
            daylight,
        );
        draw_mountain_layer(
            ctx,
            w,
            h,
            world_offset,
            parallax,
            config.world.seed ^ 0xABCD,
            0.34,
            1.0,
            daylight,
        );
"""
new_background = """        draw_sky(ctx, w, h, phase, daylight, dawn, self.clock.elapsed);
        let has_cloud_layer = self.parallax_layers.iter().any(|layer| layer.name.contains("cloud"));
        let has_mountain_layers = self.parallax_layers.iter().any(|layer| layer.name.contains("mount"));
        if !has_cloud_layer {
            draw_clouds(ctx, w, h, world_offset, parallax, daylight);
        }
        if !has_mountain_layers {
            draw_mountain_layer(ctx, w, h, world_offset, parallax, config.world.seed, 0.18, 0.0, daylight);
            draw_mountain_layer(ctx, w, h, world_offset, parallax, config.world.seed ^ 0xABCD, 0.34, 1.0, daylight);
        }
        if !self.parallax_layers.is_empty() {
            let local_biome = world::biome_weights(config.world.seed, world_offset, effective_biome_scale(config));
            let forest_weight = local_biome.forest as f64 + local_biome.plains as f64 * 0.22;
            let rocky_weight = local_biome.hills as f64 * 0.55 + local_biome.mountains as f64;
            draw_parallax_layers(ctx, w, h, world_offset, parallax, forest_weight, rocky_weight, false, &self.parallax_layers);
        }
"""
source = replace_once(source, old_background, new_background, "switch to imported background layers")

# Draw authored foreground rocks/trees after the procedural biome ridge, not behind it.
source = replace_once(
    source,
    """        draw_biome_hills(
            ctx,
            w,
            h,
            world_offset,
            config.world.seed,
            climate_scale,
            scale,
            daylight,
        );
        draw_chunk_features(""",
    """        draw_biome_hills(
            ctx,
            w,
            h,
            world_offset,
            config.world.seed,
            climate_scale,
            scale,
            daylight,
        );
        if !self.parallax_layers.is_empty() {
            let local_biome = world::biome_weights(config.world.seed, world_offset, climate_scale);
            let forest_weight = local_biome.forest as f64 + local_biome.plains as f64 * 0.22;
            let rocky_weight = local_biome.hills as f64 * 0.55 + local_biome.mountains as f64;
            draw_parallax_layers(ctx, w, h, world_offset, parallax, forest_weight, rocky_weight, true, &self.parallax_layers);
        }
        draw_chunk_features(""",
    "add foreground parallax pass",
)

# 4. Pass optional PNG props into chunk rendering.
source = replace_once(
    source,
    """            climate_scale,
            scale,
            daylight,
        );
        draw_ground_and_road(""",
    """            climate_scale,
            scale,
            &self.props,
            daylight,
        );
        draw_ground_and_road(""",
    "pass prop cache to chunk rendering",
)
source = replace_once(
    source,
    """    biome_scale: f32,
    scale: f64,
    daylight: f32,
) {
    let chunk_width = config.world.chunk_width.max(1.0) as f64;""",
    """    biome_scale: f32,
    scale: f64,
    props: &PropBank,
    daylight: f32,
) {
    let chunk_width = config.world.chunk_width.max(1.0) as f64;""",
    "add PropBank argument to chunk renderer",
)

# 5. Prefer real sprites for generated features, but preserve deterministic geometry fallbacks.
source = replace_regex_once(
    source,
    r"""                Feature::Tree \{\s*height,\s*variant,\s*broadleaf,\s*\.\.\s*\} => draw_tree\(\s*ctx,\s*screen_x,\s*ground_y,\s*height as f64 \* scale \* depth,\s*variant,\s*broadleaf,\s*daylight,\s*\),""",
    """                Feature::Tree { height, variant, broadleaf, .. } => {
                    if !draw_prop_sprite(ctx, &props.trees, variant, screen_x, ground_y, height as f64 * scale * depth) {
                        draw_tree(ctx, screen_x, ground_y, height as f64 * scale * depth, variant, broadleaf, daylight);
                    }
                },""",
    "use PNG tree props",
)
source = replace_regex_once(
    source,
    r"""                Feature::Rock \{\s*scale: s, variant, \.\.\s*\} => draw_rock\(\s*ctx,\s*screen_x,\s*ground_y,\s*28\.0 \* s as f64 \* scale,\s*variant,\s*daylight,\s*\),""",
    """                Feature::Rock { scale: s, variant, .. } => {
                    if !draw_prop_sprite(ctx, &props.rocks, variant, screen_x, ground_y, 24.0 * s as f64 * scale) {
                        draw_rock(ctx, screen_x, ground_y, 28.0 * s as f64 * scale, variant, daylight);
                    }
                },""",
    "use PNG rock props",
)
source = replace_regex_once(
    source,
    r"""                Feature::Bush \{ scale: s, \.\.\s*\} => \{\s*draw_bush\(ctx, screen_x, ground_y, 31\.0 \* s as f64 \* scale, daylight\)\s*\}""",
    """                Feature::Bush { scale: s, .. } => {
                    if !draw_prop_sprite(ctx, &props.bushes, 0, screen_x, ground_y, 26.0 * s as f64 * scale) {
                        draw_bush(ctx, screen_x, ground_y, 31.0 * s as f64 * scale, daylight);
                    }
                }""",
    "use PNG bush props",
)
source = replace_regex_once(
    source,
    r"""                Feature::Lamp \{ \.\. \} => draw_lamp\(ctx, screen_x, ground_y, scale, daylight\),""",
    """                Feature::Lamp { .. } => {
                    if !draw_prop_sprite(ctx, &props.lamps, 0, screen_x, ground_y, 145.0 * scale) {
                        draw_lamp(ctx, screen_x, ground_y, scale, daylight);
                    }
                },""",
    "use PNG lamp props",
)

# Back up every file this installer may modify before writing anything.
stamp = dt.datetime.now().strftime("%Y%m%d-%H%M%S")
backup_dir = ROOT / ".roadtrip-art-backup"
backup_dir.mkdir(parents=True, exist_ok=True)
for relative in [
    Path("src/scene.rs"), Path("src/world.rs"), Path("README.md"), Path(".gitignore"),
    Path("assets/props/README.md"), Path("assets/parallax/forest/README.md"),
]:
    original = ROOT / relative
    if original.is_file():
        destination = backup_dir / (relative.as_posix().replace("/", "__") + f".{stamp}.bak")
        shutil.copy2(original, destination)

world_source = WORLD.read_text(encoding="utf-8")
variant_matches = world_source.count("variant: rng.random_range(0..6)")
if variant_matches != 2:
    fail(f"expand deterministic tree/rock sprite variety: expected 2 variant ranges, found {variant_matches}. No files were written.")
world_source = world_source.replace("variant: rng.random_range(0..6)", "variant: rng.random_range(0..16)")

# Write source files only after all marker and variant checks have succeeded.
SCENE.write_text(source, encoding="utf-8")
WORLD.write_text(world_source, encoding="utf-8")

# Add portable folder documentation and the project entry point.
props_readme = ROOT / "assets" / "props" / "README.md"
props_readme.parent.mkdir(parents=True, exist_ok=True)
props_readme.write_text("""# Scenery props\n\nOptional transparent PNGs are loaded at startup and placed by the procedural chunk generator.\n\n- `trees/*.png`: side-view tree sprites, bottom-centred, chosen deterministically by feature variant.\n- `rocks/*.png`: rock/boulder sprites, bottom-centred.\n- `bushes/*.png`: bush and shrub sprites.\n- `lamps/*.png`: roadside lamp sprites.\n\nUse transparent backgrounds. Keep sprites facing consistently (light source from upper-left is recommended). The renderer scales to generated feature height and uses nearest-neighbour filtering. Empty folders automatically fall back to procedural Cairo drawing.\n""", encoding="utf-8")
for folder in ["trees", "rocks", "bushes", "lamps"]:
    (ROOT / "assets" / "props" / folder).mkdir(parents=True, exist_ok=True)
    (ROOT / "assets" / "props" / folder / ".gitkeep").touch(exist_ok=True)

parallax_readme = ROOT / "assets" / "parallax" / "forest" / "README.md"
parallax_readme.parent.mkdir(parents=True, exist_ok=True)
parallax_readme.write_text("""# Optional layered forest background\n\nPlace transparent PNG layer exports here. Recognized names:\n\n- `clouds.png`\n- `mountains_1.png`, `mountains_2.png`, `mountains_3.png`\n- `rocks.png`\n- `trees.png`\n\nLayers are scaled to the viewport height and repeated in alternating mirrored tiles. The sky and sun are intentionally left to the live renderer so that time-of-day lighting remains dynamic. When no recognized layers are installed, the procedural background is used.\n\nRun `../../../scripts/fetch-forest-assets.sh` from the repository root to fetch the CC0 OpenGameArt pack and map clearly named PNG layers.\n""", encoding="utf-8")

# Append a concise entry point to the existing README without disturbing its sections.
readme = ROOT / "README.md"
if readme.is_file():
    text = readme.read_text(encoding="utf-8")
    marker = "## Art assets and visual pipeline"
    if marker not in text:
        text += """\n\n## Art assets and visual pipeline\n\nThe renderer can combine procedural scenery with optional transparent PNG prop sprites and layered parallax backgrounds. See [`docs/ART-PIPELINE.md`](docs/ART-PIPELINE.md). Run `./scripts/fetch-forest-assets.sh` to download the starter CC0 forest parallax pack.\n"""
        readme.write_text(text, encoding="utf-8")

# Install the accompanying downloader and documentation into the repository.
package_root = Path(__file__).resolve().parent.parent
if package_root.resolve() != ROOT.resolve():
    for relative in [
        Path("docs/ART-PIPELINE.md"),
        Path("docs/ASSET-SOURCES.md"),
        Path("scripts/fetch-forest-assets.sh"),
    ]:
        packaged = package_root / relative
        destination = ROOT / relative
        if packaged.is_file():
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(packaged, destination)

# Keep generated safety copies out of normal commits.
gitignore = ROOT / ".gitignore"
ignore_text = gitignore.read_text(encoding="utf-8") if gitignore.exists() else ""
if ".roadtrip-art-backup/" not in ignore_text:
    gitignore.write_text(ignore_text.rstrip() + "\n.roadtrip-art-backup/\n", encoding="utf-8")

print(f"Applied art asset pipeline to src/scene.rs and expanded prop variants in src/world.rs. Backup: {backup_dir}")
print("Installed docs and scripts/fetch-forest-assets.sh into the repository.")
print("Next: run ./scripts/fetch-forest-assets.sh, then cargo fmt && cargo check && cargo test.")
