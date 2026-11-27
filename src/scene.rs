//! Cairo scene renderer and time-based simulation.
//!
//! The renderer intentionally uses absolute world coordinates for terrain and chunk features.
//! This makes chunk joins deterministic and seamless while keeping the car close to its anchor.
use crate::{config::AppConfig, world::{self, Biome, Feature}};
use gtk4::cairo::{Context, Filter, ImageSurface, LinearGradient};
use std::{fs::File, path::{Path, PathBuf}};

#[derive(Debug, Clone)]
pub struct SceneClock {
    pub elapsed: f64,
    pub distance: f64,
    pub day_phase: f32,
}

impl Default for SceneClock {
    fn default() -> Self { Self { elapsed: 0.0, distance: 0.0, day_phase: 0.36 } }
}

struct CarSprite {
    path: PathBuf,
    image: ImageSurface,
    speed_multiplier: f32,
}

pub struct SceneRenderer {
    pub clock: SceneClock,
    cars: Vec<CarSprite>,
    active_car: usize,
    car_change_elapsed: f32,
    weather_seed: u64,
}

impl SceneRenderer {
    pub fn new(config: &AppConfig) -> Self {
        let mut renderer = Self {
            clock: SceneClock { day_phase: config.environment.start_time, ..Default::default() },
            cars: Vec::new(), active_car: 0, car_change_elapsed: 0.0,
            weather_seed: config.world.seed ^ 0xD00D_F00D_2026,
        };
        renderer.reload_car_assets(config);
        renderer
    }

    pub fn reload_car_assets(&mut self, config: &AppConfig) {
        self.cars.clear();
        let mut paths = Vec::<PathBuf>::new();
        let configured = PathBuf::from(&config.car.sprite);
        let configured = resolve_asset_path(&configured);
        if configured.is_file() { paths.push(configured.clone()); }
        let asset_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cars");
        if let Ok(entries) = std::fs::read_dir(asset_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|ext| ext.to_string_lossy().eq_ignore_ascii_case("png")) && path.is_file() {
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
            let Ok(mut file) = File::open(&path) else { continue };
            let Ok(image) = ImageSurface::create_from_png(&mut file) else {
                tracing::warn!(path = %path.display(), "Could not decode car PNG; skipping asset");
                continue;
            };
            if image.width() <= 0 || image.height() <= 0 { continue; }
            let multiplier = car_speed_multiplier(&path)
                .filter(|value| value.is_finite())
                .unwrap_or(1.0)
                .clamp(0.1, 4.0);
            self.cars.push(CarSprite { path, image, speed_multiplier: multiplier });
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
        let speed_factor = self.cars.get(self.active_car).map(|c| c.speed_multiplier).unwrap_or(1.0);
        // Smooth, low-frequency throttle changes keep the horizon from scrolling at a perfectly
        // mechanical rate. The configured speed remains the long-term average.
        let cruise = 1.0
            + 0.17 * (self.clock.elapsed * 0.115).sin()
            + 0.055 * (self.clock.elapsed * 0.047 + 1.3).sin();
        let eased_speed = cruise.clamp(0.72, 1.22);
        self.clock.distance += config.car.speed as f64 * speed_factor as f64
            * eased_speed * dt as f64 * direction;
        if config.environment.day_cycle {
            let cycle = (config.environment.day_length_minutes.max(1.0) * 60.0) as f64;
            self.clock.day_phase = (config.environment.start_time as f64 + self.clock.elapsed / cycle).rem_euclid(1.0) as f32;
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
        draw_clouds(ctx, w, h, world_offset, parallax, daylight);
        draw_mountain_layer(ctx, w, h, world_offset, parallax, config.world.seed, 0.18, 0.0, daylight);
        draw_mountain_layer(ctx, w, h, world_offset, parallax, config.world.seed ^ 0xABCD, 0.34, 1.0, daylight);
        let climate_scale = effective_biome_scale(config);
        draw_biome_hills(ctx, w, h, world_offset, config.world.seed, climate_scale, scale, daylight);
        draw_chunk_features(ctx, w, h, world_offset, config, climate_scale, scale, daylight);
        draw_ground_and_road(ctx, w, h, world_offset, config, climate_scale, scale, daylight);
        self.draw_car(ctx, w, h, world_offset, config, scale);
        draw_weather(ctx, w, h, self.clock.elapsed, &config.environment.weather,
            config.environment.weather_change_minutes, self.weather_seed, daylight);
        draw_color_grade(ctx, w, h, daylight, dawn, phase);
    }

    fn draw_car(&self, ctx: &Context, w: f64, h: f64, world_offset: f64, config: &AppConfig, scale: f64) {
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
            if config.car.direction < 0 {
                ctx.translate(2.0 * car_x, 0.0);
                ctx.scale(-1.0, 1.0);
                let _ = ctx.set_source_surface(&sprite.image, car_x - draw_w * 0.5, car_y - draw_h * 0.5);
            } else {
                let _ = ctx.set_source_surface(&sprite.image, car_x - draw_w * 0.5, car_y - draw_h * 0.5);
            }
            ctx.source().set_filter(Filter::Nearest);
            let _ = ctx.paint();
            let _ = ctx.restore();
        } else {
            draw_vector_car(ctx, car_x, car_y, scale, config.car.direction < 0, self.clock.elapsed);
        }
    }
}

fn resolve_asset_path(path: &Path) -> PathBuf {
    if path.is_absolute() || path.exists() { return path.to_path_buf(); }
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
    struct Meta { speed_multiplier: f32 }
    toml::from_str::<Meta>(&source).ok().map(|m| if m.speed_multiplier == 0.0 { 1.0 } else { m.speed_multiplier })
}

fn gaussian_cycle(phase: f32, center: f32, width: f32) -> f32 {
    let d = (phase - center).abs().min(1.0 - (phase - center).abs());
    (-(d * d) / (2.0 * width * width)).exp()
}

fn mix(a: (f64, f64, f64), b: (f64, f64, f64), t: f64) -> (f64, f64, f64) {
    (a.0 + (b.0-a.0)*t, a.1 + (b.1-a.1)*t, a.2 + (b.2-a.2)*t)
}

fn set_rgb(ctx: &Context, rgb: (f64, f64, f64)) { ctx.set_source_rgb(rgb.0, rgb.1, rgb.2); }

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
        ctx.set_source_rgba(1.0, 0.75 + 0.15 * dawn as f64, 0.43, 0.10 + 0.12 * daylight as f64);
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
        let _ = ctx.arc(x + width * 0.25, y - height * 0.55, height * 1.15, std::f64::consts::PI, 0.0);
        let _ = ctx.arc(x + width * 0.56, y - height * 0.25, height * 0.95, std::f64::consts::PI, 0.0);
        let _ = ctx.arc(x + width, y, height * 0.80, std::f64::consts::PI, 0.0);
        let _ = ctx.close_path();
        let _ = ctx.fill();
    }
}

