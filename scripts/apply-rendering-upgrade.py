#!/usr/bin/env python3
"""Apply the Roadtrip Wallpaper 0.2.x rendering/physics upgrade.

Run from the root of the cloned roadtripWallpaper repository:
    python scripts/apply-rendering-upgrade.py

The script is intentionally strict: it refuses to edit files if the expected
0.2.x source fragments are not present. Original files are backed up first.
"""
from __future__ import annotations

from datetime import datetime
from pathlib import Path
import shutil
import sys

ROOT = Path.cwd()
MAIN = ROOT / "src" / "main.rs"
SCENE = ROOT / "src" / "scene.rs"
README = ROOT / "README.md"


def fail(message: str) -> "NoReturn":
    print(f"ERROR: {message}", file=sys.stderr)
    raise SystemExit(1)


def replace_once(source: str, old: str, new: str, label: str) -> str:
    count = source.count(old)
    if count != 1:
        fail(f"expected exactly one match for {label}, found {count}; no changes have been written")
    return source.replace(old, new, 1)


def replace_function(source: str, start_marker: str, end_marker: str, replacement: str, label: str) -> str:
    start = source.find(start_marker)
    if start < 0:
        fail(f"could not locate {label} start; no changes have been written")
    end = source.find(end_marker, start)
    if end < 0:
        fail(f"could not locate {label} end; no changes have been written")
    return source[:start] + replacement.rstrip() + "\n" + source[end:]


if not MAIN.is_file() or not SCENE.is_file():
    fail("run this script from the roadtripWallpaper repository root (src/main.rs and src/scene.rs are required)")

main_src = MAIN.read_text(encoding="utf-8")
scene_src = SCENE.read_text(encoding="utf-8")

# Validate that this is the source layout this upgrade was written for.
if 'name = "roadtrip-wallpaper"' not in (ROOT / "Cargo.toml").read_text(encoding="utf-8"):
    fail("Cargo.toml does not look like the Roadtrip Wallpaper repository")
if "fn draw_weather(" not in scene_src or "fn draw_color_grade(" not in scene_src:
    fail("scene.rs does not match the expected 0.2.x renderer layout")

# Work only in memory until every replacement has succeeded.
main_new = main_src
scene_new = scene_src

# A layer-shell surface anchored to all four output edges should be sized by
# the compositor, not constrained by the old 1920x1080/1280x720 request.
main_new = replace_once(
    main_new,
    '.default_width(if preview { 1600 } else { 1920 })\n                .default_height(if preview { 900 } else { 1080 })',
    '.default_width(if preview { 1600 } else { 1 })\n                .default_height(if preview { 900 } else { 1 })',
    "wallpaper window default size",
)
main_new = replace_once(
    main_new,
    'area.set_content_width(1280);\n            area.set_content_height(720);',
    'area.set_content_width(if preview { 1280 } else { 1 });\n            area.set_content_height(if preview { 720 } else { 1 });',
    "wallpaper DrawingArea natural size",
)

# Log the real GTK allocation once per monitor. This is useful for diagnosing
# fractional scaling without filling the log on every frame.
main_new = replace_once(
    main_new,
    'let renderer_for_draw = Rc::clone(&renderer_for_activate);\n            let config_for_draw = Rc::clone(&config_for_activate);\n            area.set_draw_func(move |_area, ctx, width, height| {',
    'let renderer_for_draw = Rc::clone(&renderer_for_activate);\n            let config_for_draw = Rc::clone(&config_for_activate);\n            let allocation_logged = Rc::new(std::cell::Cell::new(false));\n            let allocation_logged_for_draw = Rc::clone(&allocation_logged);\n            area.set_draw_func(move |_area, ctx, width, height| {\n                if !allocation_logged_for_draw.replace(true) {\n                    tracing::info!(\n                        width, height, gtk_scale_factor = _area.scale_factor(),\n                        "Wallpaper drawing-area allocation (GTK logical units)"\n                    );\n                }',
    "one-time wallpaper allocation diagnostic",
)

