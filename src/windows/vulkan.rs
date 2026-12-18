//! The Vulkan loader (vulkan-1.dll) that ggml's Vulkan backend calls on x64.
//! It comes with the graphics driver, not with Windows, and an old one lacks
//! Vulkan 1.1's functions: imported at load time, that stopped Hex before
//! `main` with a missing-entry-point dialog (#1240). The executable now
//! delay-loads it (build.rs), and `check` asks the loader for its version
//! before anything touches ggml. Without a Vulkan 1.2 loader, which ggml
//! needs, ggml never registers its Vulkan backend, so nothing calls into the
//! DLL and speech runs on the CPU. The window draws with DX12 and reaches
//! Vulkan only at run time, through wgpu.

use std::sync::atomic::{AtomicBool, Ordering};

/// This launch found no Vulkan 1.2 loader.
static MISSING: AtomicBool = AtomicBool::new(false);

/// After `restrict_dll_search`, before any thread starts: keeps ggml off
/// Vulkan unless the loader is new enough to run it.
pub(crate) fn check() {
    skip_obs_layer();
    if cfg!(not(target_arch = "x86_64"))
        || loader_version().is_some_and(|(major, minor)| (major, minor) >= (1, 2))
    {
        return;
    }
    MISSING.store(true, Ordering::Relaxed);
    unsafe extern "C" {
        fn _putenv_s(name: *const std::ffi::c_char, value: *const std::ffi::c_char) -> i32;
    }
    // ggml reads the C runtime's copy of the environment, which
    // `std::env::set_var` doesn't update. SAFETY: two NUL-terminated
    // strings, before any other thread starts.
    unsafe { _putenv_s(c"GGML_DISABLE_VULKAN".as_ptr(), c"1".as_ptr()) };
}

/// OBS Studio registers an implicit Vulkan layer, `VK_LAYER_OBS_HOOK`, whose
/// `graphics-hook64.dll` the loader puts into every Vulkan process, OBS
/// running or not. Hex keeps its Vulkan instance for as long as it runs, so
/// it held that DLL and OBS's installer could not replace it (#2818). Hex's
/// window draws with DX12, so OBS never captured it through that layer; the
/// layer's manifest names this variable as its off switch.
const OBS_LAYER_OFF: &str = "DISABLE_VULKAN_OBS_CAPTURE";

/// Before any thread starts: the loader reads the process environment when
/// ggml or wgpu creates an instance.
fn skip_obs_layer() {
    // SAFETY: before any other thread exists to read the environment.
    unsafe { std::env::set_var(OBS_LAYER_OFF, "1") };
}

/// This launch transcribes on the CPU because the graphics driver's Vulkan
/// is missing or too old.
pub(crate) fn missing() -> bool {
    MISSING.load(Ordering::Relaxed)
}

/// Before ggml starts its Vulkan backend: whether the loader lists a GPU.
/// A loader can find a driver's manifest and still list no device, answering
/// `VK_INCOMPLETE` with a count of 0 (#4173). ggml's device enumeration
/// retries for as long as the loader says `VK_INCOMPLETE`, so it spun at 100%
/// CPU forever and the listener never left "Enabling…". Without a GPU here,
/// this launch transcribes on the CPU, and Settings says the driver's Vulkan
/// is missing. Asked once per launch.
#[cfg(target_arch = "x86_64")]
pub(crate) fn lists_a_gpu() -> bool {
    static LISTS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *LISTS.get_or_init(|| {
        if missing() {
            return false;
        }
        match physical_device_count() {
            Ok(count) if count > 0 => true,
            Ok(_) => {
                MISSING.store(true, Ordering::Relaxed);
                tracing::warn!(
                    "the Vulkan loader lists no GPU; transcribing on the CPU (update or reinstall the GPU driver to use the GPU)"
                );
                false
            }
            Err(result) => {
                MISSING.store(true, Ordering::Relaxed);
                tracing::warn!(
                    result,
                    "the Vulkan loader could not list the GPUs; transcribing on the CPU (update or reinstall the GPU driver to use the GPU)"
                );
                false
            }
        }
    })
}

