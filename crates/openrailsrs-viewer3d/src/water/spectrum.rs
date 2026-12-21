//! One periodic wave field shared by all high-quality water in a scene.
//! The inverse FFT is separable. A small CPU field also works without compute
//! shaders. The GPU samples slope and crest density per pixel.
use bevy::prelude::*;
use std::f32::consts::TAU;
const N: usize = 32;
const PERIOD: f32 = 64.;

fn product(a: Vec2, b: Vec2) -> Vec2 {
    Vec2::new(a.x * b.x - a.y * b.y, a.x * b.y + a.y * b.x)
}

fn inverse(row: &mut [Vec2; N]) {
    for i in 0..N {
        let j = i.reverse_bits() >> (usize::BITS - N.ilog2());
        if i < j {
            row.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= N {
        for block in row.chunks_exact_mut(size) {
            for i in 0..size / 2 {
                let even = block[i];
                let odd = product(
                    block[i + size / 2],
                    Vec2::from_angle(TAU * i as f32 / size as f32),
                );
                block[i] = even + odd;
                block[i + size / 2] = even - odd;
            }
        }
        size *= 2;
    }
}

fn field(tick: i64, wind: Vec2) -> Vec<u8> {
    let mut height = [[Vec2::ZERO; N]; N];
    let speed = wind.length().clamp(1., 24.);
    let direction = wind.try_normalize().unwrap_or(Vec2::X);
    // Complex travelling modes. Taking the real component implicitly includes
    // their conjugates. The DC term and Nyquist components stay zero.
    for (z, row) in height.iter_mut().enumerate() {
        for (x, value) in row.iter_mut().enumerate().take(N / 2).skip(1) {
            if z == N / 2 {
                continue;
            }
            let kz = if z > N / 2 {
                z as f32 - N as f32
            } else {
                z as f32
            };
            let k = Vec2::new(x as f32, kz) * (TAU / PERIOD);
            let length = k.length();
            let alignment = direction.dot(k / length);
            let amplitude = (0.12 + alignment * alignment)
                * (-1.0 / (length * speed * speed).powi(2)).exp()
                / (1. + 18. * length * length);
            let phase = ((x * 73 + z * 31 + x * z * 11) as f64 * 2.3999632
                - (9.81 * length as f64).sqrt() * tick as f64 / 20. * alignment.signum() as f64)
                .rem_euclid(std::f64::consts::TAU);
            *value = Vec2::from_angle(phase as f32) * amplitude;
        }
        inverse(row);
    }
    // The second pass gathers a column from disjoint rows.
    #[allow(clippy::needless_range_loop)]
    for x in 0..N {
        let mut column = std::array::from_fn(|i| height[i][x]);
        inverse(&mut column);
        for z in 0..N {
            height[z][x] = column[z];
        }
    }
    let mut rgba = Vec::with_capacity(N * N * 4);
    for z in 0..N {
        for x in 0..N {
            let p = height[z][x].x;
            let east = height[z][(x + 1) % N].x;
            let west = height[z][(x + N - 1) % N].x;
            let north = height[(z + 1) % N][x].x;
            let south = height[(z + N - 1) % N][x].x;
            let crest = (4. * p - east - west - north - south).max(0.);
            let encode = |v: f32| ((v * 0.32 + 0.5).clamp(0., 1.) * 255.).round() as u8;
            rgba.extend([
                encode(west - east),
                encode(south - north),
                (crest * 135.).clamp(0., 255.) as u8,
                255,
            ]);
        }
    }
    rgba
}

#[derive(Default)]
pub(crate) struct Spectrum {
    last: Option<(i64, Vec2)>,
    image: Option<Handle<Image>>,
}
impl Spectrum {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    pub(super) fn update(
        &mut self,
        images: &mut Assets<Image>,
        t: f64,
        wind: Vec2,
    ) -> Handle<Image> {
        use bevy::{
            asset::RenderAssetUsages,
            render::render_resource::{Extent3d, TextureDimension, TextureFormat},
        };
        let key = ((t * 20.).floor() as i64, (wind * 4.).round() * 0.25);
        if let Some(handle) = &self.image
            && let Some(img) = images.get(handle)
            && img.data.is_some()
        {
            if self.last != Some(key) {
                images.get_mut(handle).unwrap().data = Some(field(key.0, key.1));
                self.last = Some(key);
            }
            return handle.clone();
        }
        let mut img = Image::new(
            Extent3d {
                width: N as u32,
                height: N as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            field(key.0, key.1),
            TextureFormat::Rgba8Unorm,
            RenderAssetUsages::default(),
        );
        openrailsrs_bevy_scenery::set_terrain_repeat_sampler(&mut img);
        let handle = images.add(img);
        self.last = Some(key);
        self.image = Some(handle.clone());
        handle
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inverse_single_frequency_matches_cosine() {
        let mut row = [Vec2::ZERO; N];
        row[3] = Vec2::X;
        inverse(&mut row);
        for (i, value) in row.iter().enumerate() {
            assert!((value.x - (TAU * 3. * i as f32 / N as f32).cos()).abs() < 0.00001);
        }
    }
    #[test]
    fn spectrum_replays_exactly_and_changes_with_wind_and_time() {
        let a = field(91, Vec2::X * 6.);
        assert_eq!(a, field(91, Vec2::X * 6.));
        assert_ne!(a, field(92, Vec2::X * 6.));
        assert_ne!(a, field(91, Vec2::Y * 6.));
        assert_eq!(a.len(), N * N * 4);
    }
}