# Track signed world velocity. Distance is already signed by the direction
# setting, so every world-space effect can use the same value consistently.
scene_new = replace_once(
    scene_new,
    'pub struct SceneClock {\n    pub elapsed: f64,\n    pub distance: f64,\n    pub day_phase: f32,\n}',
    'pub struct SceneClock {\n    pub elapsed: f64,\n    pub distance: f64,\n    /// Signed world-space velocity; positive means the car travels right.\n    pub velocity: f64,\n    pub day_phase: f32,\n}',
    "SceneClock velocity field",
)
scene_new = replace_once(
    scene_new,
    'fn default() -> Self { Self { elapsed: 0.0, distance: 0.0, day_phase: 0.36 } }',
    'fn default() -> Self { Self { elapsed: 0.0, distance: 0.0, velocity: 0.0, day_phase: 0.36 } }',
    "SceneClock default velocity",
)
scene_new = replace_once(
    scene_new,
    '        self.clock.distance += config.car.speed as f64 * speed_factor as f64\n            * eased_speed * dt as f64 * direction;\n',
    '        let previous_distance = self.clock.distance;\n        self.clock.distance += config.car.speed as f64 * speed_factor as f64\n            * eased_speed * dt as f64 * direction;\n        self.clock.velocity = if dt > 0.000_001 {\n            (self.clock.distance - previous_distance) / dt as f64\n        } else {\n            0.0\n        };\n',
    "signed world velocity integration",
)
scene_new = replace_once(
    scene_new,
    '        draw_weather(ctx, w, h, self.clock.elapsed, &config.environment.weather,\n            config.environment.weather_change_minutes, self.weather_seed, daylight);',
    '        draw_weather(ctx, w, h, self.clock.elapsed, &config.environment.weather,\n            config.environment.weather_change_minutes, self.weather_seed, daylight,\n            self.clock.distance, self.clock.velocity, scale);',
    "weather renderer world-motion parameters",
)

# Road markings used to multiply signed distance by direction a second time.
# Removing that extra factor makes dashes follow the same world direction as
# terrain and the other roadside objects.
scene_new = replace_once(
    scene_new,
    'let dash_phase = (distance * config.car.direction as f64 * scale).rem_euclid(128.0 * scale);',
    'let dash_phase = (distance * scale).rem_euclid(128.0 * scale);',
    "road dash direction",
)

# Add world-anchored asphalt grain immediately after the road fill. The noise
# is sampled in absolute world coordinates, so it scrolls without flicker.
scene_new = replace_once(
    scene_new,
    '    ctx.close_path();\n    let _ = ctx.fill();\n\n    // Road edge lines and moving center dashes.\n',
    '    ctx.close_path();\n    let _ = ctx.fill();\n    // Fine road grain sampled from absolute world coordinates.\n    let grain_step = (w / 190.0).max(4.0);\n    for i in 0..190 {\n        let x = i as f64 * grain_step + fract(i as f64 * 0.754877666) * grain_step;\n        let wx = distance + (x - w * 0.5) / scale;\n        let n = world::value_noise(config.world.seed ^ 0xD4A7, wx * 0.071) as f64;\n        let y_offset = 15.0 + fract((wx * 0.037).abs() + n * 0.7) * 67.0;\n        let y = road_y_at(h, wx, config, biome_scale, scale) + y_offset * scale;\n        if n > 0.12 {\n            ctx.set_source_rgba(0.78, 0.80, 0.76, 0.10 + daylight as f64 * 0.10);\n        } else {\n            ctx.set_source_rgba(0.015, 0.022, 0.030, 0.18);\n        }\n        let dot = (0.7 + n.abs() * 1.3) * scale;\n        ctx.rectangle(x, y, dot, (dot * 0.65).max(0.5));\n        let _ = ctx.fill();\n    }\n    // Road edge lines and moving center dashes.\n',
    "world-anchored asphalt grain",
)

