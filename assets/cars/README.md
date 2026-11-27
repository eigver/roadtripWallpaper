# Car assets

Place transparent PNG side-view cars in this directory. The default orientation is facing right. The renderer mirrors the sprite when `car.direction = -1`.

Every PNG is eligible for automatic rotation when `car.auto_change = true`. Optional metadata uses the same basename and `.toml` extension:

```toml
speed_multiplier = 1.15
```

The multiplier scales the configured `car.speed`. Missing/invalid metadata falls back to `1.0`.

PNG images are fitted proportionally into the renderer's car rectangle. A reasonable source image is around 512–1024 pixels wide with a transparent background and the wheels close to the same baseline.
