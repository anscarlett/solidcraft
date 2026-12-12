//! Shares one Vulkan device between the OpenXR runtime and wgpu.
//!
//! OpenXR's Vulkan extension (`XR_KHR_vulkan_enable2`) requires the *application* to create the
//! Vulkan instance and device (through `xrCreateVulkanInstanceKHR`/`xrCreateVulkanDeviceKHR`, so
//! the runtime can demand the extensions and features it needs), then hands back raw Vulkan
//! handles for the session and for each swapchain image. There is no safe way to turn those
//! handles into `wgpu` types: it's FFI across a boundary wgpu's own public API doesn't cover,
//! using `wgpu_hal`'s raw-resource constructors (`Instance::from_hal`, `Device::device_from_raw`,
//! `Device::create_texture_from_hal`, ...) directly. This is the one file in the crate (and the
//! workspace outside the documented native-driver exceptions) allowed to do that, hence the
//! module-level allowance below rather than the workspace's usual `forbid`.
//!
//! The approach mirrors the community `bevy_mod_openxr` crate's Vulkan backend (MIT OR
//! Apache-2.0; its `graphics/vulkan.rs` was consulted directly while writing this), trimmed to
//! what a Linux/aarch64 target needs: no Android, macOS or D3D12 branches.

#![allow(unsafe_code)]

use std::ffi::CString;

use ash::vk::{self, Handle};

/// The Vulkan API version requested of both OpenXR and the physical device. 1.1 is the floor
/// wgpu's Vulkan backend expects; raised here to 1.2 since Steam Frame's SteamVR runtime (and
/// desktop Monado) both support it.
const VK_TARGET_VERSION: openxr::Version = openxr::Version::new(1, 2, 0);
const VK_TARGET_VERSION_RAW: u32 = vk::make_api_version(0, 1, 2, 0);

/// What [`init`] hands back: a `wgpu` device/queue/adapter sharing the Vulkan instance and
/// device the OpenXR runtime accepted, plus the raw handles `xrCreateSession` needs.
pub struct Graphics {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: wgpu::Adapter,
    pub session_create_info: openxr::vulkan::SessionCreateInfo,
}

#[derive(Debug)]
pub enum Error {
    Vulkan(vk::Result),
    Openxr(openxr::sys::Result),
    NoAdapter,
    NoGraphicsQueue,
    NulString,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Vulkan(e) => write!(f, "Vulkan error: {e}"),
            Error::Openxr(e) => write!(f, "OpenXR error: {e}"),
            Error::NoAdapter => write!(f, "wgpu found no adapter for the OpenXR runtime's Vulkan physical device"),
            Error::NoGraphicsQueue => write!(f, "the Vulkan physical device has no graphics queue family"),
            Error::NulString => write!(f, "an application string contained an embedded NUL byte"),
        }
    }
}

impl std::error::Error for Error {}

impl From<vk::Result> for Error {
    fn from(e: vk::Result) -> Self {
        Error::Vulkan(e)
    }
}

impl From<openxr::sys::Result> for Error {
    fn from(e: openxr::sys::Result) -> Self {
        Error::Openxr(e)
    }
}

impl From<wgpu_hal::InstanceError> for Error {
    fn from(_: wgpu_hal::InstanceError) -> Self {
        Error::Vulkan(vk::Result::ERROR_INITIALIZATION_FAILED)
    }
}

/// Checks the runtime's Vulkan version requirements against [`VK_TARGET_VERSION`].
pub fn check_requirements(xr_instance: &openxr::Instance, system: openxr::SystemId) -> Result<(), Error> {
    let reqs = xr_instance.graphics_requirements::<openxr::Vulkan>(system)?;
    if VK_TARGET_VERSION < reqs.min_api_version_supported || VK_TARGET_VERSION.major() > reqs.max_api_version_supported.major() {
        log::error!(
            "OpenXR runtime requires Vulkan > {}, < {}.0.0; SolidCraft VR requests {VK_TARGET_VERSION}",
            reqs.min_api_version_supported,
            reqs.max_api_version_supported.major() + 1
        );
    }
    Ok(())
}