/// How many GPUs the Vulkan loader lists, or the `VkResult` that kept it
/// from answering. Only `VK_SUCCESS` counts: asked for a count alone, a
/// loader may not answer `VK_INCOMPLETE`, and one that does lists nothing
/// ggml could use (#4173).
#[cfg(target_arch = "x86_64")]
fn physical_device_count() -> Result<u32, i32> {
    use std::ffi::{c_char, c_void};
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

    /// `VK_ERROR_INITIALIZATION_FAILED`, for a loader without the functions.
    const UNAVAILABLE: i32 = -3;
    /// `VK_API_VERSION_1_2`, the version ggml asks for.
    const API_VERSION_1_2: u32 = (1 << 22) | (2 << 12);

    #[repr(C)]
    struct ApplicationInfo {
        s_type: i32,
        p_next: *const c_void,
        application_name: *const c_char,
        application_version: u32,
        engine_name: *const c_char,
        engine_version: u32,
        api_version: u32,
    }
    #[repr(C)]
    struct InstanceCreateInfo {
        s_type: i32,
        p_next: *const c_void,
        flags: u32,
        application_info: *const ApplicationInfo,
        enabled_layer_count: u32,
        enabled_layer_names: *const *const c_char,
        enabled_extension_count: u32,
        enabled_extension_names: *const *const c_char,
    }
    type Instance = *mut c_void;
    type CreateInstance =
        unsafe extern "system" fn(*const InstanceCreateInfo, *const c_void, *mut Instance) -> i32;
    type EnumeratePhysicalDevices =
        unsafe extern "system" fn(Instance, *mut u32, *mut *mut c_void) -> i32;
    type DestroyInstance = unsafe extern "system" fn(Instance, *const c_void);

    let name: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated name; `check` already loaded it.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return Err(UNAVAILABLE);
    }
    // SAFETY: a loaded module and NUL-terminated names.
    let (create, enumerate, destroy) = unsafe {
        (
            GetProcAddress(module, c"vkCreateInstance".as_ptr().cast()),
            GetProcAddress(module, c"vkEnumeratePhysicalDevices".as_ptr().cast()),
            GetProcAddress(module, c"vkDestroyInstance".as_ptr().cast()),
        )
    };
    let (Some(create), Some(enumerate), Some(destroy)) = (create, enumerate, destroy) else {
        return Err(UNAVAILABLE);
    };
    // SAFETY: the loader's exports with Vulkan's signatures for these names.
    let create: CreateInstance = unsafe { std::mem::transmute(create) };
    // SAFETY: as above.
    let enumerate: EnumeratePhysicalDevices = unsafe { std::mem::transmute(enumerate) };
    // SAFETY: as above.
    let destroy: DestroyInstance = unsafe { std::mem::transmute(destroy) };
    let application = ApplicationInfo {
        s_type: 0, // VK_STRUCTURE_TYPE_APPLICATION_INFO
        p_next: std::ptr::null(),
        application_name: c"Hex".as_ptr(),
        application_version: 0,
        engine_name: std::ptr::null(),
        engine_version: 0,
        api_version: API_VERSION_1_2,
    };
    let info = InstanceCreateInfo {
        s_type: 1, // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
        p_next: std::ptr::null(),
        flags: 0,
        application_info: &application,
        enabled_layer_count: 0,
        enabled_layer_names: std::ptr::null(),
        enabled_extension_count: 0,
        enabled_extension_names: std::ptr::null(),
    };
    let mut instance: Instance = std::ptr::null_mut();
    // SAFETY: valid create info that outlives the call, no allocator, and
    // one handle to write.
    let created = unsafe { create(&info, std::ptr::null(), &mut instance) };
    if created != 0 || instance.is_null() {
        return Err(if created != 0 { created } else { UNAVAILABLE });
    }
    let listed = list_physical_devices(instance, enumerate);
    // SAFETY: the instance this probe created, destroyed once.
    unsafe { destroy(instance, std::ptr::null()) };
    listed
}

/// Lists `instance`'s GPUs the way ggml does: a count, then the devices into
/// an array that size. Either call answering anything but `VK_SUCCESS`, or a
/// count of 0 from the second, would keep ggml retrying (#4173).
#[cfg(target_arch = "x86_64")]
fn list_physical_devices(
    instance: *mut std::ffi::c_void,
    enumerate: unsafe extern "system" fn(
        *mut std::ffi::c_void,
        *mut u32,
        *mut *mut std::ffi::c_void,
    ) -> i32,
) -> Result<u32, i32> {
    /// `VK_ERROR_INITIALIZATION_FAILED`, for a count no driver could mean.
    const IMPLAUSIBLE: i32 = -3;
    /// More GPUs than any machine Hex runs on.
    const MAX_DEVICES: u32 = 1024;
    let mut count = 0u32;
    // SAFETY: a live instance; a null array asks for the count alone.
    let listed = unsafe { enumerate(instance, &mut count, std::ptr::null_mut()) };
    if listed != 0 {
        return Err(listed);
    }
    if count == 0 {
        return Ok(0);
    }
    if count > MAX_DEVICES {
        return Err(IMPLAUSIBLE);
    }
    let mut devices = vec![std::ptr::null_mut(); count as usize];
    // SAFETY: a live instance and an array of `count` handles to fill.
    let listed = unsafe { enumerate(instance, &mut count, devices.as_mut_ptr()) };
    if listed != 0 { Err(listed) } else { Ok(count) }
}

/// The loader's Vulkan version, or `None` without vulkan-1.dll or with a
/// Vulkan 1.0 loader, which lacks `vkEnumerateInstanceVersion`.
fn loader_version() -> Option<(u32, u32)> {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let name: Vec<u16> = "vulkan-1.dll\0".encode_utf16().collect();
    // SAFETY: a NUL-terminated name. The library stays loaded for ggml.
    let module = unsafe { LoadLibraryW(name.as_ptr()) };
    if module.is_null() {
        return None;
    }
    // SAFETY: a loaded module and a NUL-terminated name.
    unsafe { GetProcAddress(module, c"vkGetPhysicalDeviceFeatures2".as_ptr().cast()) }?;
    // SAFETY: as above.
    let enumerate =
        unsafe { GetProcAddress(module, c"vkEnumerateInstanceVersion".as_ptr().cast()) }?;
    // SAFETY: Vulkan's `VkResult vkEnumerateInstanceVersion(uint32_t*)`.
    let enumerate: unsafe extern "system" fn(*mut u32) -> i32 =
        unsafe { std::mem::transmute(enumerate) };
    let mut version = 0u32;
    // SAFETY: writes one u32; 0 is VK_SUCCESS.
    if unsafe { enumerate(&mut version) } != 0 {
        return None;
    }
    Some(((version >> 22) & 0x7f, (version >> 12) & 0x3ff))
}
