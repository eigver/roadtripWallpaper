//! Seeded, order-independent world generation.
//!
//! All terrain functions consume absolute world coordinates. Adjacent chunks therefore share
//! the exact same boundary samples and cannot develop gaps or vertical seams.
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Biome {
    Plains,
    Forest,
    Hills,
    Mountains,
}

#[derive(Debug, Clone, Copy)]
pub struct BiomeWeights {
    pub plains: f32,
    pub forest: f32,
    pub hills: f32,
    pub mountains: f32,
}

#[derive(Debug, Clone)]
pub struct WorldChunk {
    pub index: i64,
    pub biome: Biome,
    pub blend: BiomeWeights,
    pub features: Vec<Feature>,
}

#[derive(Debug, Clone)]
pub enum Feature {
    Tree {
        x: f32,
        height: f32,
        variant: u8,
        broadleaf: bool,
    },
    Rock {
        x: f32,
        scale: f32,
        variant: u8,
    },
    Bush {
        x: f32,
        scale: f32,
    },
    Lamp {
        x: f32,
    },
}

pub fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    if (b - a).abs() < f32::EPSILON {
        return if x >= b { 1.0 } else { 0.0 };
    }
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E3779B97F4A7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D049BB133111EB);
    x ^ (x >> 31)
}

fn lattice(seed: u64, cell: i64) -> f32 {
    let value = splitmix64(seed ^ (cell as u64).wrapping_mul(0xD6E8FEB86659FD93));
    let normalized = (value >> 40) as f32 / ((1u32 << 24) - 1) as f32;
    normalized * 2.0 - 1.0
}

/// Smooth one-dimensional value noise in [-1, 1].
pub fn value_noise(seed: u64, x: f64) -> f32 {
    let cell = x.floor() as i64;
    let t = (x - cell as f64) as f32;
    let u = t * t * (3.0 - 2.0 * t);
    let a = lattice(seed, cell);
    let b = lattice(seed, cell.saturating_add(1));
    a + (b - a) * u
}

pub fn biome_weights(seed: u64, world_x: f64, scale: f32) -> BiomeWeights {
    let frequency = scale.max(0.000001) as f64;
    let broad = value_noise(seed ^ 0xA13F_98D2, world_x * frequency * 0.42);
    let medium = value_noise(seed ^ 0xC0FF_EE11, world_x * frequency * 1.15);
    let detail = value_noise(seed ^ 0x51A7_8EED, world_x * frequency * 2.8);
    let climate = broad * 0.62 + medium * 0.27 + detail * 0.11;

    // Four overlapping climate bands. Normalization creates continuous biome transitions.
    let plains = (1.0 - smoothstep(-0.18, 0.38, climate)) * 0.72 + 0.08;
    let forest = (1.0 - smoothstep(0.25, 0.82, climate.abs())) * (0.50 + (detail * 0.15));
    let hills = (1.0 - (climate * 1.55).abs()).clamp(0.0, 1.0) * 0.8 + 0.06;
    let mountains = smoothstep(0.20, 0.82, climate) * 0.95;
    let sum = (plains + forest + hills + mountains).max(0.0001);
    BiomeWeights {
        plains: plains / sum,
        forest: forest / sum,
        hills: hills / sum,
        mountains: mountains / sum,
    }
}

pub fn dominant_biome(weights: BiomeWeights) -> Biome {
    let candidates = [
        (weights.plains, Biome::Plains),
        (weights.forest, Biome::Forest),
        (weights.hills, Biome::Hills),
        (weights.mountains, Biome::Mountains),
    ];
    candidates
        .into_iter()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map(|v| v.1)
        .unwrap_or(Biome::Plains)
}