/// Creates the Vulkan instance and device through the OpenXR runtime's own constructors (so it
/// accepts them for a session), then wraps them as an ordinary `wgpu::Device`/`Queue`/`Adapter`
/// sharing that same Vulkan instance and device underneath.
pub fn init(xr_instance: &openxr::Instance, system: openxr::SystemId, app_name: &str) -> Result<Graphics, Error> {
    check_requirements(xr_instance, system)?;

    // Safety: `vk_entry` only loads the system Vulkan loader's function table; it performs no
    // calls on its own. `ash::Entry::load` is unsafe because a stale/foreign loader could be
    // mapped into the process, which does not apply here.
    let vk_entry = unsafe { ash::Entry::load() }.map_err(|_| Error::Vulkan(vk::Result::ERROR_INITIALIZATION_FAILED))?;

    let flags = wgpu::InstanceFlags::default().with_env();
    let instance_exts = <wgpu_hal::vulkan::Api as wgpu_hal::Api>::Instance::desired_extensions(&vk_entry, VK_TARGET_VERSION_RAW, flags)?;
    let instance_ext_ptrs: Vec<*const std::os::raw::c_char> = instance_exts.iter().map(|s| s.as_ptr()).collect();

    let app_name_c = CString::new(app_name).map_err(|_| Error::NulString)?;
    let vk_app_info = vk::ApplicationInfo::default()
        .application_name(&app_name_c)
        .application_version(1)
        .engine_name(c"SolidCraft")
        .engine_version(1)
        .api_version(VK_TARGET_VERSION_RAW);
    let vk_instance_create_info = vk::InstanceCreateInfo::default().application_info(&vk_app_info).enabled_extension_names(&instance_ext_ptrs);

    // Safety: `create_vulkan_instance` calls through to the runtime's own `vkCreateInstance`
    // equivalent, with the function pointer it needs (`get_instance_proc_addr`) and a raw
    // `VkInstanceCreateInfo*` it never otherwise sees the type of. The runtime requires exactly
    // this shape (OpenXR's `XR_KHR_vulkan_enable2` contract); there is no safe wrapper for it.
    #[allow(clippy::missing_transmute_annotations)]
    let vk_instance_raw = unsafe {
        xr_instance
            .create_vulkan_instance(
                system,
                std::mem::transmute(vk_entry.static_fn().get_instance_proc_addr),
                (&raw const vk_instance_create_info).cast(),
            )?
            .map_err(vk::Result::from_raw)?
    };
    // Safety: `vk_instance_raw` was just created by the call above, through this same `vk_entry`.
    let vk_instance = unsafe { ash::Instance::load(vk_entry.static_fn(), vk::Instance::from_raw(vk_instance_raw as _)) };

    // Safety: the handle the runtime names as the physical device it wants us to use, for the
    // instance just created.
    let vk_physical_device =
        vk::PhysicalDevice::from_raw(unsafe { xr_instance.vulkan_graphics_device(system, vk_instance.handle().as_raw() as _)? } as _);

    let queue_family_index = unsafe { vk_instance.get_physical_device_queue_family_properties(vk_physical_device) }
        .into_iter()
        .position(|p| p.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .ok_or(Error::NoGraphicsQueue)? as u32;

    // wgpu-hal reports which device extensions/features it needs for this physical device; the
    // runtime's Vulkan device must be created with at least those, alongside what it swapchain
    // presentation itself needs (VK_KHR_swapchain and friends).
    let wgpu_vk_instance = unsafe {
        wgpu_hal::vulkan::Instance::from_raw(
            vk_entry.clone(),
            vk_instance.clone(),
            VK_TARGET_VERSION_RAW,
            0,
            None,
            instance_exts,
            flags,
            wgpu::MemoryBudgetThresholds::default(),
            false,
            None,
        )
    }
    .map_err(|_| Error::Vulkan(vk::Result::ERROR_INITIALIZATION_FAILED))?;
    let exposed_adapter = wgpu_vk_instance.expose_adapter(vk_physical_device).ok_or(Error::NoAdapter)?;
    let wgpu_features = exposed_adapter.features;
    let mut device_exts = exposed_adapter.adapter.required_device_extensions(wgpu_features);
    device_exts.extend([ash::khr::swapchain::NAME, ash::khr::timeline_semaphore::NAME, ash::khr::image_format_list::NAME]);
    device_exts.dedup();
    let device_ext_ptrs: Vec<*const std::os::raw::c_char> = device_exts.iter().map(|e| e.as_ptr()).collect();

    let mut enabled_features = exposed_adapter.adapter.physical_device_features(&device_exts, wgpu_features);
    let queue_priorities = [1.0_f32];
    let queue_create_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(queue_family_index).queue_priorities(&queue_priorities)];
    let vk_device_create_info = enabled_features
        .add_to_device_create(vk::DeviceCreateInfo::default().queue_create_infos(&queue_create_info))
        .enabled_extension_names(&device_ext_ptrs);

    // Safety: as `create_vulkan_instance` above, but for `xrCreateVulkanDeviceKHR`: the runtime
    // validates the device against the instance and physical device it handed back, using the
    // raw `VkDeviceCreateInfo*` it requires.
    #[allow(clippy::missing_transmute_annotations)]
    let vk_device_raw = unsafe {
        xr_instance
            .create_vulkan_device(
                system,
                std::mem::transmute(vk_entry.static_fn().get_instance_proc_addr),
                vk_physical_device.as_raw() as _,
                (&raw const vk_device_create_info).cast(),
            )?
            .map_err(vk::Result::from_raw)?
    };
    // Safety: `vk_device_raw` was just created by the call above, for `vk_instance`.
    let vk_device = unsafe { ash::Device::load(vk_instance.fp_v1_0(), vk::Device::from_raw(vk_device_raw as _)) };

    // Safety: `vk_device` was created with exactly `device_exts` and `enabled_features`, on the
    // queue family and physical device wgpu-hal just inspected above, as the contract requires.
    let wgpu_open_device = unsafe {
        exposed_adapter.adapter.device_from_raw(
            vk_device.clone(),
            None,
            &device_exts,
            wgpu_features,
            &wgpu::Limits::defaults(),
            &wgpu::MemoryHints::Performance,
            queue_family_index,
            0,
        )
    }
    .map_err(|_| Error::Vulkan(vk::Result::ERROR_DEVICE_LOST))?;

    // Safety: `wgpu_vk_instance` was built from the same `vk_entry`/`vk_instance` pair above.
    let wgpu_instance = unsafe { wgpu::Instance::from_hal::<wgpu_hal::api::Vulkan>(wgpu_vk_instance) };
    // Safety: `exposed_adapter` came from this same `wgpu_instance`'s underlying hal instance.
    let adapter = unsafe { wgpu_instance.create_adapter_from_hal(exposed_adapter) };
    let limits = adapter.limits();
    // Safety: `wgpu_open_device` was just opened above, on `adapter`'s physical device, with
    // features and limits consistent with what is requested here.
    let (device, queue) = unsafe {
        adapter.create_device_from_hal(
            wgpu_open_device,
            &wgpu::DeviceDescriptor {
                label: None,
                required_features: wgpu_features,
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::Performance,
                trace: wgpu::Trace::Off,
                experimental_features: wgpu::ExperimentalFeatures::enabled(),
            },
        )
    }
    .map_err(|_| Error::Vulkan(vk::Result::ERROR_INITIALIZATION_FAILED))?;

    Ok(Graphics {
        device,
        queue,
        adapter,
        session_create_info: openxr::vulkan::SessionCreateInfo {
            instance: vk_instance.handle().as_raw() as _,
            physical_device: vk_physical_device.as_raw() as _,
            device: vk_device.handle().as_raw() as _,
            queue_family_index,
            queue_index: 0,
        },
    })
}