mountain_fn = r'''fn draw_mountain_layer(ctx: &Context, w: f64, h: f64, distance: f64, parallax: f64,
    seed: u64, factor: f64, layer: f64, daylight: f32) {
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
        let peak = 0.045 + broad.abs() * 0.105 + medium.abs() * 0.055
            + detail.abs() * 0.018 + ridge_noise * 0.022;
        let y = horizon - peak * h * (0.88 + layer * 0.42);
        ridge.push((x.min(w), y));
    }

    let (night_top, night_base, day_top, day_base) = if layer < 0.5 {
        ((0.075, 0.105, 0.19), (0.025, 0.045, 0.105),
         (0.48, 0.59, 0.67), (0.22, 0.34, 0.46))
    } else {
        ((0.055, 0.095, 0.13), (0.018, 0.042, 0.075),
         (0.39, 0.53, 0.53), (0.16, 0.31, 0.34))
    };
    let top = mix(night_top, day_top, daylight as f64);
    let base = mix(night_base, day_base, daylight as f64);
    let gradient = LinearGradient::new(0.0, horizon - h * 0.25, 0.0, h * 0.94);
    gradient.add_color_stop_rgb(0.0, top.0, top.1, top.2);
    gradient.add_color_stop_rgb(1.0, base.0, base.1, base.2);
    let _ = ctx.set_source(&gradient);
    ctx.move_to(0.0, h);
    if let Some((x, y)) = ridge.first() { ctx.line_to(*x, *y); }
    for &(x, y) in ridge.iter().skip(1) { ctx.line_to(x, y); }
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
        let shade = 0.025 + (world::value_noise(seed ^ 0xA77A, (x0 + distance * factor) * 0.003).abs() as f64) * 0.035;
        ctx.set_source_rgba(0.015, 0.035, 0.075, shade * (0.65 + (1.0 - daylight as f64) * 0.65));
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
}'''
scene_new = replace_function(scene_new, "fn draw_mountain_layer(", "fn draw_biome_hills(", mountain_fn, "mountain renderer")

tree_fn = r'''fn draw_tree(ctx: &Context, x: f64, ground: f64, height: f64, variant: u8, broadleaf: bool, daylight: f32) {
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
        0 => ((0.018, 0.10, 0.065), (0.055, 0.24, 0.125), (0.20, 0.39, 0.19)),
        1 => ((0.025, 0.13, 0.075), (0.075, 0.28, 0.13), (0.28, 0.43, 0.19)),
        2 => ((0.025, 0.105, 0.09), (0.07, 0.24, 0.18), (0.21, 0.39, 0.29)),
        _ => ((0.04, 0.12, 0.07), (0.11, 0.29, 0.13), (0.32, 0.42, 0.18)),
    };
    let shadow = mix((palette.0.0 * 0.48, palette.0.1 * 0.55, palette.0.2 * 0.62), palette.0, daylight as f64);
    let mid = mix((palette.1.0 * 0.52, palette.1.1 * 0.62, palette.1.2 * 0.68), palette.1, daylight as f64);
    let highlight = mix(palette.1, palette.2, daylight as f64);

    if broadleaf {
        // Dense overlapping canopy masses, with a darker underside and separate lit clusters.
        for (dx, dy, rx, ry) in [
            (-0.25, -0.58, 0.23, 0.19), (0.02, -0.72, 0.28, 0.23),
            (0.28, -0.59, 0.23, 0.19), (-0.10, -0.42, 0.24, 0.17),
            (0.18, -0.40, 0.23, 0.17), (0.0, -0.54, 0.30, 0.22),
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
            (-0.24, -0.66, 0.16, 0.14), (-0.02, -0.78, 0.18, 0.15),
            (0.20, -0.66, 0.16, 0.13), (0.10, -0.49, 0.17, 0.12),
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
        ctx.set_source_rgba(highlight.0, highlight.1, highlight.2, 0.23 + daylight as f64 * 0.28);
        for i in 0..13 {
            let j = i as f64;
            let dx = (j * 0.61803398875).fract() * 0.50 - 0.25;
            let dy = 0.44 + (j * 0.37139067635).fract() * 0.29;
            let r = width * (0.018 + (j * 0.17).fract() * 0.020);
            let _ = ctx.arc(x + dx * width, ground - dy * height, r, 0.0, std::f64::consts::TAU);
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
            ctx.set_source_rgba(highlight.0, highlight.1, highlight.2, 0.12 + daylight as f64 * 0.17);
            ctx.move_to(x - width * 0.018, top_y + height * 0.07);
            ctx.line_to(x - half * 0.57, base_y - height * 0.04);
            ctx.line_to(x - half * 0.32, base_y - height * 0.065);
            ctx.close_path();
            let _ = ctx.fill();
        }
    }
}'''
scene_new = replace_function(scene_new, "fn draw_tree(", "fn draw_rock(", tree_fn, "tree renderer")

