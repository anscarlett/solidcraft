//! SolidCraft's standalone VR front end for Valve's Steam Frame: loads a design and shows it in
//! stereo with head tracking, with a controller trigger selecting the body under its ray (M0 —
//! see the project's VR plan for the follow-up milestones: egui panel compositing, richer
//! interaction).
//!
//! Deliberately thin for M0: no dialogs, no interactive tools, no `app.start`-equivalent — just
//! viewing, and `session.selection` set directly on a trigger press, the same way
//! `crates/ui-egui`'s own clicks set it (selection is view state, not a design-mutating
//! command, so it needs no `Session::execute` call).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod pick;
mod render;
mod xr;

use std::process::ExitCode;

use solidcraft_engine::{Sel, Session};
use solidcraft_geom::Vec3;
use solidcraft_render::{Camera, Mat4, Quat, asymmetric_proj};

const APP_NAME: &str = "SolidCraft VR";
/// The eyes' near/far clip planes (metres; SolidCraft's own units are millimetres, converted at
/// the boundary with the headset).
const NEAR_M: f64 = 0.05;
const FAR_M: f64 = 50.0;
/// Millimetres per metre: OpenXR poses are metres, the document is millimetres.
const MM_PER_M: f64 = 1000.0;

fn main() -> ExitCode {
    log::set_max_level(log::LevelFilter::Info);
    let path = match std::env::args().nth(1) {
        Some(p) => p,
        None => {
            eprintln!("usage: solidcraft-vr <design.solidcraft>");
            return ExitCode::FAILURE;
        }
    };
    match run(&path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("solidcraft-vr: {e}");
            ExitCode::FAILURE
        }
    }
}

fn load_design(path: &str) -> Result<Session, String> {
    let bytes = solidcraft_engine::io::vfs::read(path, solidcraft_engine::io::MAX_DESIGN_BYTES).map_err(|e| format!("{path}: {e}"))?;
    if !solidcraft_engine::io::is_design_container(&bytes) {
        return Err(format!("{path}: not supported yet: solidcraft-vr opens .solidcraft design files only (M0)"));
    }
    let doc = solidcraft_engine::io::read_design(&bytes).map_err(|e| format!("{path}: {e}"))?;
    let mut session = Session::new(doc);
    session.path = Some(path.to_owned());
    Ok(session)
}

/// An OpenXR pose's world position (converted to SolidCraft's millimetres) and the `(right, up,
/// back)` basis [`Quat::basis`] gives from its orientation: OpenXR's local pose axes (`+X`
/// right, `+Y` up, `-Z` forward) are exactly `Camera`'s own `right, up, back` convention, so no
/// conversion beyond the field order (`Quat` is `w, x, y, z`; `openxr::Quaternionf` is `x, y, z,
/// w`) is needed.
fn pose_basis(pose: &openxr::Posef) -> (Vec3, (Vec3, Vec3, Vec3)) {
    let p = pose.position;
    let o = pose.orientation;
    let pos = Vec3::new(f64::from(p.x) * MM_PER_M, f64::from(p.y) * MM_PER_M, f64::from(p.z) * MM_PER_M);
    let q = Quat { w: f64::from(o.w), x: f64::from(o.x), y: f64::from(o.y), z: f64::from(o.z) };
    (pos, q.basis())
}

/// The view matrix (world → eye space) for an eye at `pos` with basis `(right, up, back)`: the
/// same construction as `Camera::view`, generalised to a head-tracked basis instead of the
/// orbit camera's yaw/pitch/roll one.
fn view_matrix(pos: Vec3, (right, up, back): (Vec3, Vec3, Vec3)) -> Mat4 {
    Mat4([
        [right.x, up.x, back.x, 0.0],
        [right.y, up.y, back.y, 0.0],
        [right.z, up.z, back.z, 0.0],
        [-right.dot(pos), -up.dot(pos), -back.dot(pos), 1.0],
    ])
}

fn run(path: &str) -> Result<(), String> {
    let mut session = load_design(path)?;
    let (mut xr_session, graphics) = xr::session::open(APP_NAME).map_err(|e| e.to_string())?;
    log::info!("Vulkan adapter: {}", graphics.adapter.get_info().name);

    let mut renderer = render::VrRenderer::new(&graphics.device, xr::session::COLOR_FORMAT);
    let depth_format = renderer.depth_format();
    let mut eye_targets: [render::EyeTarget; 2] =
        [render::EyeTarget::new(&graphics.device, depth_format, 1, 1), render::EyeTarget::new(&graphics.device, depth_format, 1, 1)];

    loop {
        let Some(tick) = xr_session.poll().map_err(|e| e.to_string())? else {
            if !xr_session.running {
                // Not running yet: the session hasn't started (e.g. the headset hasn't been
                // put on), so there is nothing to render this tick.
                std::thread::sleep(std::time::Duration::from_millis(50));
                continue;
            }
            break; // asked to exit
        };

        for hand in &tick.hands {
            if !hand.trigger_pressed {
                continue;
            }
            let Some(pose) = hand.pose else { continue };
            let (origin, (_, _, back)) = pose_basis(&pose);
            if let Some(name) = pick::pick_body(&session, origin, back * -1.0) {
                session.selection = vec![Sel::Body { name }];
                log::info!("selected body {:?}", session.selection);
            } else {
                session.selection.clear();
            }
        }

        let scene = solidcraft_engine::view::scene(&session, &Camera::default());

        for (eye, target) in eye_targets.iter_mut().enumerate() {
            let eye_view = &tick.views[eye];
            let (image, width, height) = xr_session.eye_image(eye, eye_view.image_index);
            if target.width != width || target.height != height {
                *target = render::EyeTarget::new(&graphics.device, depth_format, width, height);
            }
            // `image` is the swapchain image this eye's `Session::poll` just acquired and
            // waited on, from the swapchain created on the device `xr::vulkan_interop::init`
            // returned — exactly `wrap_swapchain_image`'s contract.
            let Some(texture) = xr::vulkan_interop::wrap_swapchain_image(&graphics.device, image, xr::session::COLOR_FORMAT, width, height) else {
                log::error!("eye {eye}: device is not the Vulkan backend; skipping this frame's draw");
                continue;
            };
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

            let (eye_pos, basis) = pose_basis(&eye_view.pose);
            let fov = eye_view.fov;
            let proj = asymmetric_proj(
                f64::from(fov.angle_left),
                f64::from(fov.angle_right),
                f64::from(fov.angle_up),
                f64::from(fov.angle_down),
                NEAR_M * MM_PER_M,
                FAR_M * MM_PER_M,
            );
            let view_proj = proj.mul(&view_matrix(eye_pos, basis)).to_f32();
            renderer.draw_eye(&graphics.device, &graphics.queue, &view, target, &scene, view_proj, eye_pos.to_f32(), basis.2.to_f32(), true);
        }

        xr_session.end_frame(&tick).map_err(|e| e.to_string())?;
    }
    Ok(())
}
