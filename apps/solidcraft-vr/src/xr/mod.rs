//! OpenXR integration: the session/frame-loop lifecycle in [`session`] (safe Rust throughout),
//! and the Vulkan↔wgpu bridge in [`vulkan_interop`] — the one module in this app allowed
//! `unsafe` (see its doc comment).

pub mod session;
pub mod vulkan_interop;