weather_fn = r'''fn draw_weather(ctx: &Context, w: f64, h: f64, elapsed: f64, weather: &str,
    change_minutes: f32, seed: u64, daylight: f32, distance: f64,
    world_velocity: f64, render_scale: f64) {
    let kind = if weather == "auto" {
        let period = (change_minutes.max(0.5) * 60.0) as f64;
        let phase = (elapsed / period).floor() as u64;
        match hash64(seed ^ phase) % 100 { 0..=48 => "clear", 49..=69 => "rain", 70..=81 => "fog", 82..=93 => "snow", _ => "storm" }
    } else { weather };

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
                let sway = (elapsed * (0.42 + fract(n * 0.11)) + n * 1.7).sin() * (8.0 + fract(n * 0.29) * 13.0);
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
}'''
scene_new = replace_function(scene_new, "fn draw_weather(", "fn draw_color_grade(", weather_fn, "weather renderer")

# Ensure the new clock field is present in any explicit SceneClock literal.
# The renderer constructor uses struct update syntax with ..Default, so no other
# literal needs a new field.

# Back up exact originals before writing either file.
backup_dir = ROOT / ".roadtrip-rendering-backup"
backup_dir.mkdir(exist_ok=True)
stamp = datetime.now().strftime("%Y%m%d-%H%M%S")
shutil.copy2(MAIN, backup_dir / f"main.rs.{stamp}.bak")
shutil.copy2(SCENE, backup_dir / f"scene.rs.{stamp}.bak")
MAIN.write_text(main_new, encoding="utf-8")
SCENE.write_text(scene_new, encoding="utf-8")

# Keep the repository's own documentation in sync, without overwriting user edits.
if README.exists():
    readme = README.read_text(encoding="utf-8")
    marker = "## Rendering upgrade 0.2.x"
    if marker not in readme:
        readme += "\n\n" + marker + "\n\n"
        readme += "The rendering upgrade removes the old 1920×1080 wallpaper size request; "
        readme += "the four layer-shell anchors now determine the output-sized surface. "
        readme += "At startup, the renderer logs its GTK logical allocation and scale factor.\n\n"
        readme += "Road-marking phase now uses signed world distance directly. The simulation also "
        readme += "publishes signed world velocity, which drives the opposite-direction airflow "
        readme += "for rain and snow. Rain streaks are longer and denser, snow has layered flake "
        readme += "sizes and drift, and fog uses broader, stronger depth layers. Mountain ridges "
        readme += "and trees have additional procedural facets and shading.\n\n"
        readme += "After applying the upgrade, run `cargo fmt`, `cargo check`, `cargo test`, and "
        readme += "`cargo build --release`. The new allocation log should report a drawing area "
        readme += "covering the complete logical monitor size.\n"
        README.write_text(readme, encoding="utf-8")

print("Applied Roadtrip Wallpaper rendering upgrade.")
print(f"Backups: {backup_dir}")
print("Next: cargo fmt && cargo check && cargo test && cargo build --release")
