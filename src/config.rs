use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub world: WorldConfig,
    pub car: CarConfig,
    pub environment: EnvironmentConfig,
    pub render: RenderConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WorldConfig {
    pub seed: u64,
    pub chunk_width: f32,
    pub transition_width: f32,
    pub biome_scale: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CarConfig {
    /// PNG file path. Relative paths are resolved from the project directory/current directory.
    pub sprite: String,
    /// World scroll speed in abstract world units per second.
    pub speed: f32,
    /// 1 = scenery moves left, -1 = scenery moves right.
    pub direction: i8,
    pub auto_change: bool,
    pub change_interval_minutes: f32,
    pub screen_anchor: f32,
    pub bob_strength: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct EnvironmentConfig {
    pub day_cycle: bool,
    pub day_length_minutes: f32,
    /// 0.0 midnight, 0.25 sunrise, 0.5 noon, 0.75 sunset.
    pub start_time: f32,
    /// auto, clear, rain, snow, fog, storm
    pub weather: String,
    pub weather_change_minutes: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct RenderConfig {
    pub fps_limit: u32,
    /// 1 = full resolution, 2 = half-size Cairo render surface, etc.
    pub pixel_scale: u32,
    pub parallax_strength: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            world: WorldConfig::default(),
            car: CarConfig::default(),
            environment: EnvironmentConfig::default(),
            render: RenderConfig::default(),
        }
    }
}

impl Default for WorldConfig {
    fn default() -> Self {
        Self {
            seed: 4201337,
            chunk_width: 1400.0,
            transition_width: 650.0,
            biome_scale: 0.00022,
        }
    }
}
impl Default for CarConfig {
    fn default() -> Self {
        Self {
            sprite: "assets/cars/default.png".into(),
            speed: 110.0,
            direction: 1,
            auto_change: true,
            change_interval_minutes: 25.0,
            screen_anchor: 0.34,
            bob_strength: 5.0,
        }
    }
}
impl Default for EnvironmentConfig {
    fn default() -> Self {
        Self {
            day_cycle: true,
            day_length_minutes: 45.0,
            start_time: 0.36,
            weather: "auto".into(),
            weather_change_minutes: 12.0,
        }
    }
}
impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            fps_limit: 60,
            pixel_scale: 2,
            parallax_strength: 1.0,
        }
    }
}

impl AppConfig {
    pub fn load_or_default(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let source = fs::read_to_string(path)
            .with_context(|| format!("reading configuration {}", path.display()))?;
        let mut config: Self = toml::from_str(&source)
            .with_context(|| format!("parsing configuration {}", path.display()))?;
        config.sanitize();
        Ok(config)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
        }
        let content = toml::to_string_pretty(self).context("serializing configuration")?;
        let temporary = temporary_path(path);
        fs::write(&temporary, content)
            .with_context(|| format!("writing temporary configuration {}", temporary.display()))?;
        fs::rename(&temporary, path)
            .with_context(|| format!("replacing configuration {}", path.display()))?;
        Ok(())
    }

    pub fn sanitize(&mut self) {
        self.world.chunk_width = finite_clamp(self.world.chunk_width, 256.0, 8192.0, 1400.0);
        self.world.transition_width = finite_clamp(
            self.world.transition_width,
            32.0,
            self.world.chunk_width * 4.0,
            650.0,
        );
        self.world.biome_scale = finite_clamp(self.world.biome_scale, 0.00001, 0.01, 0.00022);
        self.car.speed = finite_clamp(self.car.speed, 0.0, 2000.0, 110.0);
        self.car.direction = if self.car.direction < 0 { -1 } else { 1 };
        self.car.change_interval_minutes =
            finite_clamp(self.car.change_interval_minutes, 0.1, 1440.0, 25.0);
        self.car.screen_anchor = finite_clamp(self.car.screen_anchor, 0.08, 0.92, 0.34);
        self.car.bob_strength = finite_clamp(self.car.bob_strength, 0.0, 30.0, 5.0);
        self.environment.day_length_minutes =
            finite_clamp(self.environment.day_length_minutes, 1.0, 1440.0, 45.0);
        self.environment.start_time = if self.environment.start_time.is_finite() {
            self.environment.start_time.rem_euclid(1.0)
        } else {
            0.36
        };
        self.environment.weather_change_minutes =
            finite_clamp(self.environment.weather_change_minutes, 0.5, 1440.0, 12.0);
        self.environment.weather = self.environment.weather.to_lowercase();
        if !["auto", "clear", "rain", "snow", "fog", "storm"]
            .contains(&self.environment.weather.as_str())
        {
            self.environment.weather = "auto".into();
        }
        self.render.fps_limit = self.render.fps_limit.clamp(1, 240);
        self.render.pixel_scale = self.render.pixel_scale.clamp(1, 4);
        self.render.parallax_strength = finite_clamp(self.render.parallax_strength, 0.0, 3.0, 1.0);
    }
}

fn finite_clamp(value: f32, min: f32, max: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".tmp");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_documented_startup_values() {
        let config = AppConfig::default();
        assert_eq!(config.render.fps_limit, 60);
        assert_eq!(config.render.pixel_scale, 2);
        assert_eq!(config.world.chunk_width, 1400.0);
    }

    #[test]
    fn sanitation_clamps_extreme_values_and_replaces_nan() {
        let mut config = AppConfig::default();
        config.world.chunk_width = f32::NAN;
        config.car.speed = f32::INFINITY;
        config.environment.start_time = f32::NAN;
        config.render.parallax_strength = f32::NEG_INFINITY;
        config.render.fps_limit = 999;
        config.sanitize();
        assert_eq!(config.world.chunk_width, 1400.0);
        assert_eq!(config.car.speed, 110.0);
        assert_eq!(config.environment.start_time, 0.36);
        assert_eq!(config.render.parallax_strength, 1.0);
        assert_eq!(config.render.fps_limit, 240);
    }
}