fn draw_mountain_layer(ctx: &Context, w: f64, h: f64, distance: f64, parallax: f64,
    seed: u64, factor: f64, layer: f64, daylight: f32) {
    let horizon = h * (0.59 + layer * 0.075);
    let col_night = if layer < 0.5 { (0.035, 0.065, 0.13) } else { (0.055, 0.105, 0.15) };
    let col_day = if layer < 0.5 { (0.31, 0.43, 0.54) } else { (0.30, 0.47, 0.48) };
    let color = mix(col_night, col_day, daylight as f64);
    set_rgb(ctx, color);
    let step = (w / 110.0).max(7.0);
    let _ = ctx.new_path();
    ctx.move_to(0.0, h);
    for i in 0..=110 {
        let x = i as f64 * step;
        let wx = (x + distance * factor * parallax) * 0.0018;
        let broad = world::value_noise(seed, wx * 0.7) as f64;
        let detail = world::value_noise(seed ^ 0xFEED, wx * 2.9) as f64;
        let peak = 0.08 + broad.abs() * 0.14 + detail.abs() * 0.05;
        let y = horizon - peak * h * (0.75 + layer * 0.5);
        ctx.line_to(x.min(w), y);
    }
    ctx.line_to(w, h);
    ctx.close_path();
    let _ = ctx.fill();

    // Snow caps / highlighted upper ridges, only visible on the distant mountain layer.
    if layer < 0.5 {
        let snow_alpha = (0.10 + daylight as f64 * 0.35) * (1.0 - layer);
        ctx.set_source_rgba(0.83, 0.88, 0.92, snow_alpha);
        for i in 0..28 {
            let x = (i as f64 * w / 27.0 + distance * factor * parallax).rem_euclid(w + 100.0) - 50.0;
            let ridge = world::value_noise(seed ^ 0xFEED, (x + distance * factor) * 0.005).abs() as f64;
            let y = horizon - h * (0.11 + ridge * 0.12);
            ctx.move_to(x, y + 10.0);
            ctx.line_to(x + 16.0, y - 10.0);
            ctx.line_to(x + 37.0, y + 10.0);
            ctx.close_path();
            let _ = ctx.fill();
        }
    }
}

