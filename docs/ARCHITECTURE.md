# Architecture notes

## Runtime data flow

```text
CLI (clap)
  ├─ init / show-config
  ├─ settings (GTK4 widgets -> AppConfig -> atomic TOML save)
  ├─ install-service / uninstall-service (systemd --user)
  └─ run / preview
       └─ GTK4 Application
            ├─ one DrawingArea per GDK monitor
            ├─ one GTK tick callback advances one shared SceneRenderer
            ├─ config file watcher reloads settings and car sprites
            └─ DrawingArea draw callback paints current state using Cairo
```

`run` creates one GTK window per GDK monitor and initializes each before realization as a `gtk4-layer-shell` surface. Each surface is anchored to all four output edges, assigned to the background layer, and given an empty input region. `preview` deliberately skips layer shell and creates a normal test window.

## Module boundaries

### `config.rs`

Owns serializable configuration structures, defaults, input sanitation and atomic TOML persistence. This module must remain independent from GTK and Cairo.

### `world.rs`

Owns deterministic world queries:

- `value_noise(seed, x)` — smooth one-dimensional noise;
- `biome_weights(seed, world_x, scale)` — normalized blending weights;
- `terrain_height(seed, world_x, scale)` — continuous terrain profile;
- `generate_chunk(seed, index, width, scale)` — deterministic prop placement.

Chunk generation uses a local seeded RNG. Do not use a process-global RNG for world placement: the same seed/index pair must yield the same objects.

### `scene.rs`

Owns the simulation clock, world scroll distance, selected car asset, speed modulation, day phase and Cairo scene composition. It asks `world.rs` for geometry by absolute world coordinate. It should not create windows, inspect monitors, read keyboard input or manage systemd.

### `main.rs`

Owns process-level concerns: CLI parsing, GTK application startup, Wayland layer-shell windows, monitor duplication, settings widgets, config hot reload and systemd service management. This module is the only module that directly depends on GTK.

## Coordinate conventions

- `world_x` increases in the configured travel direction.
- `SceneClock.distance` is the horizontal camera/world offset.
- Terrain is sampled from absolute `world_x`, never from chunk-local x.
- A chunk's world range is `[index * chunk_width, (index + 1) * chunk_width)`.
- `screen_anchor` is normalized to the drawing area's width.
- Day phase is normalized to `[0, 1)`: 0 = midnight, 0.25 = sunrise, 0.5 = noon, 0.75 = sunset.

## Rendering and timing

The GTK frame clock invokes the tick callback. The callback computes elapsed wall time, checks the configured FPS interval, updates the shared renderer and queues each monitor's DrawingArea for repaint. Simulation values are expressed per second. The draw callback must not mutate widget properties; it only paints.

When `pixel_scale > 1`, each DrawingArea draws to a smaller ARGB32 Cairo image surface and then scales it to the output with nearest-neighbor filtering. This makes pixel blocks larger but remains software Cairo rendering.

## External data

The default config path is `$XDG_CONFIG_HOME/roadtrip/config.toml` or `~/.config/roadtrip/config.toml`. Car PNGs are discovered from `assets/cars/` in the project directory, plus the explicit `car.sprite` path. A same-basename TOML file can define `speed_multiplier`.

## Stability invariants

1. No seams at chunk boundaries: terrain functions are continuous in absolute world coordinates.
2. Deterministic generation: chunk features derive only from seed, index and generator implementation.
3. Bounded render work: only nearby chunk indices are generated for each frame.
4. UI/platform separation: world generation never imports GTK.
5. Defensive external data handling: invalid PNG and invalid sidecar metadata are skipped or replaced by defaults.
6. Settings are persisted atomically and sanitized before use.
