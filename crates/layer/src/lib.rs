//! A Vulkan layer that lets the app see what a program draws.
//!
//! It stands between the program and the driver, passes every call on as it came, and keeps notes:
//! which buffers, textures, shaders and descriptor sets there are. When the app asks (and only
//! then) it watches one frame's command buffers, has the graphics card copy what the app wants to
//! see out of the program's buffers, and sends it over the local channel of [`capture`].
//!
//! The one change it makes to what the program asks for: buffers and sampled textures also get
//! the right to be copied from. Nothing the program draws, reads or stores is altered.
//!
//! * [`chain`]: the loader's structures. [`next`]: the functions of the next layer or the driver.
//! * [`device`]: the program's devices and the tables of notes; [`resources`], [`sets`] and
//!   [`record`] say what is in them.
//! * [`hooks`]: the calls the layer stands before.
//! * [`frame`]: one frame: which draws, what they read, where its copy lies. [`copy`]: the copying.
//! * [`worker`]: the thread that talks to the app.

mod chain;
mod copy;
mod device;
mod frame;
mod hooks;
mod maps;
mod next;
mod record;
mod resources;
mod sets;
mod worker;

use ash::vk;
use chain::{NEGOTIATE, NegotiateLayerInterface};
use device::{Device, Instance};
use next::Next;
use std::ffi::{CStr, c_char};

/// The version of the loader's interface this is written for; 2 is the first with this function.
const INTERFACE: u32 = 2;

/// The one function the loader looks for in the library.
///
/// # Safety
/// Called by the Vulkan loader.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkNegotiateLoaderLayerInterfaceVersion(p: *mut NegotiateLayerInterface) -> vk::Result {
    // SAFETY: the loader passes a structure of its own, checked by type.
    let Some(n) = (unsafe { p.as_mut() }).filter(|n| n.s_type == NEGOTIATE && n.version >= INTERFACE) else {
        return vk::Result::ERROR_INITIALIZATION_FAILED;
    };
    // A fault in here is caught where it happens and must not write into the program's output.
    std::panic::set_hook(Box::new(|_| {}));
    n.version = INTERFACE;
    n.get_instance_proc_addr = Some(get_instance_proc_addr);
    n.get_device_proc_addr = Some(get_device_proc_addr);
    n.get_physical_device_proc_addr = None;
    vk::Result::SUCCESS
}

/// Functions of the instance that the layer stands before.
fn instance_hook(name: &CStr) -> vk::PFN_vkVoidFunction {
    // SAFETY: only the types' names are lost; the caller casts them back.
    unsafe {
        if name == c"vkGetInstanceProcAddr" {
            Some(std::mem::transmute::<vk::PFN_vkGetInstanceProcAddr, unsafe extern "system" fn()>(get_instance_proc_addr))
        } else if name == c"vkGetDeviceProcAddr" {
            Some(std::mem::transmute::<vk::PFN_vkGetDeviceProcAddr, unsafe extern "system" fn()>(get_device_proc_addr))
        } else if name == c"vkCreateInstance" {
            Some(std::mem::transmute::<vk::PFN_vkCreateInstance, unsafe extern "system" fn()>(create_instance))
        } else if name == c"vkDestroyInstance" {
            Some(std::mem::transmute::<vk::PFN_vkDestroyInstance, unsafe extern "system" fn()>(destroy_instance))
        } else if name == c"vkCreateDevice" {
            Some(std::mem::transmute::<vk::PFN_vkCreateDevice, unsafe extern "system" fn()>(create_device))
        } else {
            None
        }
    }
}

unsafe extern "system" fn get_instance_proc_addr(instance: vk::Instance, name: *const c_char) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    // SAFETY: a name as Vulkan asks for.
    let n = unsafe { CStr::from_ptr(name) };
    if let Some(f) = instance_hook(n) {
        return Some(f);
    }
    let i = device::instance_of(instance)?;
    // SAFETY: the program's own arguments.
    let theirs = unsafe { (i.get)(instance, name) }?;
    next::hook(n).or(Some(theirs))
}

