//! CPU-side construction of a rectangular cloth grid.

use bytemuck::{Pod, Zeroable};

/// Distance constraint between particles `a` and `b`, laid out as in `sim.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct Constraint {
    pub a: u32,
    pub b: u32,
    pub rest: f32,
    /// XPBD inverse stiffness; 0 is rigid.
    pub compliance: f32,
}

const STRETCH_COMPLIANCE: f32 = 0.0;
const SHEAR_COMPLIANCE: f32 = 1e-5;
const BEND_COMPLIANCE: f32 = 1e-2;

/// Grid offsets `(di, dj, compliance)` linked from every particle.
const LINKS: [(isize, isize, f32); 6] = [
    (1, 0, STRETCH_COMPLIANCE),
    (0, 1, STRETCH_COMPLIANCE),
    (1, 1, SHEAR_COMPLIANCE),
    (-1, 1, SHEAR_COMPLIANCE),
    (2, 0, BEND_COMPLIANCE),
    (0, 2, BEND_COMPLIANCE),
];

/// A horizontal square sheet of `width * height` particles.
pub struct Cloth {
    pub width: u32,
    pub height: u32,
    /// `xyz` position, `w` inverse mass (0 pins the particle).
    pub positions: Vec<[f32; 4]>,
    /// Constraints grouped so that no two in one group share a particle.
    pub colors: Vec<Vec<Constraint>>,
    pub indices: Vec<u32>,
}

impl Cloth {
    /// Builds a `size`-metre square at height `y`, pinning the listed particle indices.
    ///
    /// # Panics
    /// If either side has fewer than 2 particles or a pin is out of range.
    pub fn new(width: u32, height: u32, size: f32, y: f32, pins: &[u32]) -> Self {
        assert!(
            width >= 2 && height >= 2,
            "cloth needs at least 2x2 particles"
        );
        let mut positions: Vec<[f32; 4]> = (0..height)
            .flat_map(|j| {
                (0..width).map(move |i| {
                    let x = (i as f32 / (width - 1) as f32 - 0.5) * size;
                    let z = (j as f32 / (height - 1) as f32 - 0.5) * size;
                    [x, y, z, 1.0]
                })
            })
            .collect();
        for &pin in pins {
            positions[pin as usize][3] = 0.0;
        }

        let mut colors: Vec<Vec<Constraint>> = Vec::new();
        let mut used = vec![0u64; positions.len()];
        for (di, dj, compliance) in LINKS {
            for j in 0..height as isize {
                for i in 0..width as isize {
                    let (k, l) = (i + di, j + dj);
                    if k < 0 || k >= width as isize || l >= height as isize {
                        continue;
                    }
                    let a = (j * width as isize + i) as usize;
                    let b = (l * width as isize + k) as usize;
                    let p = glam::Vec4::from(positions[a]).truncate();
                    let q = glam::Vec4::from(positions[b]).truncate();
                    // Greedy edge colouring: lowest colour free at both ends.
                    let color = (!(used[a] | used[b])).trailing_zeros() as usize;
                    used[a] |= 1 << color;
                    used[b] |= 1 << color;
                    if color == colors.len() {
                        colors.push(Vec::new());
                    }
                    colors[color].push(Constraint {
                        a: a as u32,
                        b: b as u32,
                        rest: p.distance(q),
                        compliance,
                    });
                }
            }
        }

        let indices = (0..height - 1)
            .flat_map(|j| {
                (0..width - 1).flat_map(move |i| {
                    let a = j * width + i;
                    let c = a + width;
                    [a, c, a + 1, a + 1, c, c + 1]
                })
            })
            .collect();

        Self {
            width,
            height,
            positions,
            colors,
            indices,
        }
    }

    /// The default scene: a 2 m sheet held by the two corners of its far edge.
    pub fn hanging(resolution: u32) -> Self {
        Self::new(resolution, resolution, 2.0, 2.0, &[0, resolution - 1])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(cloth: &Cloth) -> impl Iterator<Item = &Constraint> {
        cloth.colors.iter().flatten()
    }

    #[test]
    fn constraint_count_matches_grid_topology() {
        let (w, h) = (7u32, 5u32);
        let cloth = Cloth::new(w, h, 1.0, 0.0, &[]);
        let stretch = (w - 1) * h + w * (h - 1);
        let shear = 2 * (w - 1) * (h - 1);
        let bend = (w - 2) * h + w * (h - 2);
        assert_eq!(all(&cloth).count() as u32, stretch + shear + bend);
    }

    #[test]
    fn no_color_touches_a_particle_twice() {
        let cloth = Cloth::hanging(33);
        for (n, color) in cloth.colors.iter().enumerate() {
            let mut seen = std::collections::HashSet::new();
            for c in color {
                assert!(seen.insert(c.a), "colour {n} reuses particle {}", c.a);
                assert!(seen.insert(c.b), "colour {n} reuses particle {}", c.b);
            }
        }
    }

    #[test]
    fn rest_lengths_match_spacing() {
        let cloth = Cloth::new(3, 3, 2.0, 0.0, &[]);
        let diagonal = std::f32::consts::SQRT_2;
        for c in all(&cloth) {
            assert!(
                [1.0, diagonal, 2.0]
                    .iter()
                    .any(|r| (c.rest - r).abs() < 1e-6),
                "unexpected rest length {c:?}"
            );
        }
    }

    #[test]
    fn triangles_cover_the_sheet_facing_up() {
        let cloth = Cloth::new(4, 3, 2.0, 0.0, &[]);
        assert_eq!(cloth.indices.len(), 3 * 2 * 6);
        for t in cloth.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]]
                .map(|i| glam::Vec4::from(cloth.positions[i as usize]).truncate());
            assert!((b - a).cross(c - a).y > 0.0, "triangle {t:?} faces down");
        }
    }

    #[test]
    fn only_listed_particles_are_pinned() {
        let cloth = Cloth::hanging(8);
        for (i, p) in cloth.positions.iter().enumerate() {
            assert_eq!(p[3] == 0.0, i == 0 || i == 7, "particle {i}");
        }
    }
}
