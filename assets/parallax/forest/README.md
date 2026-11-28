# Optional layered forest background

Place transparent PNG layer exports here. Recognized names:

- `clouds.png`
- `mountains_1.png`, `mountains_2.png`, `mountains_3.png`
- `rocks.png`
- `trees.png`

Layers are scaled to the viewport height and repeated in alternating mirrored tiles. The sky and sun are intentionally left to the live renderer so that time-of-day lighting remains dynamic. When no recognized layers are installed, the procedural background is used.

Run `../../../scripts/fetch-forest-assets.sh` from the repository root to fetch the CC0 OpenGameArt pack and map clearly named PNG layers.