unsafe extern "system" fn get_device_proc_addr(handle: vk::Device, name: *const c_char) -> vk::PFN_vkVoidFunction {
    if name.is_null() {
        return None;
    }
    // SAFETY: a name as Vulkan asks for.
    let n = unsafe { CStr::from_ptr(name) };
    if n == c"vkGetDeviceProcAddr" {
        return instance_hook(n);
    }
    let d = device::of(handle)?;
    // SAFETY: the program's own arguments.
    let theirs = unsafe { (d.next.get_device_proc_addr?)(handle, name) }?;
    next::hook(n).or(Some(theirs))
}

unsafe extern "system" fn create_instance(
    info: *const vk::InstanceCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Instance,
) -> vk::Result {
    // SAFETY: arguments as the loader passes them.
    unsafe {
        let Some(get) = chain::instance_link(info) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
        let Some(create) = get(vk::Instance::null(), c"vkCreateInstance".as_ptr()) else {
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        };
        let create = std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkCreateInstance>(create);
        let r = create(info, alloc, out);
        if r == vk::Result::SUCCESS {
            let api = (*info).p_application_info.as_ref().map_or(0, |a| a.api_version).max(vk::API_VERSION_1_0);
            if !device::add_instance(Instance { handle: *out, get, api }) {
                if let Some(destroy) = get(*out, c"vkDestroyInstance".as_ptr()) {
                    std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkDestroyInstance>(destroy)(*out, alloc);
                }
                return vk::Result::ERROR_INITIALIZATION_FAILED;
            }
        }
        r
    }
}

unsafe extern "system" fn destroy_instance(instance: vk::Instance, alloc: *const vk::AllocationCallbacks) {
    if let Some(i) = device::instance_of(instance) {
        // SAFETY: the name and the type belong together; the arguments are the program's.
        let destroy = unsafe { i.function::<vk::PFN_vkDestroyInstance>(c"vkDestroyInstance") };
        device::remove_instance(instance);
        if let Some(f) = destroy {
            unsafe { f(instance, alloc) };
        }
    }
}

unsafe extern "system" fn create_device(
    physical: vk::PhysicalDevice,
    info: *const vk::DeviceCreateInfo,
    alloc: *const vk::AllocationCallbacks,
    out: *mut vk::Device,
) -> vk::Result {
    let Some(instance) = device::instance_of(physical) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
    // SAFETY: arguments as the loader passes them; names and types belong together.
    unsafe {
        let Some((get_i, get_d)) = chain::device_link(info) else { return vk::Result::ERROR_INITIALIZATION_FAILED };
        let set_loader_data = chain::device_loader_data(info);
        let Some(create) = get_i(instance.handle, c"vkCreateDevice".as_ptr()) else {
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        };
        let create = std::mem::transmute::<unsafe extern "system" fn(), vk::PFN_vkCreateDevice>(create);
        let r = create(physical, info, alloc, out);
        if r != vk::Result::SUCCESS {
            return r;
        }
        let mut memory = vk::PhysicalDeviceMemoryProperties::default();
        if let Some(f) = instance.function::<vk::PFN_vkGetPhysicalDeviceMemoryProperties>(c"vkGetPhysicalDeviceMemoryProperties") {
            f(physical, &mut memory);
        }
        let mut about = vk::PhysicalDeviceProperties::default();
        if let Some(f) = instance.function::<vk::PFN_vkGetPhysicalDeviceProperties>(c"vkGetPhysicalDeviceProperties") {
            f(physical, &mut about);
        }
        let name = about.device_name_as_c_str().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let next = Next::load(|n| get_d(*out, n.as_ptr()));
        let destroy = next.destroy_device;
        let formats = instance.function(c"vkGetPhysicalDeviceFormatProperties");
        if !device::add(Device::new(*out, next, set_loader_data, memory, physical, formats, name, instance.api)) {
            if let Some(f) = destroy {
                f(*out, alloc);
            }
            return vk::Result::ERROR_INITIALIZATION_FAILED;
        }
        r
    }
}