/// Terrain elevation offset. Positive values raise the horizon/road profile.
pub fn terrain_height(seed: u64, world_x: f64, scale: f32) -> f32 {
    let weights = biome_weights(seed, world_x, scale);
    let x = world_x;
    let rolling = value_noise(seed ^ 0x10A0, x * 0.0022) * 13.0
        + value_noise(seed ^ 0x10A1, x * 0.0065) * 5.0;
    let hills = value_noise(seed ^ 0x20B0, x * 0.0014) * 39.0
        + value_noise(seed ^ 0x20B1, x * 0.0040) * 15.0;
    let mountains = value_noise(seed ^ 0x30C0, x * 0.0009) * 92.0
        + value_noise(seed ^ 0x30C1, x * 0.0032) * 38.0;
    rolling * weights.plains
        + (rolling * 0.45 + hills) * weights.hills
        + (rolling * 0.25 + hills * 0.62) * weights.forest
        + mountains * weights.mountains
}

pub fn generate_chunk(seed: u64, index: i64, chunk_width: f32, biome_scale: f32) -> WorldChunk {
    let width = chunk_width.max(1.0);
    let center = (index as f64 + 0.5) * width as f64;
    let blend = biome_weights(seed, center, biome_scale);
    let biome = dominant_biome(blend);
    let mut rng = ChaCha8Rng::seed_from_u64(seed ^ (index as u64).wrapping_mul(0xD6E8FEB86659FD93));
    let count =
        (8.0 + blend.forest * 19.0 + blend.hills * 7.0 + blend.mountains * 5.0).round() as usize;
    let mut features = Vec::with_capacity(count);
    for _ in 0..count {
        let x = rng.random_range(0.0..width);
        let local = biome_weights(seed, index as f64 * width as f64 + x as f64, biome_scale);
        let tree_weight =
            local.forest * 0.94 + local.hills * 0.43 + local.plains * 0.08 + local.mountains * 0.13;
        let rock_weight = local.mountains * 0.77 + local.hills * 0.35 + local.plains * 0.04;
        let bush_weight = local.plains * 0.72 + local.forest * 0.12 + local.hills * 0.12;
        let lamp_weight = 0.025 + local.plains * 0.04;
        let total = tree_weight + rock_weight + bush_weight + lamp_weight;
        let roll = rng.random_range(0.0..total.max(0.001));
        let feature = if roll < tree_weight {
            let height =
                55.0 + local.forest * 145.0 + local.hills * 68.0 + rng.random_range(0.0..42.0);
            Feature::Tree {
                x,
                height,
                variant: rng.random_range(0..16),
                broadleaf: local.forest > 0.35 && rng.random_bool(0.38),
            }
        } else if roll < tree_weight + rock_weight {
            Feature::Rock {
                x,
                scale: rng.random_range(0.55..1.5) + local.mountains * 1.1,
                variant: rng.random_range(0..16),
            }
        } else if roll < tree_weight + rock_weight + bush_weight {
            Feature::Bush {
                x,
                scale: rng.random_range(0.55..1.55),
            }
        } else {
            Feature::Lamp { x }
        };
        features.push(feature);
    }
    WorldChunk {
        index,
        biome,
        blend,
        features,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_are_deterministic() {
        let a = generate_chunk(12, -4, 900.0, 0.00022);
        let b = generate_chunk(12, -4, 900.0, 0.00022);
        assert_eq!(a.features.len(), b.features.len());
        assert_eq!(a.biome, b.biome);
    }

    #[test]
    fn biome_weights_are_normalized() {
        for x in (-100_000..100_000).step_by(791) {
            let w = biome_weights(7, x as f64, 0.00022);
            let total = w.plains + w.forest + w.hills + w.mountains;
            assert!((total - 1.0).abs() < 0.0001);
            assert!(w.plains >= 0.0 && w.forest >= 0.0 && w.hills >= 0.0 && w.mountains >= 0.0);
        }
    }

    #[test]
    fn terrain_is_continuous_at_chunk_edges() {
        let width = 900.0_f64;
        for n in -20..20 {
            let edge = n as f64 * width;
            let left = terrain_height(123, edge - 0.00001, 0.00022);
            let right = terrain_height(123, edge + 0.00001, 0.00022);
            assert!((left - right).abs() < 0.01);
        }
    }

    #[test]
    fn seed_changes_world() {
        assert_ne!(
            terrain_height(1, 4321.0, 0.00022),
            terrain_height(2, 4321.0, 0.00022)
        );
    }
}
