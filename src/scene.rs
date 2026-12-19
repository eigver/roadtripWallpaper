//! Cairo scene renderer and time-based simulation.
//!
//! The renderer intentionally uses absolute world coordinates for terrain and chunk features.
//! This makes chunk joins deterministic and seamless while keeping the car close to its anchor.
use crate::{
    config::AppConfig,
    world::{self, Biome, Feature},
};
use gtk4::cairo::{Context, Filter, ImageSurface, LinearGradient};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct SceneClock {
    pub elapsed: f64,
    pub distance: f64,
    /// Signed world-space velocity; positive means the car travels right.
    pub velocity: f64,
    pub day_phase: f32,
}

impl Default for SceneClock {
    fn default() -> Self {
        Self {
            elapsed: 0.0,
            distance: 0.0,
            velocity: 0.0,
            day_phase: 0.36,
        }
    }
}

struct CarSprite {
    path: PathBuf,
    image: ImageSurface,
    speed_multiplier: f32,
}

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
            tracing::info!(
                trees = bank.trees.len(),
                rocks = bank.rocks.len(),
                bushes = bank.bushes.len(),
                lamps = bank.lamps.len(),
                "Loaded scenery prop PNGs"
            );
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
        .filter(|path| {
            !path.file_stem().is_some_and(|stem| {
                stem.to_string_lossy().to_ascii_lowercase().contains("house_pot")
            })
                && path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut images = Vec::new();
    for path in paths {
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        match ImageSurface::create_from_png(&mut file) {
            Ok(image) if image.width() > 0 && image.height() > 0 => images.push(image),
            _ => tracing::warn!(path = %path.display(), "Could not decode scenery prop PNG"),
        }
    }
    images
}

fn parallax_profile(stem: &str) -> Option<(u8, f64)> {
    let name = stem
        .to_ascii_lowercase()
        .replace(' ', "_")
        .replace('-', "_");
    if name.contains("cloud") {
        return Some((0, 0.055));
    }
    if name.contains("mountain") || name.contains("mount") {
        let number = name
            .chars()
            .filter_map(|c| c.to_digit(10))
            .last()
            .unwrap_or(1)
            .clamp(1, 3) as u8;
        return Some((10 + number, 0.105 + number as f64 * 0.065));
    }
    if name.contains("rock") {
        return Some((40, 0.39));
    }
    if name.contains("tree") {
        return Some((50, 0.57));
    }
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
        .filter(|path| {
            path.is_file()
                && path
                    .extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png"))
        })
        .collect::<Vec<_>>();
    paths.sort();
    let mut layers = Vec::new();
    for path in paths {
        let Some(stem) = path.file_stem().and_then(|value| value.to_str()) else {
            continue;
        };
        let Some((order, speed)) = parallax_profile(stem) else {
            continue;
        };
        let Ok(mut file) = File::open(&path) else {
            continue;
        };
        match ImageSurface::create_from_png(&mut file) {
            Ok(image) if image.width() > 0 && image.height() > 0 => layers.push(ParallaxLayer {
                name: stem.to_ascii_lowercase(),
                image,
                speed,
                order,
            }),
            _ => tracing::warn!(path = %path.display(), "Could not decode parallax PNG"),
        }
    }
    layers.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
    if !layers.is_empty() {
        tracing::info!(
            count = layers.len(),
            "Loaded external parallax background layers"
        );
    }
    layers
}

/// Paint a sprite bottom-centred at a world feature's ground contact point.
fn draw_prop_sprite(
    ctx: &Context,
    images: &[ImageSurface],
    variant: u8,
    x: f64,
    ground: f64,
    target_height: f64,
) -> bool {
    if images.is_empty() {
        return false;
    }
    let image = &images[variant as usize % images.len()];
    let iw = image.width() as f64;
    let ih = image.height() as f64;
    if iw <= 0.0 || ih <= 0.0 {
        return false;
    }
    let draw_h = target_height.clamp(8.0, 460.0);
    let factor = draw_h / ih;
    let draw_w = iw * factor;
    let _ = ctx.save();
    ctx.translate(x - draw_w * 0.5, ground - draw_h);
    ctx.scale(factor, factor);
    let _ = ctx.set_source_surface(image, 0.0, 0.0);
    ctx.source().set_filter(Filter::Nearest);
    let _ = ctx.paint();
    let _ = ctx.restore();
    true
}

/// Repeat each layer in alternating mirrored tiles to avoid hard gaps at screen edges.
fn draw_parallax_layers(
    ctx: &Context,
    w: f64,
    h: f64,
    distance: f64,
    parallax: f64,
    forest_weight: f64,
    rocky_weight: f64,
    foreground: bool,
    layers: &[ParallaxLayer],
) {
    for layer in layers {
        // Far clouds/mountains must sit behind biome terrain; rocks/trees belong in front.
        if (layer.order > 30) != foreground {
            continue;
        }
        let layer_alpha = if layer.name.contains("tree") {
            (0.12 + forest_weight * 0.88).clamp(0.0, 1.0)
        } else if layer.name.contains("rock") {
            (0.18 + rocky_weight * 0.82).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let iw = layer.image.width() as f64;
        let ih = layer.image.height() as f64;
        if iw <= 0.0 || ih <= 0.0 {
            continue;
        }
        let tile_h = h;
        let tile_w = (iw / ih * tile_h).max(1.0);
        // A mirrored pair, not a single tile, is the repeating period.
        // Wrapping after one tile flips the entire image at every boundary.
        let shift = (distance * layer.speed * parallax).rem_euclid(tile_w * 2.0);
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

pub struct SceneRenderer {
    pub clock: SceneClock,
    cars: Vec<CarSprite>,
    active_car: usize,
    car_change_elapsed: f32,
    weather_seed: u64,
    props: PropBank,
    parallax_layers: Vec<ParallaxLayer>,
}

impl SceneRenderer {
    pub fn new(config: &AppConfig) -> Self {
        let mut renderer = Self {
            clock: SceneClock {
                day_phase: config.environment.start_time,
                ..Default::default()
            },
            cars: Vec::new(),
            active_car: 0,
            car_change_elapsed: 0.0,
            weather_seed: config.world.seed ^ 0xD00D_F00D_2026,
            props: PropBank::load(),
            parallax_layers: load_parallax_layers(),
        };
        renderer.reload_car_assets(config);
        renderer
    }

    pub fn reload_car_assets(&mut self, config: &AppConfig) {
        self.cars.clear();
        let mut paths = Vec::<PathBuf>::new();
        let configured = PathBuf::from(&config.car.sprite);
        let configured = resolve_asset_path(&configured);
        if configured.is_file() {
            paths.push(configured.clone());
        }
        let asset_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cars");
        if let Ok(entries) = std::fs::read_dir(asset_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path
                    .extension()
                    .is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png"))
                    && path.is_file()
                {
                    paths.push(path);
                }
            }
        }
        paths.sort();
        paths.dedup();
        // Keep the explicitly selected car first; sort the remaining automatic rotation pool.
        paths.sort_by(|a, b| {
            let a_selected = a == &configured;
            let b_selected = b == &configured;
            b_selected.cmp(&a_selected).then_with(|| a.cmp(b))
        });

        for path in paths {
            let Ok(mut file) = File::open(&path) else {
                continue;
            };
            let Ok(image) = ImageSurface::create_from_png(&mut file) else {
                tracing::warn!(path = %path.display(), "Could not decode car PNG; skipping asset");
                continue;
            };
            if image.width() <= 0 || image.height() <= 0 {
                continue;
            }
            let multiplier = car_speed_multiplier(&path)
                .filter(|value| value.is_finite())
                .unwrap_or(1.0)
                .clamp(0.1, 4.0);
            self.cars.push(CarSprite {
                path,
                image,
                speed_multiplier: multiplier,
            });
        }
        self.active_car = 0;
        if self.cars.len() > 1 {
            tracing::info!(count = self.cars.len(), "Loaded car sprites");
        } else if let Some(car) = self.cars.first() {
            tracing::info!(path = %car.path.display(), "Loaded car sprite");
        }
    }

    pub fn advance(&mut self, dt: f32, config: &AppConfig) {
        let dt = dt.clamp(0.0, 1.0);
        self.clock.elapsed += dt as f64;
        let direction = config.car.direction as f64;
        let speed_factor = self
            .cars
            .get(self.active_car)
            .map(|c| c.speed_multiplier)
            .unwrap_or(1.0);
        // Smooth, low-frequency throttle changes keep the horizon from scrolling at a perfectly
        // mechanical rate. The configured speed remains the long-term average.
        let cruise = 1.0
            + 0.17 * (self.clock.elapsed * 0.115).sin()
            + 0.055 * (self.clock.elapsed * 0.047 + 1.3).sin();
        let eased_speed = cruise.clamp(0.72, 1.22);
        let previous_distance = self.clock.distance;
        self.clock.distance +=
            config.car.speed as f64 * speed_factor as f64 * eased_speed * dt as f64 * direction;
        self.clock.velocity = if dt > 0.000_001 {
            (self.clock.distance - previous_distance) / dt as f64
        } else {
            0.0
        };
        if config.environment.day_cycle {
            let cycle = (config.environment.day_length_minutes.max(1.0) * 60.0) as f64;
            self.clock.day_phase = (config.environment.start_time as f64
                + self.clock.elapsed / cycle)
                .rem_euclid(1.0) as f32;
        } else {
            self.clock.day_phase = config.environment.start_time.rem_euclid(1.0);
        }
        if config.car.auto_change && self.cars.len() > 1 {
            self.car_change_elapsed += dt;
            let interval = config.car.change_interval_minutes.max(0.1) * 60.0;
            if self.car_change_elapsed >= interval {
                self.car_change_elapsed %= interval;
                self.active_car = (self.active_car + 1) % self.cars.len();
                tracing::info!(car = %self.cars[self.active_car].path.display(), "Switched car sprite");
            }
        }
    }

    pub fn render(&self, ctx: &Context, width: f64, height: f64, config: &AppConfig) {
        let w = width.max(1.0);
        let h = height.max(1.0);
        let phase = self.clock.day_phase;
        // Phase convention: 0.00 midnight, 0.25 sunrise, 0.50 noon, 0.75 sunset.
        let sun_height = ((phase - 0.5) * std::f32::consts::TAU).cos();
        let daylight = world::smoothstep(-0.18, 0.18, sun_height);
        let dawn = gaussian_cycle(phase, 0.25, 0.075).max(gaussian_cycle(phase, 0.75, 0.075));
        let parallax = config.render.parallax_strength as f64;
        let scale = (h / 1000.0).clamp(0.72, 2.0);
        let world_offset = self.clock.distance;

        draw_sky(ctx, w, h, phase, daylight, dawn, self.clock.elapsed);
        let has_cloud_layer = self
            .parallax_layers
            .iter()
            .any(|layer| layer.name.contains("cloud"));
        let has_mountain_layers = self
            .parallax_layers
            .iter()
            .any(|layer| layer.name.contains("mount"));
        if !has_cloud_layer {
            draw_clouds(ctx, w, h, world_offset, parallax, daylight);
        }
        if !has_mountain_layers {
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
        }
        if !self.parallax_layers.is_empty() {
            let local_biome = world::biome_weights(
                config.world.seed,
                world_offset,
                effective_biome_scale(config),
            );
            let forest_weight = local_biome.forest as f64 + local_biome.plains as f64 * 0.22;
            let rocky_weight = local_biome.hills as f64 * 0.55 + local_biome.mountains as f64;
            draw_parallax_layers(
                ctx,
                w,
                h,
                world_offset,
                parallax,
                forest_weight,
                rocky_weight,
                false,
                &self.parallax_layers,
            );
        }
        let climate_scale = effective_biome_scale(config);
        draw_biome_hills(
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
            draw_parallax_layers(
                ctx,
                w,
                h,
                world_offset,
                parallax,
                forest_weight,
                rocky_weight,
                true,
                &self.parallax_layers,
            );
        }
        draw_chunk_features(
            ctx,
            w,
            h,
            world_offset,
            config,
            climate_scale,
            scale,
            &self.props,
            daylight,
        );
        draw_ground_and_road(
            ctx,
            w,
            h,
            world_offset,
            config,
            climate_scale,
            scale,
            daylight,
        );
        self.draw_car(ctx, w, h, world_offset, config, scale);
        draw_weather(
            ctx,
            w,
            h,
            self.clock.elapsed,
            &config.environment.weather,
            config.environment.weather_change_minutes,
            self.weather_seed,
            daylight,
            self.clock.distance,
            self.clock.velocity,
            scale,
        );
        draw_color_grade(ctx, w, h, daylight, dawn, phase);
    }

    fn draw_car(
        &self,
        ctx: &Context,
        w: f64,
        h: f64,
        world_offset: f64,
        config: &AppConfig,
        scale: f64,
    ) {
        let anchor = config.car.screen_anchor as f64;
        let drift = (self.clock.elapsed * 0.19).sin() * w * 0.012
            + (self.clock.elapsed * 0.071).sin() * w * 0.006;
        let car_x = w * anchor + drift;
        let camera_x = world_offset + (car_x - w * 0.5) / scale;
        let ground = road_y_at(h, camera_x, config, effective_biome_scale(config), scale);
        let bounce = (self.clock.elapsed * 4.8).sin() * config.car.bob_strength as f64 * scale
            + (self.clock.elapsed * 1.65).sin() * 2.5 * scale;
        let car_w = 230.0 * scale;
        let car_h = 104.0 * scale;
        let car_y = ground - car_h * 0.42 - 12.0 * scale + bounce;

        if let Some(sprite) = self.cars.get(self.active_car) {
            let iw = sprite.image.width() as f64;
            let ih = sprite.image.height() as f64;
            let fit = (car_w / iw).min(car_h / ih);
            let draw_w = iw * fit;
            let draw_h = ih * fit;
            let _ = ctx.save();
            ctx.translate(car_x, car_y - draw_h * 0.5);
            if config.car.direction < 0 {
                ctx.scale(-1.0, 1.0);
            }
            ctx.translate(-draw_w * 0.5, 0.0);
            ctx.scale(fit, fit);
            let _ = ctx.set_source_surface(&sprite.image, 0.0, 0.0);
            ctx.source().set_filter(Filter::Nearest);
            let _ = ctx.paint();
            let _ = ctx.restore();
        } else {
            draw_vector_car(
                ctx,
                car_x,
                car_y,
                scale,
                config.car.direction < 0,
                self.clock.elapsed,
            );
        }
    }
}

fn resolve_asset_path(path: &Path) -> PathBuf {
    if path.is_absolute() || path.exists() {
        return path.to_path_buf();
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
}

fn effective_biome_scale(config: &AppConfig) -> f32 {
    let transition = config.world.transition_width.max(32.0);
    (config.world.biome_scale * (650.0 / transition)).clamp(0.00001, 0.01)
}

fn car_speed_multiplier(png: &Path) -> Option<f32> {
    let sidecar = png.with_extension("toml");
    let source = std::fs::read_to_string(sidecar).ok()?;
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Meta {
        speed_multiplier: f32,
    }
    toml::from_str::<Meta>(&source).ok().map(|m| {
        if m.speed_multiplier == 0.0 {
            1.0
        } else {
            m.speed_multiplier
        }
    })
}

fn gaussian_cycle(phase: f32, center: f32, width: f32) -> f32 {
    let d = (phase - center).abs().min(1.0 - (phase - center).abs());
    (-(d * d) / (2.0 * width * width)).exp()
}

fn mix(a: (f64, f64, f64), b: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
    )
}

fn set_rgb(ctx: &Context, rgb: (f64, f64, f64)) {
    ctx.set_source_rgb(rgb.0, rgb.1, rgb.2);
}

fn draw_sky(ctx: &Context, w: f64, h: f64, phase: f32, daylight: f32, dawn: f32, elapsed: f64) {
    let day_top = (0.25, 0.55, 0.79);
    let day_horizon = (0.68, 0.82, 0.90);
    let night_top = (0.012, 0.025, 0.085);
    let night_horizon = (0.11, 0.15, 0.26);
    let dusk_top = (0.38, 0.25, 0.43);
    let dusk_horizon = (0.96, 0.42, 0.22);
    let mut top = mix(night_top, day_top, daylight as f64);
    let mut horizon = mix(night_horizon, day_horizon, daylight as f64);
    top = mix(top, dusk_top, dawn as f64 * 0.78);
    horizon = mix(horizon, dusk_horizon, dawn as f64 * 0.9);

    let gradient = LinearGradient::new(0.0, 0.0, 0.0, h * 0.72);
    gradient.add_color_stop_rgb(0.0, top.0, top.1, top.2);
    gradient.add_color_stop_rgb(1.0, horizon.0, horizon.1, horizon.2);
    let _ = ctx.set_source(&gradient);
    let _ = ctx.rectangle(0.0, 0.0, w, h);
    let _ = ctx.fill();

    let sun_y_factor = (((phase - 0.5) * std::f32::consts::TAU).cos() * 0.5 + 0.5) as f64;
    let sun_x = w * (0.15 + 0.70 * (phase as f64));
    let sun_y = h * 0.52 - sun_y_factor * h * 0.39;
    if daylight > 0.02 {
        ctx.set_source_rgba(
            1.0,
            0.75 + 0.15 * dawn as f64,
            0.43,
            0.10 + 0.12 * daylight as f64,
        );
        let _ = ctx.arc(sun_x, sun_y, h * 0.105, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        ctx.set_source_rgba(1.0, 0.82, 0.59, 0.96);
        let _ = ctx.arc(sun_x, sun_y, h * 0.047, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
    } else {
        let moon_x = w * 0.78;
        let moon_y = h * 0.20 + (elapsed * 0.025).sin() * h * 0.025;
        ctx.set_source_rgba(0.84, 0.88, 1.0, 0.11);
        let _ = ctx.arc(moon_x, moon_y, h * 0.065, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        ctx.set_source_rgba(0.91, 0.93, 1.0, 0.94);
        let _ = ctx.arc(moon_x, moon_y, h * 0.027, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        for i in 0..85 {
            let x = fract(i as f64 * 0.61803398875 + 0.13) * w;
            let y = fract(i as f64 * 0.37139067635 + 0.27) * h * 0.48;
            let blink = 0.45 + 0.45 * ((elapsed * (0.7 + i as f64 * 0.009) + i as f64).sin().abs());
            ctx.set_source_rgba(0.83, 0.89, 1.0, blink * (1.0 - daylight as f64));
            let r = if i % 9 == 0 { 1.8 } else { 1.0 };
            let _ = ctx.arc(x, y, r, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
    }
}

fn draw_clouds(ctx: &Context, w: f64, h: f64, distance: f64, parallax: f64, daylight: f32) {
    let alpha = 0.10 + daylight as f64 * 0.34;
    let cloud_rgb = mix((0.20, 0.24, 0.39), (0.93, 0.96, 0.98), daylight as f64);
    for i in 0..11 {
        let base = i as f64 * (w / 8.0) + (distance * 0.08 * parallax);
        let x = (base.rem_euclid(w + 440.0)) - 220.0;
        let y = h * (0.13 + fract(i as f64 * 0.341) * 0.25);
        let width = w * (0.055 + fract(i as f64 * 0.783) * 0.045);
        let height = width * 0.24;
        ctx.set_source_rgba(cloud_rgb.0, cloud_rgb.1, cloud_rgb.2, alpha);
        let _ = ctx.arc(x, y, height, std::f64::consts::PI, 0.0);
        let _ = ctx.arc(
            x + width * 0.25,
            y - height * 0.55,
            height * 1.15,
            std::f64::consts::PI,
            0.0,
        );
        let _ = ctx.arc(
            x + width * 0.56,
            y - height * 0.25,
            height * 0.95,
            std::f64::consts::PI,
            0.0,
        );
        let _ = ctx.arc(x + width, y, height * 0.80, std::f64::consts::PI, 0.0);
        let _ = ctx.close_path();
        let _ = ctx.fill();
    }
}

fn draw_mountain_layer(
    ctx: &Context,
    w: f64,
    h: f64,
    distance: f64,
    parallax: f64,
    seed: u64,
    factor: f64,
    layer: f64,
    daylight: f32,
) {
    // More samples and several noise frequencies create a less uniform skyline.
    let horizon = h * (0.585 + layer * 0.078);
    let step_count = 220usize;
    let mut ridge = Vec::with_capacity(step_count + 1);
    for i in 0..=step_count {
        let x = i as f64 * w / step_count as f64;
        let wx = (x + distance * factor * parallax) * 0.00145;
        let broad = world::value_noise(seed ^ 0x713A, wx * 0.52) as f64;
        let medium = world::value_noise(seed ^ 0xFEED, wx * 1.55) as f64;
        let detail = world::value_noise(seed ^ 0x91C7, wx * 4.2) as f64;
        let ridge_noise = 1.0 - world::value_noise(seed ^ 0x44A1, wx * 2.1).abs() as f64;
        let peak = 0.045
            + broad.abs() * 0.105
            + medium.abs() * 0.055
            + detail.abs() * 0.018
            + ridge_noise * 0.022;
        let y = horizon - peak * h * (0.88 + layer * 0.42);
        ridge.push((x.min(w), y));
    }

    let (night_top, night_base, day_top, day_base) = if layer < 0.5 {
        (
            (0.075, 0.105, 0.19),
            (0.025, 0.045, 0.105),
            (0.48, 0.59, 0.67),
            (0.22, 0.34, 0.46),
        )
    } else {
        (
            (0.055, 0.095, 0.13),
            (0.018, 0.042, 0.075),
            (0.39, 0.53, 0.53),
            (0.16, 0.31, 0.34),
        )
    };
    let top = mix(night_top, day_top, daylight as f64);
    let base = mix(night_base, day_base, daylight as f64);
    let gradient = LinearGradient::new(0.0, horizon - h * 0.25, 0.0, h * 0.94);
    gradient.add_color_stop_rgb(0.0, top.0, top.1, top.2);
    gradient.add_color_stop_rgb(1.0, base.0, base.1, base.2);
    let _ = ctx.set_source(&gradient);
    ctx.move_to(0.0, h);
    if let Some((x, y)) = ridge.first() {
        ctx.line_to(*x, *y);
    }
    for &(x, y) in ridge.iter().skip(1) {
        ctx.line_to(x, y);
    }
    ctx.line_to(w, h);
    ctx.close_path();
    let _ = ctx.fill();

    // Faceted light/shadow planes follow the mountain silhouette instead of
    // making the entire range a single flat polygon.
    for pair in ridge.windows(2).step_by(2) {
        let (x0, y0) = pair[0];
        let (x1, y1) = pair[1];
        let xm = (x0 + x1) * 0.5;
        let ym = (y0 + y1) * 0.5 + (horizon - (y0 + y1) * 0.5) * 0.30;
        let shade = 0.025
            + (world::value_noise(seed ^ 0xA77A, (x0 + distance * factor) * 0.003).abs() as f64)
                * 0.035;
        ctx.set_source_rgba(
            0.015,
            0.035,
            0.075,
            shade * (0.65 + (1.0 - daylight as f64) * 0.65),
        );
        ctx.move_to(x0, y0);
        ctx.line_to(xm, ym);
        ctx.line_to(x1, y1);
        ctx.close_path();
        let _ = ctx.fill();

        if layer < 0.5 {
            let snow = (0.10 + daylight as f64 * 0.34).clamp(0.0, 0.48);
            let peak_y = y0.min(y1);
            if peak_y < horizon - h * 0.13 {
                ctx.set_source_rgba(0.82, 0.88, 0.91, snow);
                ctx.move_to(x0, y0 + h * 0.012);
                ctx.line_to(xm, peak_y + h * 0.020);
                ctx.line_to(x1, y1 + h * 0.014);
                ctx.line_to(xm, ym - h * 0.018);
                ctx.close_path();
                let _ = ctx.fill();
            }
        }
    }

    // Atmospheric haze separates distant ranges from the nearer silhouette.
    if layer < 0.5 {
        let haze = LinearGradient::new(0.0, horizon - h * 0.10, 0.0, horizon + h * 0.10);
        haze.add_color_stop_rgba(0.0, 0.63, 0.73, 0.79, 0.0);
        haze.add_color_stop_rgba(1.0, 0.63, 0.73, 0.79, 0.10 + daylight as f64 * 0.08);
        let _ = ctx.set_source(&haze);
        ctx.rectangle(0.0, horizon - h * 0.10, w, h * 0.20);
        let _ = ctx.fill();
    }
}
fn draw_biome_hills(
    ctx: &Context,
    w: f64,
    h: f64,
    distance: f64,
    seed: u64,
    biome_scale: f32,
    scale: f64,
    daylight: f32,
) {
    let base_y = h * 0.70;
    let step = (w / 150.0).max(5.0);
    let mut points = Vec::new();
    for i in 0..=150 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        let weights = world::biome_weights(seed, wx, biome_scale);
        let elevation = world::terrain_height(seed, wx, biome_scale) as f64;
        let color = mix((0.035, 0.12, 0.105), (0.20, 0.39, 0.29), daylight as f64);
        let ridge = base_y
            - elevation * scale * 0.20
            - (weights.mountains as f64 * 22.0 + weights.hills as f64 * 8.0) * scale;
        points.push((x.min(w), ridge, color));
    }
    if let Some(first) = points.first() {
        set_rgb(ctx, first.2);
        ctx.move_to(0.0, h);
        ctx.line_to(first.0, first.1);
        for p in points.iter().skip(1) {
            ctx.line_to(p.0, p.1);
        }
        ctx.line_to(w, h);
        ctx.close_path();
        let _ = ctx.fill();
    }
}

fn draw_chunk_features(
    ctx: &Context,
    w: f64,
    h: f64,
    distance: f64,
    config: &AppConfig,
    biome_scale: f32,
    scale: f64,
    props: &PropBank,
    daylight: f32,
) {
    let chunk_width = config.world.chunk_width.max(1.0) as f64;
    let camera_index = (distance / chunk_width).floor() as i64;
    let half_world = w / scale * 0.72;
    let first = ((distance - half_world) / chunk_width).floor() as i64 - 1;
    let last = ((distance + half_world) / chunk_width).ceil() as i64 + 1;
    for index in first.max(camera_index - 8)..=last.min(camera_index + 8) {
        let chunk = world::generate_chunk(
            config.world.seed,
            index,
            config.world.chunk_width,
            biome_scale,
        );
        for feature in chunk.features {
            let (local_x, depth) = match &feature {
                Feature::Tree { x, .. } => (*x as f64, 0.83),
                Feature::Rock { x, .. } => (*x as f64, 0.91),
                Feature::Bush { x, .. } => (*x as f64, 0.96),
                Feature::Lamp { x } => (*x as f64, 0.90),
            };
            let world_x = index as f64 * chunk_width + local_x;
            let screen_x = w * 0.5 + (world_x - distance) * scale * depth;
            if screen_x < -240.0 * scale || screen_x > w + 240.0 * scale {
                continue;
            }
            let terrain_world_x = distance + (screen_x - w * 0.5) / scale;
            let ground_y = h * 0.70
                - world::terrain_height(config.world.seed, terrain_world_x, biome_scale) as f64
                    * scale
                    * 0.20;
            match feature {
                Feature::Tree {
                    height,
                    variant,
                    broadleaf,
                    ..
                } => {
                    if !draw_prop_sprite(
                        ctx,
                        &props.trees,
                        variant,
                        screen_x,
                        ground_y,
                        height as f64 * scale * depth,
                    ) {
                        draw_tree(
                            ctx,
                            screen_x,
                            ground_y,
                            height as f64 * scale * depth,
                            variant,
                            broadleaf,
                            daylight,
                        );
                    }
                }
                Feature::Rock {
                    scale: s, variant, ..
                } => {
                    if !draw_prop_sprite(
                        ctx,
                        &props.rocks,
                        variant,
                        screen_x,
                        ground_y,
                        24.0 * s as f64 * scale,
                    ) {
                        draw_rock(
                            ctx,
                            screen_x,
                            ground_y,
                            28.0 * s as f64 * scale,
                            variant,
                            daylight,
                        );
                    }
                }
                Feature::Bush { scale: s, .. } => {
                    if !draw_prop_sprite(
                        ctx,
                        &props.bushes,
                        ((world_x.to_bits() ^ (world_x.to_bits() >> 32)) % 16) as u8,
                        screen_x,
                        ground_y,
                        26.0 * s as f64 * scale,
                    ) {
                        draw_bush(ctx, screen_x, ground_y, 31.0 * s as f64 * scale, daylight);
                    }
                }
                Feature::Lamp { .. } => {
                    if !draw_prop_sprite(ctx, &props.lamps, 0, screen_x, ground_y, 145.0 * scale) {
                        draw_lamp(ctx, screen_x, ground_y, scale, daylight);
                    }
                }
            }
        }
    }
}

fn draw_tree(
    ctx: &Context,
    x: f64,
    ground: f64,
    height: f64,
    variant: u8,
    broadleaf: bool,
    daylight: f32,
) {
    let height = height.clamp(34.0, 360.0);
    let width = height * if broadleaf { 0.76 } else { 0.62 };
    let trunk_dark = mix((0.055, 0.043, 0.038), (0.17, 0.105, 0.065), daylight as f64);
    let trunk_light = mix((0.12, 0.085, 0.055), (0.39, 0.26, 0.13), daylight as f64);

    // Tapered trunk with a lit edge and two visible branch forks.
    set_rgb(ctx, trunk_dark);
    ctx.move_to(x - width * 0.045, ground);
    ctx.line_to(x - width * 0.065, ground - height * 0.54);
    ctx.line_to(x - width * 0.025, ground - height * 0.77);
    ctx.line_to(x + width * 0.045, ground - height * 0.76);
    ctx.line_to(x + width * 0.075, ground);
    ctx.close_path();
    let _ = ctx.fill();
    set_rgb(ctx, trunk_light);
    ctx.set_line_width((width * 0.018).max(1.0));
    ctx.move_to(x - width * 0.012, ground - height * 0.07);
    ctx.line_to(x - width * 0.018, ground - height * 0.65);
    let _ = ctx.stroke();
    ctx.set_line_width((width * 0.022).max(1.0));
    ctx.move_to(x, ground - height * 0.39);
    ctx.line_to(x - width * 0.22, ground - height * 0.57);
    ctx.move_to(x + width * 0.015, ground - height * 0.48);
    ctx.line_to(x + width * 0.20, ground - height * 0.62);
    let _ = ctx.stroke();

    let palette = match variant % 4 {
        0 => (
            (0.018, 0.10, 0.065),
            (0.055, 0.24, 0.125),
            (0.20, 0.39, 0.19),
        ),
        1 => (
            (0.025, 0.13, 0.075),
            (0.075, 0.28, 0.13),
            (0.28, 0.43, 0.19),
        ),
        2 => ((0.025, 0.105, 0.09), (0.07, 0.24, 0.18), (0.21, 0.39, 0.29)),
        _ => ((0.04, 0.12, 0.07), (0.11, 0.29, 0.13), (0.32, 0.42, 0.18)),
    };
    let shadow = mix(
        (palette.0.0 * 0.48, palette.0.1 * 0.55, palette.0.2 * 0.62),
        palette.0,
        daylight as f64,
    );
    let mid = mix(
        (palette.1.0 * 0.52, palette.1.1 * 0.62, palette.1.2 * 0.68),
        palette.1,
        daylight as f64,
    );
    let highlight = mix(palette.1, palette.2, daylight as f64);

    if broadleaf {
        // Dense overlapping canopy masses, with a darker underside and separate lit clusters.
        for (dx, dy, rx, ry) in [
            (-0.25, -0.58, 0.23, 0.19),
            (0.02, -0.72, 0.28, 0.23),
            (0.28, -0.59, 0.23, 0.19),
            (-0.10, -0.42, 0.24, 0.17),
            (0.18, -0.40, 0.23, 0.17),
            (0.0, -0.54, 0.30, 0.22),
        ] {
            set_rgb(ctx, shadow);
            let _ = ctx.save();
            ctx.translate(x + dx * width, ground + dy * height);
            ctx.scale(width * rx, height * ry);
            let _ = ctx.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            let _ = ctx.restore();
        }
        for (dx, dy, rx, ry) in [
            (-0.24, -0.66, 0.16, 0.14),
            (-0.02, -0.78, 0.18, 0.15),
            (0.20, -0.66, 0.16, 0.13),
            (0.10, -0.49, 0.17, 0.12),
            (-0.16, -0.48, 0.15, 0.12),
        ] {
            set_rgb(ctx, mid);
            let _ = ctx.save();
            ctx.translate(x + dx * width, ground + dy * height);
            ctx.scale(width * rx, height * ry);
            let _ = ctx.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            let _ = ctx.restore();
        }
        // Small irregular leaf highlights make the crown read as foliage rather than bubbles.
        ctx.set_source_rgba(
            highlight.0,
            highlight.1,
            highlight.2,
            0.23 + daylight as f64 * 0.28,
        );
        for i in 0..13 {
            let j = i as f64;
            let dx = (j * 0.61803398875).fract() * 0.50 - 0.25;
            let dy = 0.44 + (j * 0.37139067635).fract() * 0.29;
            let r = width * (0.018 + (j * 0.17).fract() * 0.020);
            let _ = ctx.arc(
                x + dx * width,
                ground - dy * height,
                r,
                0.0,
                std::f64::consts::TAU,
            );
            let _ = ctx.fill();
        }
    } else {
        // Layered fir silhouette. Each bough has a shadow half and a lit half.
        for level in 0..6 {
            let f = level as f64 / 6.0;
            let top_y = ground - height * (0.87 - f * 0.105);
            let base_y = ground - height * (0.62 - f * 0.105);
            let half = width * (0.22 + f * 0.045);
            set_rgb(ctx, shadow);
            ctx.move_to(x, top_y);
            ctx.line_to(x - half, base_y);
            ctx.line_to(x + half * 0.92, base_y);
            ctx.close_path();
            let _ = ctx.fill();
            set_rgb(ctx, mid);
            ctx.move_to(x, top_y + height * 0.025);
            ctx.line_to(x - half * 0.78, base_y - height * 0.018);
            ctx.line_to(x + width * 0.018, base_y - height * 0.018);
            ctx.close_path();
            let _ = ctx.fill();
            ctx.set_source_rgba(
                highlight.0,
                highlight.1,
                highlight.2,
                0.12 + daylight as f64 * 0.17,
            );
            ctx.move_to(x - width * 0.018, top_y + height * 0.07);
            ctx.line_to(x - half * 0.57, base_y - height * 0.04);
            ctx.line_to(x - half * 0.32, base_y - height * 0.065);
            ctx.close_path();
            let _ = ctx.fill();
        }
    }
}
fn draw_rock(ctx: &Context, x: f64, ground: f64, size: f64, variant: u8, daylight: f32) {
    let w = size * (1.1 + (variant % 3) as f64 * 0.12);
    let h = size * (0.55 + (variant % 2) as f64 * 0.15);
    let color = mix((0.12, 0.16, 0.19), (0.39, 0.43, 0.43), daylight as f64);
    set_rgb(ctx, color);
    ctx.move_to(x - w * 0.56, ground);
    ctx.line_to(x - w * 0.42, ground - h * 0.70);
    ctx.line_to(x - w * 0.08, ground - h * 1.05);
    ctx.line_to(x + w * 0.28, ground - h * 0.92);
    ctx.line_to(x + w * 0.58, ground - h * 0.37);
    ctx.line_to(x + w * 0.50, ground);
    ctx.close_path();
    let _ = ctx.fill();
    ctx.set_source_rgba(0.78, 0.82, 0.80, 0.20 + daylight as f64 * 0.19);
    ctx.move_to(x - w * 0.36, ground - h * 0.62);
    ctx.line_to(x - w * 0.08, ground - h * 0.98);
    ctx.line_to(x + w * 0.03, ground - h * 0.50);
    ctx.close_path();
    let _ = ctx.fill();
}

fn draw_bush(ctx: &Context, x: f64, ground: f64, size: f64, daylight: f32) {
    let color = mix((0.025, 0.12, 0.09), (0.13, 0.31, 0.15), daylight as f64);
    set_rgb(ctx, color);
    for (dx, dy, r) in [
        (-0.35, -0.18, 0.37),
        (0.0, -0.28, 0.49),
        (0.34, -0.17, 0.35),
    ] {
        let _ = ctx.arc(
            x + dx * size,
            ground + dy * size,
            r * size,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = ctx.fill();
    }
}

fn draw_lamp(ctx: &Context, x: f64, ground: f64, scale: f64, daylight: f32) {
    let height = 145.0 * scale;
    ctx.set_source_rgb(0.16, 0.17, 0.18);
    ctx.set_line_width(3.0 * scale);
    ctx.move_to(x, ground);
    ctx.line_to(x, ground - height);
    ctx.line_to(x + 19.0 * scale, ground - height);
    let _ = ctx.stroke();
    let glow = 1.0 - daylight as f64;
    ctx.set_source_rgba(1.0, 0.78, 0.42, 0.12 * glow);
    let _ = ctx.arc(
        x + 18.0 * scale,
        ground - height,
        28.0 * scale,
        0.0,
        std::f64::consts::TAU,
    );
    let _ = ctx.fill();
    ctx.set_source_rgba(1.0, 0.88, 0.61, 0.9);
    ctx.rectangle(
        x + 12.0 * scale,
        ground - height - 3.0 * scale,
        11.0 * scale,
        5.0 * scale,
    );
    let _ = ctx.fill();
}

fn road_y_at(h: f64, world_x: f64, config: &AppConfig, biome_scale: f32, scale: f64) -> f64 {
    h * 0.805 - world::terrain_height(config.world.seed, world_x, biome_scale) as f64 * scale * 0.34
}

fn draw_ground_and_road(
    ctx: &Context,
    w: f64,
    h: f64,
    distance: f64,
    config: &AppConfig,
    biome_scale: f32,
    scale: f64,
    daylight: f32,
) {
    let step = (w / 160.0).max(5.0);
    let grass = mix((0.025, 0.085, 0.075), (0.19, 0.34, 0.16), daylight as f64);
    let shoulder = mix((0.055, 0.085, 0.075), (0.38, 0.35, 0.22), daylight as f64);
    let asphalt = mix((0.035, 0.043, 0.06), (0.15, 0.16, 0.17), daylight as f64);
    set_rgb(ctx, grass);
    ctx.move_to(0.0, h);
    for i in 0..=160 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(
            x.min(w),
            road_y_at(h, wx, config, biome_scale, scale) - 12.0 * scale,
        );
    }
    ctx.line_to(w, h);
    ctx.close_path();
    let _ = ctx.fill();

    // Thin grass blades and stones in the foreground add visual texture without bitmap tiling.
    for i in 0..160 {
        let x = i as f64 * step + fract(i as f64 * 0.618) * step;
        let wx = distance + (x - w * 0.5) / scale;
        let y = road_y_at(h, wx, config, biome_scale, scale)
            - (15.0 + fract(i as f64 * 0.371) * 25.0) * scale;
        ctx.set_source_rgba(0.65, 0.73, 0.42, 0.12 + daylight as f64 * 0.16);
        ctx.set_line_width(1.0 * scale);
        ctx.move_to(x, y);
        ctx.line_to(x - 3.0 * scale, y - 5.0 * scale);
        let _ = ctx.stroke();
    }

    // Road shoulder.
    ctx.set_source_rgb(shoulder.0, shoulder.1, shoulder.2);
    ctx.move_to(0.0, h);
    for i in 0..=160 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(
            x.min(w),
            road_y_at(h, wx, config, biome_scale, scale) - 7.0 * scale,
        );
    }
    for i in (0..=160).rev() {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(
            x.min(w),
            road_y_at(h, wx, config, biome_scale, scale) + 10.0 * scale,
        );
    }
    ctx.close_path();
    let _ = ctx.fill();

    // Asphalt follows the same absolute-coordinate spline across every chunk boundary.
    set_rgb(ctx, asphalt);
    ctx.move_to(0.0, h);
    for i in 0..=160 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale));
    }
    for i in (0..=160).rev() {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(
            x.min(w),
            road_y_at(h, wx, config, biome_scale, scale) + 88.0 * scale,
        );
    }
    ctx.close_path();
    let _ = ctx.fill();
    // Fine road grain sampled from absolute world coordinates.
    let grain_step = (w / 190.0).max(4.0);
    for i in 0..190 {
        let x = i as f64 * grain_step + fract(i as f64 * 0.754877666) * grain_step;
        let wx = distance + (x - w * 0.5) / scale;
        let n = world::value_noise(config.world.seed ^ 0xD4A7, wx * 0.071) as f64;
        let y_offset = 15.0 + fract((wx * 0.037).abs() + n * 0.7) * 67.0;
        let y = road_y_at(h, wx, config, biome_scale, scale) + y_offset * scale;
        if n > 0.12 {
            ctx.set_source_rgba(0.78, 0.80, 0.76, 0.10 + daylight as f64 * 0.10);
        } else {
            ctx.set_source_rgba(0.015, 0.022, 0.030, 0.18);
        }
        let dot = (0.7 + n.abs() * 1.3) * scale;
        ctx.rectangle(x, y, dot, (dot * 0.65).max(0.5));
        let _ = ctx.fill();
    }
    // Road edge lines and moving center dashes.
    ctx.set_source_rgba(0.84, 0.82, 0.69, 0.65 + daylight as f64 * 0.25);
    ctx.set_line_width(2.0 * scale);
    for side in [0.0, 88.0 * scale] {
        ctx.move_to(
            0.0,
            road_y_at(h, distance - w * 0.5 / scale, config, biome_scale, scale) + side,
        );
        for i in 1..=160 {
            let x = i as f64 * step;
            let wx = distance + (x - w * 0.5) / scale;
            ctx.line_to(
                x.min(w),
                road_y_at(h, wx, config, biome_scale, scale) + side,
            );
        }
        let _ = ctx.stroke();
    }
    ctx.set_source_rgba(0.94, 0.86, 0.63, 0.83);
    ctx.set_line_width(3.2 * scale);
    let dash_phase = (distance * scale).rem_euclid(128.0 * scale);
    for i in -1..((w / (128.0 * scale)).ceil() as i32 + 2) {
        let x = i as f64 * 128.0 * scale - dash_phase;
        let middle_x = x + 28.0 * scale;
        let world_x = distance + (middle_x - w * 0.5) / scale;
        let center_y = road_y_at(h, world_x, config, biome_scale, scale) + 44.0 * scale;
        ctx.move_to(x, center_y);
        ctx.line_to(x + 56.0 * scale, center_y);
        let _ = ctx.stroke();
    }
}

fn draw_vector_car(ctx: &Context, x: f64, y: f64, scale: f64, reverse: bool, elapsed: f64) {
    let _ = ctx.save();
    if reverse {
        ctx.translate(x, 0.0);
        ctx.scale(-1.0, 1.0);
    }
    let x = if reverse { 0.0 } else { x };
    let body_w = 216.0 * scale;
    let body_h = 50.0 * scale;
    let wheel_r = 20.0 * scale;
    // Ground shadow.
    ctx.set_source_rgba(0.0, 0.0, 0.0, 0.34);
    let _ = ctx.arc(
        x + 4.0 * scale,
        y + 36.0 * scale,
        99.0 * scale,
        std::f64::consts::PI,
        0.0,
    );
    ctx.set_line_width(8.0 * scale);
    let _ = ctx.stroke();
    // Bodywork.
    ctx.set_source_rgb(0.60, 0.12, 0.105);
    ctx.move_to(x - body_w * 0.52, y + 20.0 * scale);
    ctx.line_to(x - body_w * 0.43, y - 10.0 * scale);
    ctx.line_to(x - body_w * 0.20, y - 18.0 * scale);
    ctx.line_to(x - body_w * 0.05, y - 49.0 * scale);
    ctx.line_to(x + body_w * 0.27, y - 49.0 * scale);
    ctx.line_to(x + body_w * 0.41, y - 11.0 * scale);
    ctx.line_to(x + body_w * 0.51, y + 3.0 * scale);
    ctx.line_to(x + body_w * 0.49, y + 20.0 * scale);
    ctx.close_path();
    let _ = ctx.fill();
    ctx.set_source_rgb(0.88, 0.22, 0.16);
    ctx.rectangle(
        x - body_w * 0.48,
        y - 7.0 * scale,
        body_w * 0.93,
        18.0 * scale,
    );
    let _ = ctx.fill();
    // Windows.
    ctx.set_source_rgb(0.12, 0.22, 0.27);
    ctx.move_to(x - body_w * 0.17, y - 20.0 * scale);
    ctx.line_to(x - body_w * 0.045, y - 45.0 * scale);
    ctx.line_to(x + body_w * 0.12, y - 45.0 * scale);
    ctx.line_to(x + body_w * 0.23, y - 20.0 * scale);
    ctx.close_path();
    let _ = ctx.fill();
    // Wheels and hubs.
    for wx in [x - body_w * 0.31, x + body_w * 0.31] {
        ctx.set_source_rgb(0.025, 0.028, 0.035);
        let _ = ctx.arc(wx, y + 18.0 * scale, wheel_r, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        ctx.set_source_rgb(0.54, 0.59, 0.61);
        let _ = ctx.arc(
            wx,
            y + 18.0 * scale,
            wheel_r * 0.48,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = ctx.fill();
        ctx.set_source_rgb(0.18, 0.20, 0.22);
        let _ = ctx.arc(
            wx,
            y + 18.0 * scale,
            wheel_r * 0.20,
            0.0,
            std::f64::consts::TAU,
        );
        let _ = ctx.fill();
    }
    // Headlamp and rear lamp.
    ctx.set_source_rgba(1.0, 0.88, 0.57, 0.95);
    ctx.rectangle(x + body_w * 0.43, y - 1.0 * scale, 8.0 * scale, 9.0 * scale);
    let _ = ctx.fill();
    ctx.set_source_rgb(0.92, 0.10, 0.08);
    ctx.rectangle(x - body_w * 0.51, y - 1.0 * scale, 7.0 * scale, 9.0 * scale);
    let _ = ctx.fill();
    // Small suspension movement detail.
    ctx.set_source_rgba(0.12, 0.06, 0.05, 0.25 + 0.12 * (elapsed * 3.0).sin().abs());
    ctx.set_line_width(2.0 * scale);
    ctx.move_to(x - 52.0 * scale, y + 9.0 * scale);
    ctx.line_to(x + 50.0 * scale, y + 9.0 * scale);
    let _ = ctx.stroke();
    let _ = ctx.restore();
}

fn draw_weather(
    ctx: &Context,
    w: f64,
    h: f64,
    elapsed: f64,
    weather: &str,
    change_minutes: f32,
    seed: u64,
    daylight: f32,
    distance: f64,
    world_velocity: f64,
    render_scale: f64,
) {
    let kind = if weather == "auto" {
        let period = (change_minutes.max(0.5) * 60.0) as f64;
        let phase = (elapsed / period).floor() as u64;
        match hash64(seed ^ phase) % 100 {
            0..=48 => "clear",
            49..=69 => "rain",
            70..=81 => "fog",
            82..=93 => "snow",
            _ => "storm",
        }
    } else {
        weather
    };

    // Signed camera travel produces the correct opposite-direction wind for
    // both left- and right-driving modes. Weather is no longer screen-static.
    let road_drift = -distance * render_scale * 0.38;
    let natural_gust = (elapsed * 0.11).sin() * 26.0 + (elapsed * 0.037).sin() * 13.0;
    let air_velocity_x = -world_velocity * render_scale * 1.05 + natural_gust;

    match kind {
        "rain" | "storm" => {
            let storm = kind == "storm";
            let density = if storm { 360 } else { 235 };
            let fall_speed = if storm { 710.0 } else { 485.0 };
            let streak = if storm { 33.0 } else { 25.0 };
            let alpha = if storm { 0.43 } else { 0.34 };
            ctx.set_source_rgba(0.67, 0.80, 0.94, alpha);
            ctx.set_line_width(if storm { 1.75 } else { 1.45 });
            for i in 0..density {
                let n = i as f64;
                let base_x = fract(n * 0.754877666 + 0.173) * w;
                let base_y = fract(n * 0.569840291 + 0.391) * h;
                let sway = (elapsed * (0.8 + fract(n * 0.13) * 0.7) + n).sin() * 5.0;
                let x = (base_x + road_drift + elapsed * natural_gust * 0.55 + sway).rem_euclid(w);
                let y = (base_y + elapsed * fall_speed).rem_euclid(h);
                let segment_time = streak / fall_speed;
                let dx = air_velocity_x * segment_time;
                ctx.move_to(x, y);
                ctx.line_to(x + dx, y + streak);
                let _ = ctx.stroke();
            }
            // A subtle wet-air veil gives rain depth without washing out the scene.
            let veil = LinearGradient::new(0.0, 0.0, 0.0, h);
            veil.add_color_stop_rgba(0.0, 0.56, 0.68, 0.80, if storm { 0.055 } else { 0.025 });
            veil.add_color_stop_rgba(1.0, 0.22, 0.31, 0.42, if storm { 0.10 } else { 0.045 });
            let _ = ctx.set_source(&veil);
            ctx.rectangle(0.0, 0.0, w, h);
            let _ = ctx.fill();
            if storm {
                let flash = (elapsed * 0.43).sin().powi(18).abs() * 0.34;
                if flash > 0.08 {
                    ctx.set_source_rgba(0.76, 0.83, 0.98, flash);
                    let _ = ctx.paint();
                }
            }
        }
        "snow" => {
            for i in 0..220 {
                let n = i as f64;
                let base_x = fract(n * 0.61803398875 + 0.13) * w;
                let base_y = fract(n * 0.38196601125 + 0.27) * h;
                let fall_speed = 28.0 + fract(n * 0.173) * 52.0;
                let sway = (elapsed * (0.42 + fract(n * 0.11)) + n * 1.7).sin()
                    * (8.0 + fract(n * 0.29) * 13.0);
                let gust = (elapsed * 0.09 + n).sin() * 9.0;
                let x = (base_x + road_drift * 0.78 + elapsed * gust + sway).rem_euclid(w);
                let y = (base_y + elapsed * fall_speed).rem_euclid(h);
                let r = 1.0 + fract(n * 0.31) * 2.4;
                let depth_alpha = 0.43 + fract(n * 0.071) * 0.48;
                ctx.set_source_rgba(0.91, 0.96, 1.0, depth_alpha);
                let _ = ctx.arc(x, y, r, 0.0, std::f64::consts::TAU);
                let _ = ctx.fill();
                if r > 2.65 {
                    ctx.set_source_rgba(0.98, 0.99, 1.0, depth_alpha * 0.8);
                    ctx.set_line_width(0.8);
                    ctx.move_to(x - r * 1.5, y);
                    ctx.line_to(x + r * 1.5, y);
                    ctx.move_to(x, y - r * 1.5);
                    ctx.line_to(x, y + r * 1.5);
                    let _ = ctx.stroke();
                }
            }
        }
        "fog" => {
            // Layer several broad, slowly moving banks and a stronger lower haze.
            let fog_shift = (road_drift * 0.12).rem_euclid(w);
            for i in 0..8 {
                let fi = i as f64;
                let y = h * (0.40 + fi * 0.075);
                let band = (elapsed * (0.035 + fi * 0.004) + fi * 1.37).sin().abs();
                let alpha = (0.075 + band * 0.045) * (0.78 + daylight as f64 * 0.22);
                let gradient = LinearGradient::new(-fog_shift, y, w - fog_shift, y + h * 0.045);
                gradient.add_color_stop_rgba(0.0, 0.75, 0.81, 0.86, 0.0);
                gradient.add_color_stop_rgba(0.32, 0.75, 0.81, 0.86, alpha * 0.70);
                gradient.add_color_stop_rgba(0.66, 0.82, 0.86, 0.89, alpha);
                gradient.add_color_stop_rgba(1.0, 0.75, 0.81, 0.86, 0.0);
                let _ = ctx.set_source(&gradient);
                ctx.rectangle(0.0, y - h * 0.025, w, h * 0.13);
                let _ = ctx.fill();
            }
            let lower = LinearGradient::new(0.0, h * 0.52, 0.0, h);
            lower.add_color_stop_rgba(0.0, 0.72, 0.78, 0.83, 0.0);
            lower.add_color_stop_rgba(1.0, 0.72, 0.78, 0.83, 0.19 + daylight as f64 * 0.05);
            let _ = ctx.set_source(&lower);
            ctx.rectangle(0.0, h * 0.52, w, h * 0.48);
            let _ = ctx.fill();
        }
        _ => {}
    }
}
fn draw_color_grade(ctx: &Context, w: f64, h: f64, daylight: f32, dawn: f32, phase: f32) {
    let night = 1.0 - daylight as f64;
    ctx.set_source_rgba(0.035, 0.055, 0.15, night * 0.20);
    ctx.rectangle(0.0, 0.0, w, h);
    let _ = ctx.fill();
    ctx.set_source_rgba(1.0, 0.35, 0.12, dawn as f64 * 0.105);
    ctx.rectangle(0.0, 0.0, w, h);
    let _ = ctx.fill();
    // A soft warm reflection low on the horizon during sunrise/sunset.
    if dawn > 0.01 {
        let gradient = LinearGradient::new(0.0, h * 0.42, 0.0, h * 0.80);
        gradient.add_color_stop_rgba(0.0, 1.0, 0.42, 0.18, 0.0);
        gradient.add_color_stop_rgba(1.0, 1.0, 0.42, 0.18, dawn as f64 * 0.10);
        let _ = ctx.set_source(&gradient);
        ctx.rectangle(0.0, h * 0.42, w, h * 0.38);
        let _ = ctx.fill();
    }
    let _ = phase;
}

fn fract(value: f64) -> f64 {
    value - value.floor()
}

fn hash64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D049BB133111EB);
    x ^ (x >> 31)
}

#[allow(dead_code)]
fn _biome_debug_name(biome: Biome) -> &'static str {
    match biome {
        Biome::Plains => "plains",
        Biome::Forest => "forest",
        Biome::Hills => "hills",
        Biome::Mountains => "mountains",
    }
}

#[cfg(test)]
mod rendering_tests {
    use super::*;
    use gtk4::cairo::Format;

    fn solid_surface(width: i32, height: i32) -> ImageSurface {
        let surface = ImageSurface::create(Format::ARgb32, width, height).unwrap();
        let ctx = Context::new(&surface).unwrap();
        ctx.set_source_rgb(1.0, 0.0, 0.0);
        ctx.paint().unwrap();
        drop(ctx);
        surface
    }

    #[test]
    fn prop_is_scaled_and_bottom_centered() {
        let sprite = solid_surface(2, 2);
        let mut target = ImageSurface::create(Format::ARgb32, 32, 32).unwrap();
        let ctx = Context::new(&target).unwrap();
        assert!(draw_prop_sprite(&ctx, &[sprite], 0, 16.0, 24.0, 12.0));
        drop(ctx);
        let stride = target.stride() as usize;
        let data = target.data().unwrap();
        let alpha = |x: usize, y: usize| data[y * stride + x * 4 + 3];
        assert_eq!(alpha(10, 12), 255);
        assert_eq!(alpha(21, 23), 255);
        assert_eq!(alpha(9, 12), 0);
        assert_eq!(alpha(16, 24), 0);
    }

    #[test]
    fn mirrored_parallax_does_not_jump_at_tile_boundary() {
        let image = ImageSurface::create(Format::ARgb32, 4, 2).unwrap();
        let ctx = Context::new(&image).unwrap();
        ctx.set_source_rgb(1.0, 0.0, 0.0);
        ctx.rectangle(0.0, 0.0, 2.0, 2.0);
        ctx.fill().unwrap();
        ctx.set_source_rgb(0.0, 0.0, 1.0);
        ctx.rectangle(2.0, 0.0, 2.0, 2.0);
        ctx.fill().unwrap();
        drop(ctx);
        let layers = vec![ParallaxLayer {
            name: "clouds".into(),
            image,
            speed: 1.0,
            order: 0,
        }];
        let render = |distance| {
            let mut target = ImageSurface::create(Format::ARgb32, 8, 2).unwrap();
            let ctx = Context::new(&target).unwrap();
            draw_parallax_layers(&ctx, 8.0, 2.0, distance, 1.0, 0.0, 0.0, false, &layers);
            drop(ctx);
            let bytes = target.data().unwrap().to_vec();
            bytes
        };
        // Whole-pixel positions immediately before and after the wrap should have
        // the same one-pixel scrolling relationship as any other adjacent frames.
        let before = render(3.0);
        let after = render(4.0);
        assert_eq!(&before[4..32], &after[..28]);
        let before_pair = render(7.0);
        let after_pair = render(8.0);
        assert_eq!(&before_pair[4..32], &after_pair[..28]);
    }
}
