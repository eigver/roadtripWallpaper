# Art pipeline upgrade

This update changes the scenery renderer from **geometry-only** to a hybrid pipeline:

1. The sky, sun, moon, time-of-day tint, road spline, biome blending, chunk placement, and weather remain procedural.
2. Optional parallax PNG layers provide authored silhouettes and environmental structure.
3. Optional transparent prop PNGs are selected deterministically for generated trees, rocks, bushes, and lamps.
4. If any asset folder is empty, the existing procedural Cairo drawing remains the fallback. No asset is mandatory for startup.

## Starter asset packs

The downloader fetches two small CC0 packs from OpenGameArt:

**Parallax background forest pixel art — MatiasVME.** The source page declares CC0 and describes separate clouds, three mountain layers, rocks, sky, sun, and trees, plus an Aseprite source file. The downloader uses the layer PNGs where filenames are recognizable. Sky and sun are intentionally left to the live renderer so that day/night remains dynamic.

Source: https://opengameart.org/content/parallax-background-forest-pixel-art  
Direct archive: https://opengameart.org/sites/default/files/parallax_background_forest.zip  
License declaration: CC0 (Creative Commons Zero 1.0 Universal)

**Nature Props Surface Forest — Reactorcore.** The source page declares CC0 and says the ZIP includes transparent-background PNGs both as individual images and as a sheet. The importer attempts to classify individual files into trees, rocks, bushes, and lamps by filename or parent folder; sprite sheets and previews are skipped.

Source: https://opengameart.org/content/nature-props-surface-forest  
Direct archive: https://opengameart.org/sites/default/files/rc_art_-_nature_surface.zip  
License declaration: CC0 (Creative Commons Zero 1.0 Universal)

Run from the repository root:

```bash
./scripts/fetch-forest-assets.sh
```

The original archives are preserved in `assets/source/` for provenance. File names inside the packs may vary; the importer prints files it could not map. Those PNGs remain in the original ZIP and can be copied manually after inspection.

## Parallax layer composition

Place transparent PNG layer exports in `assets/parallax/forest/`. Recognized names:

- `clouds.png`
- `mountains_1.png`, `mountains_2.png`, `mountains_3.png`
- `rocks.png`
- `trees.png`

The renderer scales each layer to the viewport height and scrolls it at its own parallax factor. Layers are repeated in alternating mirrored tiles to avoid hard gaps at screen edges; each mirrored pair scrolls as one continuous repeating unit. Composition is split into depth passes: clouds and mountains are drawn behind procedural biome terrain, while rocks and trees are drawn in front of it. Tree and rock layers fade with the local biome weights so a forest image is not equally strong in a mountain or plain region. If a cloud or mountain layer was not found, its procedural counterpart is still rendered.

The visual result depends on the dimensions and transparency of the images in the pack. The intended source files are full-canvas layer exports. If a layer is instead a tightly cropped object, inspect it before using it as a full-screen layer.

The bundled indoor potted plants are excluded from roadside scenery. Bush variants are selected deterministically per feature.

## Add your own prop sprites

Drop transparent PNGs into:

```text
assets/props/
├── trees/       # side-view trees, trunk at bottom-centre
├── rocks/       # rocks and boulders
├── bushes/      # bushes and low vegetation
└── lamps/       # roadside lights
```

Every file in a category is added to that category's pool. The generator chooses a sprite using the chunk feature's deterministic variant. Tree and rock variants are expanded to 16 possibilities per generated feature. The renderer scales the sprite to the feature height, preserves aspect ratio, anchors its bottom at the generated ground contact point, and uses nearest-neighbour filtering. A transparent background is strongly recommended.

Recommended art direction:

- Side view, not top-down or isometric.
- Consistent light source (upper-left is a useful default).
- A small shared palette per biome; use darker silhouettes in far layers and richer contrast in the foreground.
- Avoid baking sky, sun, global lighting, or weather into props; these are runtime effects.
- Keep the tree trunk/rock base at the bottom of the PNG canvas to simplify ground placement.

## Layer parallax factors

| Filename contains | Relative parallax speed |
|---|---:|
| `cloud` | 0.055 |
| `mountain1` | 0.170 |
| `mountain2` | 0.235 |
| `mountain3` | 0.300 |
| `rock` | 0.390 |
| `tree` | 0.570 |

`sky` and `sun` are intentionally omitted from the imported layer stack.

## Attribution / provenance

- MatiasVME, *Parallax background forest pixel art*, OpenGameArt, CC0.
- Reactorcore, *Nature Props Surface Forest*, OpenGameArt, CC0.
- Project-owned procedural code and loading pipeline: MIT, see repository `LICENSE`.

The source packs remain separate from the project's MIT-licensed code. Do not remove the source record if you redistribute the repository with downloaded assets.

## Performance notes

The Cairo renderer caches decoded `ImageSurface`s at startup; it does not decode PNGs every frame. Keep the number of large layers modest (3–7 is a good starting point). At 2560×1440, prefer source layers around the display resolution or smaller and let nearest-neighbour scaling preserve crisp pixels. The configured FPS limit remains the primary update cap. This stage does not yet move raster composition to Vulkan/wgpu.