fn draw_biome_hills(ctx: &Context, w: f64, h: f64, distance: f64, seed: u64,
    biome_scale: f32, scale: f64, daylight: f32) {
    let base_y = h * 0.70;
    let step = (w / 150.0).max(5.0);
    let mut points = Vec::new();
    for i in 0..=150 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        let weights = world::biome_weights(seed, wx, biome_scale);
        let elevation = world::terrain_height(seed, wx, biome_scale) as f64;
        let color = mix((0.035, 0.12, 0.105), (0.20, 0.39, 0.29), daylight as f64);
        let ridge = base_y - elevation * scale * 0.20 - (weights.mountains as f64 * 22.0 + weights.hills as f64 * 8.0) * scale;
        points.push((x.min(w), ridge, color));
    }
    if let Some(first) = points.first() {
        set_rgb(ctx, first.2);
        ctx.move_to(0.0, h);
        ctx.line_to(first.0, first.1);
        for p in points.iter().skip(1) { ctx.line_to(p.0, p.1); }
        ctx.line_to(w, h);
        ctx.close_path();
        let _ = ctx.fill();
    }
}

fn draw_chunk_features(ctx: &Context, w: f64, h: f64, distance: f64, config: &AppConfig,
    biome_scale: f32, scale: f64, daylight: f32) {
    let chunk_width = config.world.chunk_width.max(1.0) as f64;
    let camera_index = (distance / chunk_width).floor() as i64;
    let half_world = w / scale * 0.72;
    let first = ((distance - half_world) / chunk_width).floor() as i64 - 1;
    let last = ((distance + half_world) / chunk_width).ceil() as i64 + 1;
    for index in first.max(camera_index - 8)..=last.min(camera_index + 8) {
        let chunk = world::generate_chunk(config.world.seed, index, config.world.chunk_width, biome_scale);
        for feature in chunk.features {
            let (local_x, depth) = match &feature {
                Feature::Tree { x, .. } => (*x as f64, 0.83),
                Feature::Rock { x, .. } => (*x as f64, 0.91),
                Feature::Bush { x, .. } => (*x as f64, 0.96),
                Feature::Lamp { x } => (*x as f64, 0.90),
            };
            let world_x = index as f64 * chunk_width + local_x;
            let screen_x = w * 0.5 + (world_x - distance) * scale * depth;
            if screen_x < -240.0 * scale || screen_x > w + 240.0 * scale { continue; }
            let terrain_world_x = distance + (screen_x - w * 0.5) / scale;
            let ground_y = h * 0.70 - world::terrain_height(config.world.seed, terrain_world_x, biome_scale) as f64 * scale * 0.20;
            match feature {
                Feature::Tree { height, variant, broadleaf, .. } => draw_tree(ctx, screen_x, ground_y, height as f64 * scale * depth, variant, broadleaf, daylight),
                Feature::Rock { scale: s, variant, .. } => draw_rock(ctx, screen_x, ground_y, 28.0 * s as f64 * scale, variant, daylight),
                Feature::Bush { scale: s, .. } => draw_bush(ctx, screen_x, ground_y, 31.0 * s as f64 * scale, daylight),
                Feature::Lamp { .. } => draw_lamp(ctx, screen_x, ground_y, scale, daylight),
            }
        }
    }
}

