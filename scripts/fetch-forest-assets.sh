#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SOURCE_DIR="$ROOT/assets/source"
PARALLAX_DIR="$ROOT/assets/parallax/forest"
PROPS_DIR="$ROOT/assets/props"
mkdir -p "$SOURCE_DIR" "$PARALLAX_DIR" "$PROPS_DIR"/{trees,rocks,bushes,lamps}

command -v curl >/dev/null 2>&1 || { echo "Missing curl (install with: sudo pacman -S curl)" >&2; exit 1; }
command -v python3 >/dev/null 2>&1 || { echo "Missing python3" >&2; exit 1; }

BG_ZIP="$SOURCE_DIR/opengameart-parallax-background-forest.zip"
PROPS_ZIP="$SOURCE_DIR/opengameart-nature-props-surface-forest.zip"

echo "[1/2] Downloading CC0 parallax forest layers..."
curl --fail --location --retry 3 --output "$BG_ZIP" \
  "https://opengameart.org/sites/default/files/parallax_background_forest.zip"

echo "[2/2] Downloading CC0 transparent nature props..."
curl --fail --location --retry 3 --output "$PROPS_ZIP" \
  "https://opengameart.org/sites/default/files/rc_art_-_nature_surface.zip"

python3 - "$BG_ZIP" "$PROPS_ZIP" "$PARALLAX_DIR" "$PROPS_DIR" <<'PY'
import re
import sys
import zipfile
from pathlib import Path, PurePosixPath

bg_zip, props_zip, parallax_root, props_root = map(Path, sys.argv[1:])
parallax_root.mkdir(parents=True, exist_ok=True)
props_root.mkdir(parents=True, exist_ok=True)


def natural_key(name):
    return [int(part) if part.isdigit() else part.lower() for part in re.split(r"(\d+)", PurePosixPath(name).stem)]

# First archive: full-canvas parallax layers. Keep sky/sun procedural for day/night support.
with zipfile.ZipFile(bg_zip) as zf:
    pngs = [n for n in zf.namelist() if PurePosixPath(n).suffix.lower() == ".png" and not n.endswith("/")]
    groups = {"clouds": [], "mountains": [], "rocks": [], "trees": []}
    unmatched = []
    for name in pngs:
        stem = PurePosixPath(name).stem.lower().replace("-", "_").replace(" ", "_")
        if "cloud" in stem:
            groups["clouds"].append(name)
        elif "mount" in stem:
            groups["mountains"].append(name)
        elif "rock" in stem:
            groups["rocks"].append(name)
        elif "tree" in stem:
            groups["trees"].append(name)
        else:
            unmatched.append(name)
    installed_layers = 0
    for category in ("clouds", "mountains", "rocks", "trees"):
        files = sorted(groups[category], key=natural_key)
        for index, name in enumerate(files, start=1):
            target_name = f"mountains_{index}.png" if category == "mountains" else (f"{category}.png" if len(files) == 1 else f"{category}_{index}.png")
            (parallax_root / target_name).write_bytes(zf.read(name))
            print(f"Parallax: {name} -> {target_name}")
            installed_layers += 1
    if unmatched:
        print("Unmapped parallax PNGs:")
        for name in unmatched:
            print("  ", name)
    if installed_layers == 0:
        print("No recognized parallax layer names; inspect the original zip:", bg_zip)

# Second archive: individual transparent prop images. Atlas/preview/sheet PNGs are skipped.
with zipfile.ZipFile(props_zip) as zf:
    installed_props = {"trees": 0, "rocks": 0, "bushes": 0, "lamps": 0}
    unmatched_props = []
    for name in zf.namelist():
        path = PurePosixPath(name)
        if path.suffix.lower() != ".png" or name.endswith("/"):
            continue
        stem = path.stem.lower()
        if any(tag in stem for tag in ("sheet", "atlas", "preview", "contact", "example")):
            continue
        # Classify by filename and parent folder; vegetation includes low plants/grass.
        text = f"{path.parent.name.lower()}_{stem}"
        if any(tag in text for tag in ("tree", "pine", "fir", "oak", "broadleaf")):
            category = "trees"
        elif any(tag in text for tag in ("rock", "stone", "boulder")):
            category = "rocks"
        elif any(tag in text for tag in ("bush", "shrub", "plant", "grass", "flower", "fern", "mushroom", "potted")):
            category = "bushes"
        elif any(tag in text for tag in ("lamp", "lantern", "light")):
            category = "lamps"
        else:
            unmatched_props.append(name)
            continue
        target_dir = props_root / category
        target_dir.mkdir(parents=True, exist_ok=True)
        safe_name = re.sub(r"[^a-zA-Z0-9._-]+", "_", path.stem).strip("._") or f"prop_{installed_props[category]}"
        target = target_dir / f"oga_{safe_name}.png"
        suffix = 2
        while target.exists():
            target = target_dir / f"oga_{safe_name}_{suffix}.png"
            suffix += 1
        target.write_bytes(zf.read(name))
        installed_props[category] += 1
        print(f"Prop: {name} -> assets/props/{category}/{target.name}")
    if unmatched_props:
        print("Unmapped prop PNGs (left in the original archive):")
        for name in unmatched_props:
            print("  ", name)

print("\nImported props:", ", ".join(f"{key}={value}" for key, value in installed_props.items()))
print("Imported parallax layer images:", installed_layers)
print("Original archives retained under assets/source/ for provenance.")
if installed_layers == 0 and sum(installed_props.values()) == 0:
    raise SystemExit("No usable PNGs were mapped; inspect the asset archives before running the wallpaper.")
PY

cat <<EOF

Import completed. Restart the wallpaper process to load the new PNGs.
If the pack uses unusual filenames, inspect assets/source/*.zip and rename its transparent PNGs:
  assets/parallax/forest/{clouds,mountains_1,mountains_2,mountains_3,rocks,trees}.png
  assets/props/{trees,rocks,bushes,lamps}/*.png
EOF
