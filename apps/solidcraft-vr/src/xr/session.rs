//! The OpenXR instance/session lifecycle: event polling, the per-eye swapchains, head and
//! controller poses, and the one trigger action M0 needs (body selection). All safe Rust: the
//! `openxr` crate's own API covers everything here. The Vulkan↔wgpu bridge lives in
//! [`super::vulkan_interop`], the one file in the app that needs `unsafe`.
//!
//! The interaction-profile paths and the `XR_VALVE_frame_controller_interaction` extension are
//! Steam Frame's own controller binding, with the Oculus Touch profile bound in parallel as a
//! fallback for a desktop OpenXR runtime (Monado's simulated controller) that doesn't know the
//! Valve extension. Both profiles bind the same actions, so the rest of the app never looks at
//! which one is active.

use openxr as xr;

const FRAME_PROFILE: &str = "/interaction_profiles/valve/frame_controller_valve";
const TOUCH_PROFILE: &str = "/interaction_profiles/oculus/touch_controller";
const FRAME_EXTENSION: &str = "XR_VALVE_frame_controller_interaction";

const VIEW_TYPE: xr::ViewConfigurationType = xr::ViewConfigurationType::PRIMARY_STEREO;
const VIEW_COUNT: usize = 2;
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

#[derive(Debug)]
pub enum Error {
    Openxr(xr::sys::Result),
    Graphics(super::vulkan_interop::Error),
    NoHmd,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Openxr(e) => write!(f, "OpenXR error: {e}"),
            Error::Graphics(e) => write!(f, "{e}"),
            Error::NoHmd => write!(f, "the OpenXR runtime reports no head-mounted display"),
        }
    }
}

impl std::error::Error for Error {}

impl From<xr::sys::Result> for Error {
    fn from(e: xr::sys::Result) -> Self {
        Error::Openxr(e)
    }
}

impl From<super::vulkan_interop::Error> for Error {
    fn from(e: super::vulkan_interop::Error) -> Self {
        Error::Graphics(e)
    }
}

/// One eye's view this frame: where it is, what it should see, and the index of the swapchain
/// image already acquired and waited-on, ready to draw into.
pub struct EyeView {
    pub pose: xr::Posef,
    pub fov: xr::Fovf,
    pub image_index: u32,
}

struct Eye {
    swapchain: xr::Swapchain<xr::Vulkan>,
    images: Vec<u64>,
    width: u32,
    height: u32,
}

/// One hand's controller state this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hand {
    pub pose: Option<xr::Posef>,
    pub trigger: f32,
    /// The trigger crossed the press threshold this frame (edge, not level): what a selection
    /// should act on, so holding the trigger down doesn't repeat it.
    pub trigger_pressed: bool,
}

const TRIGGER_THRESHOLD: f32 = 0.7;

pub struct Session {
    instance: xr::Instance,
    session: xr::Session<xr::Vulkan>,
    frame_wait: xr::FrameWaiter,
    frame_stream: xr::FrameStream<xr::Vulkan>,
    stage: xr::Space,
    eyes: [Eye; VIEW_COUNT],
    action_set: xr::ActionSet,
    grip_action: xr::Action<xr::Posef>,
    trigger_action: xr::Action<f32>,
    hand_spaces: [xr::Space; 2],
    hand_trigger_prev: [f32; 2],
    blend_mode: xr::EnvironmentBlendMode,
    event_storage: xr::EventDataBuffer,
    pub running: bool,
}

/// The device and Vulkan session-creation parameters, so the caller can wrap swapchain images
/// into `wgpu::Texture`s with [`super::vulkan_interop::wrap_swapchain_image`].
pub struct Graphics {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: wgpu::Adapter,
}

/// Loads the system's OpenXR loader (e.g. the Steam Frame's SteamVR-provided
/// `libopenxr_loader.so`, found through the runtime's usual `active_runtime.json`/
/// `XR_RUNTIME_JSON` discovery). `Entry::load` is `unsafe` in the `openxr` crate with no safe
/// alternative (it maps a system library whose ABI the type system cannot vouch for, the same
/// reasoning `ash::Entry::load` rests on in `vulkan_interop`); it performs no calls on its own,
/// so wrapping it here is the whole of its risk.
#[allow(unsafe_code)]
fn load_entry() -> Result<xr::Entry, xr::LoadError> {
    unsafe { xr::Entry::load() }
}

/// Starts the OpenXR session on the Vulkan instance/device/physical device
/// [`super::vulkan_interop::init`] built for this exact `system`. `Session::create_session` is
/// `unsafe` because the runtime trusts the caller to have created that graphics state exactly
/// to its own requirements; `vulkan_interop::init` already does, so this wrapper's only job is
/// keeping that one call out of the main flow above, alongside this module's other exception.
#[allow(unsafe_code)]
fn create_session(
    instance: &xr::Instance,
    system: xr::SystemId,
    info: &xr::vulkan::SessionCreateInfo,
) -> xr::Result<(xr::Session<xr::Vulkan>, xr::FrameWaiter, xr::FrameStream<xr::Vulkan>)> {
    unsafe { instance.create_session::<xr::Vulkan>(system, info) }
}

