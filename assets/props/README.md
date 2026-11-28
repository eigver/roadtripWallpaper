# Scenery props

Optional transparent PNGs are loaded at startup and placed by the procedural chunk generator.

- `trees/*.png`: side-view tree sprites, bottom-centred, chosen deterministically by feature variant.
- `rocks/*.png`: rock/boulder sprites, bottom-centred.
- `bushes/*.png`: bush and shrub sprites.
- `lamps/*.png`: roadside lamp sprites.

Use transparent backgrounds. Keep sprites facing consistently (light source from upper-left is recommended). The renderer scales to generated feature height and uses nearest-neighbour filtering. Empty folders automatically fall back to procedural Cairo drawing.
