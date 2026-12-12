//! Draws the session's current [`solidcraft_render::Scene`] into one eye's swapchain image,
//! through the same pipelines the desktop viewport paints with
//! ([`solidcraft_gpu::view::Renderer`]) — just with a head-tracked view/projection matrix in
//! place of [`solidcraft_render::Camera`]'s orbit model, and drawing straight into the eye's own
//! texture instead of reading a picture back to the CPU (`solidcraft_gpu::capture::Capturer`'s
//! API, built for one-shot snapshots, would cost a GPU→CPU round trip every eye every frame —
//! far too slow for a headset's frame rate).
//!
//! M0 draws no background gradient and no selection highlight glow yet (both are private to
//! `solidcraft_gpu::capture`); a flat clear colour stands in for now.

use solidcraft_gpu::view::{Frame, GpuTarget, Renderer, SceneSlot};
use solidcraft_render::Scene;

/// A flat mid-grey: close to the viewport's own background gradient's midpoint, so a model
/// without its own background still reads clearly in a headset.
const CLEAR: wgpu::Color = wgpu::Color { r: 0.086, g: 0.094, b: 0.106, a: 1.0 };

pub struct EyeTarget {
    depth: wgpu::Texture,
    pub width: u32,
    pub height: u32,
}

impl EyeTarget {
    pub fn new(device: &wgpu::Device, depth_format: wgpu::TextureFormat, width: u32, height: u32) -> Self {
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("steam-frame-eye-depth"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: depth_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        EyeTarget { depth, width, height }
    }
}

pub struct VrRenderer {
    renderer: Renderer,
    depth_format: wgpu::TextureFormat,
    key: u64,
}

impl VrRenderer {
    pub fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let depth_format = solidcraft_gpu::depth_format(device, false);
        let target = GpuTarget { format: color_format, depth: Some(depth_format), samples: 1, tess: false };
        VrRenderer { renderer: Renderer::new(device, target, None), depth_format, key: 0 }
    }

    pub fn depth_format(&self) -> wgpu::TextureFormat {
        self.depth_format
    }

    /// Draws `scene` into `color_view` (one eye's swapchain image), from `view_proj` (clip space,
    /// `solidcraft_render::asymmetric_proj` composed with the eye's head-tracked view matrix),
    /// with `eye_pos`/`back` for lighting and the section cap, as
    /// `solidcraft_gpu::capture::Capturer` builds its own `Frame` for a desktop snapshot.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_eye(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color_view: &wgpu::TextureView,
        target: &EyeTarget,
        scene: &Scene,
        view_proj: [[f32; 4]; 4],
        eye_pos: [f32; 3],
        back: [f32; 3],
        perspective: bool,
    ) {
        self.key = self.key.wrapping_add(1);
        let slot: SceneSlot = std::sync::Arc::new(std::sync::Mutex::new(Some(solidcraft_gpu::capture::scene_geometry(scene))));
        let frame = Frame {
            product: false,
            key: self.key,
            slot,
            sketch_key: 0,
            sketch_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            hl_key: 0,
            hl_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            pv_key: 0,
            pv_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            pv_hide: false,
            view_proj,
            back,
            size_px: [target.width as f32, target.height as f32],
            clip: scene.clip.map_or([0.0; 4], |(n, d)| [n.x as f32, n.y as f32, n.z as f32, d as f32]),
            cap: [0.0, 0.0, 0.0, 0.0],
            images: Vec::new(),
            analysis: [0.0; 8],
            analysis_colors: [0.0; 36],
            access: None,
            outline: true,
            eye: [eye_pos[0], eye_pos[1], eye_pos[2], if perspective { 1.0 } else { 0.0 }],
            ao_radius: 0.0,
            ssaa: 1.0,
            hover_tint: [0.0; 3],
            selection_tint: [0.0; 3],
        };

        let depth_view = target.depth.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("steam-frame-eye") });
        self.renderer.prepare(device, queue, &mut encoder, &frame);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("steam-frame-eye"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLEAR), store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &depth_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(solidcraft_gpu::view::far_depth(solidcraft_gpu::view::reversed_depth(Some(self.depth_format)))),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.renderer.paint(&frame, &mut pass, [0.0, 0.0, target.width as f32, target.height as f32]);
        }
        queue.submit([encoder.finish()]);
    }
}