/// Opens the OpenXR instance, the shared Vulkan/wgpu device, and the session, and creates one
/// swapchain per eye. `app_name` is the application name OpenXR and Vulkan both report.
pub fn open(app_name: &str) -> Result<(Session, Graphics), Error> {
    let entry = load_entry().map_err(|_| Error::NoHmd)?;
    let available = entry.enumerate_extensions()?;
    if !available.khr_vulkan_enable2 {
        return Err(Error::NoHmd);
    }
    let mut extensions = xr::ExtensionSet::default();
    extensions.khr_vulkan_enable2 = true;
    let has_frame_profile = available.other.iter().any(|e| e.as_slice() == FRAME_EXTENSION.as_bytes());
    if has_frame_profile {
        extensions.other.push(FRAME_EXTENSION.as_bytes().to_vec());
    } else {
        log::info!("OpenXR runtime doesn't advertise {FRAME_EXTENSION}; binding the Touch profile only");
    }
    let instance = entry.create_instance(
        &xr::ApplicationInfo {
            application_name: app_name,
            application_version: 1,
            engine_name: "SolidCraft",
            engine_version: 1,
            api_version: xr::Version::new(1, 0, 0),
        },
        &extensions,
        &[],
    )?;
    let system = instance.system(xr::FormFactor::HEAD_MOUNTED_DISPLAY).map_err(|_| Error::NoHmd)?;
    let blend_mode = instance.enumerate_environment_blend_modes(system, VIEW_TYPE)?.first().copied().unwrap_or(xr::EnvironmentBlendMode::OPAQUE);

    let graphics = super::vulkan_interop::init(&instance, system, app_name)?;
    let (session, frame_wait, frame_stream) = create_session(&instance, system, &graphics.session_create_info)?;

    let action_set = instance.create_action_set("solidcraft_vr", "SolidCraft VR", 0)?;
    let grip_action = action_set.create_action::<xr::Posef>("grip_pose", "Controller pose", &[])?;
    let trigger_action = action_set.create_action::<f32>("trigger", "Trigger", &[])?;

    let path = |s: &str| instance.string_to_path(s);
    let left_grip = path("/user/hand/left/input/grip/pose")?;
    let right_grip = path("/user/hand/right/input/grip/pose")?;
    let left_trigger = path("/user/hand/left/input/trigger/value")?;
    let right_trigger = path("/user/hand/right/input/trigger/value")?;
    let bindings = [
        xr::Binding::new(&grip_action, left_grip),
        xr::Binding::new(&grip_action, right_grip),
        xr::Binding::new(&trigger_action, left_trigger),
        xr::Binding::new(&trigger_action, right_trigger),
    ];
    if has_frame_profile {
        instance.suggest_interaction_profile_bindings(path(FRAME_PROFILE)?, &bindings)?;
    }
    instance.suggest_interaction_profile_bindings(path(TOUCH_PROFILE)?, &bindings)?;
    session.attach_action_sets(&[&action_set])?;

    let left_space = grip_action.create_space(&session, left_grip, xr::Posef::IDENTITY)?;
    let right_space = grip_action.create_space(&session, right_grip, xr::Posef::IDENTITY)?;
    let stage = session.create_reference_space(xr::ReferenceSpaceType::STAGE, xr::Posef::IDENTITY)?;

    let view_configs = instance.enumerate_view_configuration_views(system, VIEW_TYPE)?;
    let mut eyes = Vec::with_capacity(VIEW_COUNT);
    for view in view_configs.iter().take(VIEW_COUNT) {
        let (width, height) = (view.recommended_image_rect_width, view.recommended_image_rect_height);
        let swapchain = session.create_swapchain(&xr::SwapchainCreateInfo {
            create_flags: xr::SwapchainCreateFlags::EMPTY,
            usage_flags: xr::SwapchainUsageFlags::COLOR_ATTACHMENT | xr::SwapchainUsageFlags::SAMPLED,
            format: ash_format_of(COLOR_FORMAT),
            sample_count: 1,
            width,
            height,
            face_count: 1,
            array_size: 1,
            mip_count: 1,
        })?;
        let images = swapchain.enumerate_images()?;
        eyes.push(Eye { swapchain, images, width, height });
    }
    let eyes: [Eye; VIEW_COUNT] = eyes.try_into().map_err(|_| Error::NoHmd)?;

    Ok((
        Session {
            instance,
            session,
            frame_wait,
            frame_stream,
            stage,
            eyes,
            action_set,
            grip_action,
            trigger_action,
            hand_spaces: [left_space, right_space],
            hand_trigger_prev: [0.0; 2],
            blend_mode,
            event_storage: xr::EventDataBuffer::new(),
            running: false,
        },
        Graphics { device: graphics.device, queue: graphics.queue, adapter: graphics.adapter },
    ))
}