fn draw_tree(ctx: &Context, x: f64, ground: f64, height: f64, variant: u8, broadleaf: bool, daylight: f32) {
    let height = height.clamp(34.0, 360.0);
    let width = height * if broadleaf { 0.72 } else { 0.58 };
    let trunk = mix((0.10, 0.075, 0.055), (0.29, 0.19, 0.10), daylight as f64);
    set_rgb(ctx, trunk);
    ctx.rectangle(x - width * 0.055, ground - height * 0.42, width * 0.11, height * 0.44);
    let _ = ctx.fill();
    let base = match variant % 4 {
        0 => (0.035, 0.19, 0.115), 1 => (0.055, 0.25, 0.14),
        2 => (0.09, 0.28, 0.17), _ => (0.07, 0.22, 0.20),
    };
    let foliage = mix((base.0 * 0.45, base.1 * 0.55, base.2 * 0.7), base, daylight as f64);
    set_rgb(ctx, foliage);
    if broadleaf {
        for (dx, dy, r) in [(-0.22, -0.65, 0.23), (0.0, -0.79, 0.29), (0.23, -0.62, 0.24), (-0.08, -0.48, 0.22), (0.19, -0.43, 0.19)] {
            let _ = ctx.arc(x + dx * width, ground + dy * height, r * width, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        ctx.set_source_rgba(0.52, 0.67, 0.34, 0.20 + daylight as f64 * 0.15);
        for i in 0..5 {
            let dx = (i as f64 - 2.0) * width * 0.10;
            let dy = (i as f64 % 2.0) * height * 0.055;
            let _ = ctx.arc(x + dx, ground - height * 0.70 + dy, width * 0.055, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
    } else {
        for level in 0..4 {
            let f = level as f64 / 4.0;
            let y = ground - height * (0.18 + f * 0.72);
            let half = width * (0.50 - f * 0.105);
            ctx.move_to(x, y - height * 0.30);
            ctx.line_to(x - half, y + height * 0.22);
            ctx.line_to(x + half, y + height * 0.22);
            ctx.close_path();
            let _ = ctx.fill();
        }
        ctx.set_source_rgba(0.58, 0.72, 0.42, 0.16 + daylight as f64 * 0.16);
        ctx.move_to(x - width * 0.06, ground - height * 0.76);
        ctx.line_to(x - width * 0.30, ground - height * 0.19);
        ctx.line_to(x - width * 0.10, ground - height * 0.30);
        ctx.close_path();
        let _ = ctx.fill();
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
    for (dx, dy, r) in [(-0.35, -0.18, 0.37), (0.0, -0.28, 0.49), (0.34, -0.17, 0.35)] {
        let _ = ctx.arc(x + dx * size, ground + dy * size, r * size, 0.0, std::f64::consts::TAU);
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
    let _ = ctx.arc(x + 18.0 * scale, ground - height, 28.0 * scale, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
    ctx.set_source_rgba(1.0, 0.88, 0.61, 0.9);
    ctx.rectangle(x + 12.0 * scale, ground - height - 3.0 * scale, 11.0 * scale, 5.0 * scale);
    let _ = ctx.fill();
}

fn road_y_at(h: f64, world_x: f64, config: &AppConfig, biome_scale: f32, scale: f64) -> f64 {
    h * 0.805 - world::terrain_height(config.world.seed, world_x, biome_scale) as f64 * scale * 0.34
}

fn draw_ground_and_road(ctx: &Context, w: f64, h: f64, distance: f64, config: &AppConfig,
    biome_scale: f32, scale: f64, daylight: f32) {
    let step = (w / 160.0).max(5.0);
    let grass = mix((0.025, 0.085, 0.075), (0.19, 0.34, 0.16), daylight as f64);
    let shoulder = mix((0.055, 0.085, 0.075), (0.38, 0.35, 0.22), daylight as f64);
    let asphalt = mix((0.035, 0.043, 0.06), (0.15, 0.16, 0.17), daylight as f64);
    set_rgb(ctx, grass);
    ctx.move_to(0.0, h);
    for i in 0..=160 {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale) - 12.0 * scale);
    }
    ctx.line_to(w, h);
    ctx.close_path();
    let _ = ctx.fill();

    // Thin grass blades and stones in the foreground add visual texture without bitmap tiling.
    for i in 0..160 {
        let x = i as f64 * step + fract(i as f64 * 0.618) * step;
        let wx = distance + (x - w * 0.5) / scale;
        let y = road_y_at(h, wx, config, biome_scale, scale) - (15.0 + fract(i as f64 * 0.371) * 25.0) * scale;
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
        ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale) - 7.0 * scale);
    }
    for i in (0..=160).rev() {
        let x = i as f64 * step;
        let wx = distance + (x - w * 0.5) / scale;
        ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale) + 10.0 * scale);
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
        ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale) + 88.0 * scale);
    }
    ctx.close_path();
    let _ = ctx.fill();

    // Road edge lines and moving center dashes.
    ctx.set_source_rgba(0.84, 0.82, 0.69, 0.65 + daylight as f64 * 0.25);
    ctx.set_line_width(2.0 * scale);
    for side in [0.0, 88.0 * scale] {
        ctx.move_to(0.0, road_y_at(h, distance - w * 0.5 / scale, config, biome_scale, scale) + side);
        for i in 1..=160 {
            let x = i as f64 * step;
            let wx = distance + (x - w * 0.5) / scale;
            ctx.line_to(x.min(w), road_y_at(h, wx, config, biome_scale, scale) + side);
        }
        let _ = ctx.stroke();
    }
    ctx.set_source_rgba(0.94, 0.86, 0.63, 0.83);
    ctx.set_line_width(3.2 * scale);
    let dash_phase = (distance * config.car.direction as f64 * scale).rem_euclid(128.0 * scale);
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
    let _ = ctx.arc(x + 4.0 * scale, y + 36.0 * scale, 99.0 * scale, std::f64::consts::PI, 0.0);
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
    ctx.rectangle(x - body_w * 0.48, y - 7.0 * scale, body_w * 0.93, 18.0 * scale);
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
        let _ = ctx.arc(wx, y + 18.0 * scale, wheel_r * 0.48, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
        ctx.set_source_rgb(0.18, 0.20, 0.22);
        let _ = ctx.arc(wx, y + 18.0 * scale, wheel_r * 0.20, 0.0, std::f64::consts::TAU);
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

fn draw_weather(ctx: &Context, w: f64, h: f64, elapsed: f64, weather: &str,
    change_minutes: f32, seed: u64, daylight: f32) {
    let kind = if weather == "auto" {
        let period = (change_minutes.max(0.5) * 60.0) as f64;
        let phase = (elapsed / period).floor() as u64;
        match hash64(seed ^ phase) % 100 { 0..=48 => "clear", 49..=69 => "rain", 70..=81 => "fog", 82..=93 => "snow", _ => "storm" }
    } else { weather };
    match kind {
        "rain" | "storm" => {
            let density = if kind == "storm" { 240 } else { 125 };
            ctx.set_source_rgba(0.70, 0.82, 0.93, if kind == "storm" { 0.40 } else { 0.25 });
            ctx.set_line_width(1.2);
            for i in 0..density {
                let n = i as f64;
                let x = fract(n * 0.754877666 + elapsed * 0.31) * w;
                let y = fract(n * 0.569840291 + elapsed * 1.23) * h;
                ctx.move_to(x, y);
                ctx.line_to(x - 7.0, y + 19.0);
                let _ = ctx.stroke();
            }
            if kind == "storm" {
                let flash = (elapsed * 0.43).sin().powi(18).abs() * 0.34;
                if flash > 0.08 {
                    ctx.set_source_rgba(0.76, 0.83, 0.98, flash);
                    let _ = ctx.paint();
                }
            }
        }
        "snow" => {
            ctx.set_source_rgba(0.93, 0.96, 1.0, 0.72);
            for i in 0..150 {
                let n = i as f64;
                let x = fract(n * 0.61803398875 + elapsed * (0.025 + fract(n * 0.13) * 0.035)) * w;
                let y = fract(n * 0.38196601125 + elapsed * (0.055 + fract(n * 0.17) * 0.05)) * h;
                let r = 1.0 + fract(n * 0.31) * 2.1;
                let _ = ctx.arc(x, y, r, 0.0, std::f64::consts::TAU);
                let _ = ctx.fill();
            }
        }
        "fog" => {
            for i in 0..5 {
                let y = h * (0.49 + i as f64 * 0.09);
                let alpha = (0.035 + (i as f64 * 0.07).sin().abs() * 0.025) * (0.8 + daylight as f64 * 0.2);
                let gradient = LinearGradient::new(0.0, y, w, y + h * 0.035);
                gradient.add_color_stop_rgba(0.0, 0.78, 0.83, 0.87, 0.0);
                gradient.add_color_stop_rgba(0.5, 0.78, 0.83, 0.87, alpha);
                gradient.add_color_stop_rgba(1.0, 0.78, 0.83, 0.87, 0.0);
                let _ = ctx.set_source(&gradient);
                ctx.rectangle(0.0, y - h * 0.025, w, h * 0.11);
                let _ = ctx.fill();
            }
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

fn fract(value: f64) -> f64 { value - value.floor() }

fn hash64(mut x: u64) -> u64 {
    x ^= x >> 30; x = x.wrapping_mul(0xBF58476D1CE4E5B9);
    x ^= x >> 27; x = x.wrapping_mul(0x94D049BB133111EB);
    x ^ (x >> 31)
}

#[allow(dead_code)]
fn _biome_debug_name(biome: Biome) -> &'static str {
    match biome { Biome::Plains => "plains", Biome::Forest => "forest", Biome::Hills => "hills", Biome::Mountains => "mountains" }
}