/// Wraps one OpenXR swapchain image (a raw `VkImage` as a `u64`) as a `wgpu::Texture` on
/// `device`, which must be the device [`init`] returned (the one the OpenXR session was created
/// with). `format`/`width`/`height` must match the swapchain's own.
///
/// Safe to call, but not safe to misuse: `image` must be a valid, currently-acquired `VkImage`
/// from a swapchain created on this same Vulkan device, alive for as long as the returned
/// texture is used. `crate::xr::session::Session` only ever hands back an image index it just
/// acquired and waited on, from its own swapchain on this device, so that contract holds for
/// every caller in this app; it does not hold for an arbitrary `image`/`device` pair, which is
/// why the unsafe calls inside stay behind this crate's own module boundary rather than becoming
/// part of its public contract.
pub fn wrap_swapchain_image(device: &wgpu::Device, image: u64, format: wgpu::TextureFormat, width: u32, height: u32) -> Option<wgpu::Texture> {
    let vk_image = vk::Image::from_raw(image);
    let desc = wgpu_hal::TextureDescriptor {
        label: Some("steam-frame-eye"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUses::COLOR_TARGET | wgpu::TextureUses::COPY_DST,
        memory_flags: wgpu_hal::MemoryFlags::empty(),
        view_formats: vec![],
    };
    // Safety: delegated to the caller's own safety contract above; `device` is the one `init`
    // produced, so its hal device is the Vulkan device the image's swapchain was created on.
    let hal_device = unsafe { device.as_hal::<wgpu_hal::vulkan::Api>() }?;
    let hal_texture = unsafe { hal_device.texture_from_raw(vk_image, &desc, None, wgpu_hal::vulkan::TextureMemory::External) };
    let wgpu_desc = wgpu::TextureDescriptor {
        label: Some("steam-frame-eye"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    };
    // Safety: `hal_texture` was just created above, on `device`'s own hal device.
    Some(unsafe { device.create_texture_from_hal::<wgpu_hal::vulkan::Api>(hal_texture, &wgpu_desc, wgpu::TextureUses::COLOR_TARGET) })
}