fn ash_format_of(format: wgpu::TextureFormat) -> u32 {
    match format {
        wgpu::TextureFormat::Rgba8UnormSrgb => 43, // VK_FORMAT_R8G8B8A8_SRGB
        _ => 37,                                   // VK_FORMAT_R8G8B8A8_UNORM, a safe fallback
    }
}

/// One iteration of the frame loop: polls events, waits for the runtime's turn to render, and
/// locates the head and both hands for this frame. `None` while the session isn't running yet
/// (between launch and the user putting the headset on) or asked to exit; the caller should
/// skip rendering and call this again next tick either way.
pub struct Tick {
    pub predicted_display_time: xr::Time,
    pub views: [EyeView; VIEW_COUNT],
    pub hands: [Hand; 2],
}

impl Session {
    pub fn poll(&mut self) -> Result<Option<Tick>, Error> {
        while let Some(event) = self.instance.poll_event(&mut self.event_storage)? {
            if let xr::Event::SessionStateChanged(e) = event {
                match e.state() {
                    xr::SessionState::READY => {
                        self.session.begin(VIEW_TYPE)?;
                        self.running = true;
                    }
                    xr::SessionState::STOPPING => {
                        self.session.end()?;
                        self.running = false;
                    }
                    xr::SessionState::EXITING | xr::SessionState::LOSS_PENDING => return Ok(None),
                    _ => {}
                }
            }
        }
        if !self.running {
            return Ok(None);
        }

        let frame_state = self.frame_wait.wait()?;
        self.frame_stream.begin()?;
        if !frame_state.should_render {
            self.frame_stream.end(frame_state.predicted_display_time, self.blend_mode, &[])?;
            return Ok(None);
        }

        self.session.sync_actions(&[(&self.action_set).into()])?;
        let mut hands = [Hand::default(); 2];
        for (i, space) in self.hand_spaces.iter().enumerate() {
            let location = space.locate(&self.stage, frame_state.predicted_display_time)?;
            let active = self.grip_action.is_active(&self.session, xr::Path::NULL).unwrap_or(false);
            if active && location.location_flags.contains(xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID) {
                hands[i].pose = Some(location.pose);
            }
            let trigger = self.trigger_action.state(&self.session, xr::Path::NULL)?;
            hands[i].trigger = trigger.current_state;
            hands[i].trigger_pressed = trigger.current_state >= TRIGGER_THRESHOLD && self.hand_trigger_prev[i] < TRIGGER_THRESHOLD;
            self.hand_trigger_prev[i] = trigger.current_state;
        }

        let (_, views) = self.session.locate_views(VIEW_TYPE, frame_state.predicted_display_time, &self.stage)?;
        let mut eye_views = Vec::with_capacity(VIEW_COUNT);
        for (eye, view) in self.eyes.iter_mut().zip(views.iter()) {
            eye.swapchain.wait_image(xr::Duration::INFINITE)?;
            let image_index = eye.swapchain.acquire_image()?;
            eye_views.push(EyeView { pose: view.pose, fov: view.fov, image_index });
        }
        let eye_views: [EyeView; VIEW_COUNT] = eye_views.try_into().map_err(|_| Error::NoHmd)?;

        Ok(Some(Tick { predicted_display_time: frame_state.predicted_display_time, views: eye_views, hands }))
    }

    /// The raw swapchain image (a `VkImage` as `u64`) and this eye's resolution, for
    /// [`super::vulkan_interop::wrap_swapchain_image`].
    pub fn eye_image(&self, eye: usize, image_index: u32) -> (u64, u32, u32) {
        let e = &self.eyes[eye];
        (e.images[image_index as usize], e.width, e.height)
    }

    /// Finishes the frame started by the [`Tick`] from [`Session::poll`]: releases both eyes'
    /// swapchain images and tells the runtime what to present.
    pub fn end_frame(&mut self, tick: &Tick) -> Result<(), Error> {
        for eye in &mut self.eyes {
            eye.swapchain.release_image()?;
        }
        let views: Vec<xr::CompositionLayerProjectionView<xr::Vulkan>> = tick
            .views
            .iter()
            .zip(self.eyes.iter())
            .map(|(view, eye)| {
                xr::CompositionLayerProjectionView::new().pose(view.pose).fov(view.fov).sub_image(
                    xr::SwapchainSubImage::new().swapchain(&eye.swapchain).image_array_index(0).image_rect(xr::Rect2Di {
                        offset: xr::Offset2Di { x: 0, y: 0 },
                        extent: xr::Extent2Di { width: eye.width as i32, height: eye.height as i32 },
                    }),
                )
            })
            .collect();
        let layer = xr::CompositionLayerProjection::new().space(&self.stage).views(&views);
        self.frame_stream.end(tick.predicted_display_time, self.blend_mode, &[&layer])?;
        Ok(())
    }
}
