//! Minimal controller-ray hit test against the document's bodies, for M0's trigger-to-select
//! interaction. `crates/ui-egui/src/viewport.rs`'s own picking (sketch points/curves, edges,
//! faces, section caps, ghosting) is entangled with egui's pointer/hover state and not reusable
//! here; this duplicates only the one case M0 needs — a controller ray against whole bodies —
//! and is a known, deliberate gap to revisit if VR interaction grows past body selection.

use solidcraft_engine::Session;
use solidcraft_engine::doc::{apply_point, is_identity};
use solidcraft_geom::Vec3;

/// The nearest body a ray from `origin` in direction `dir` (not necessarily unit length) hits,
/// if any: a plain Möller–Trumbore test against every triangle of every body, in world space.
/// Mesh data can come from an imported file, so indices are read with `get`, never `[i]`.
pub fn pick_body(session: &Session, origin: Vec3, dir: Vec3) -> Option<String> {
    let dir = dir.normalized()?;
    let mut nearest: Option<(f64, String)> = None;
    for body in &session.world_state().bodies {
        let (mesh, m) = body.mesh_in_place();
        let world = |i: u32| -> Option<Vec3> {
            let p = *mesh.positions.get(i as usize)?;
            Some(if is_identity(&m) { p } else { apply_point(&m, p) })
        };
        for tri in &mesh.triangles {
            let (Some(a), Some(b), Some(c)) = (world(tri[0]), world(tri[1]), world(tri[2])) else { continue };
            if let Some(t) = ray_triangle(origin, dir, a, b, c)
                && nearest.as_ref().is_none_or(|(nt, _)| t < *nt)
            {
                nearest = Some((t, body.name.clone()));
            }
        }
    }
    nearest.map(|(_, name)| name)
}

/// Möller–Trumbore ray/triangle intersection: the ray parameter `t` (distance along `dir`,
/// which must be unit length) at the hit, if any, for `t > 0` and the hit inside the triangle.
fn ray_triangle(origin: Vec3, dir: Vec3, a: Vec3, b: Vec3, c: Vec3) -> Option<f64> {
    const EPS: f64 = 1e-9;
    let (e1, e2) = (b - a, c - a);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if !det.is_finite() || det.abs() < EPS {
        return None;
    }
    let inv_det = 1.0 / det;
    let t_vec = origin - a;
    let u = t_vec.dot(p) * inv_det;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = t_vec.cross(e1);
    let v = dir.dot(q) * inv_det;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv_det;
    (t.is_finite() && t > EPS).then_some(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_a_triangle_it_points_at_and_misses_one_it_does_not() {
        let (a, b, c) = (Vec3::new(-1.0, -1.0, 0.0), Vec3::new(1.0, -1.0, 0.0), Vec3::new(0.0, 1.0, 0.0));
        let hit = ray_triangle(Vec3::new(0.0, 0.0, -10.0), Vec3::new(0.0, 0.0, 1.0), a, b, c);
        assert!(matches!(hit, Some(t) if (t - 10.0).abs() < 1e-9), "{hit:?}");

        let miss = ray_triangle(Vec3::new(5.0, 5.0, -10.0), Vec3::new(0.0, 0.0, 1.0), a, b, c);
        assert_eq!(miss, None);

        let behind = ray_triangle(Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 1.0), a, b, c);
        assert_eq!(behind, None);
    }
}
