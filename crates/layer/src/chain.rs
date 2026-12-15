//! The loader's side of a layer: the structures it passes and how to find the next link.
//! ash leaves these out, as only layers need them.

use ash::vk;
use std::ffi::c_void;

pub type SetDeviceLoaderData = unsafe extern "system" fn(vk::Device, *mut c_void) -> vk::Result;

#[repr(C)]
pub struct NegotiateLayerInterface {
    pub s_type: i32,
    pub p_next: *mut c_void,
    pub version: u32,
    pub get_instance_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
    pub get_device_proc_addr: Option<vk::PFN_vkGetDeviceProcAddr>,
    pub get_physical_device_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
}

/// `LAYER_NEGOTIATE_INTERFACE_STRUCT`.
pub const NEGOTIATE: i32 = 1;
/// `VkLayerFunction`.
const LINK: i32 = 0;
const LOADER_DATA: i32 = 1;

#[repr(C)]
pub struct InstanceLink {
    next: *mut InstanceLink,
    pub get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    get_physical_device_proc_addr: Option<vk::PFN_vkGetInstanceProcAddr>,
}

#[repr(C)]
pub struct DeviceLink {
    next: *mut DeviceLink,
    pub get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    pub get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
}

/// `VkLayerInstanceCreateInfo` and `VkLayerDeviceCreateInfo`: the same shape, with a pointer whose
/// meaning `function` tells.
#[repr(C)]
struct CreateInfo {
    s_type: vk::StructureType,
    p_next: *const c_void,
    function: i32,
    what: *mut c_void,
}

unsafe fn find(mut p: *const c_void, s_type: vk::StructureType, function: i32) -> Option<*mut CreateInfo> {
    while !p.is_null() {
        let c = p.cast::<CreateInfo>();
        // SAFETY: every structure in a chain starts with its type and the next one. `function` is
        // only read once the type says this is the loader's own.
        unsafe {
            if (*c).s_type == s_type && (*c).function == function {
                return Some(c.cast_mut());
            }
            p = (*c).p_next;
        }
    }
    None
}

/// The next layer's link. Moves the chain on, as that layer expects to find its own link first.
///
/// # Safety
/// `info` is what the loader passed to `vkCreateInstance`.
pub unsafe fn instance_link(info: *const vk::InstanceCreateInfo) -> Option<vk::PFN_vkGetInstanceProcAddr> {
    unsafe {
        let c = find((*info).p_next, vk::StructureType::LOADER_INSTANCE_CREATE_INFO, LINK)?;
        let link = (*c).what.cast::<InstanceLink>();
        let get = (!link.is_null()).then(|| (*link).get_instance_proc_addr)?;
        (*c).what = (*link).next.cast();
        Some(get)
    }
}

/// As [`instance_link`], for `vkCreateDevice`.
///
/// # Safety
/// `info` is what the loader passed to `vkCreateDevice`.
pub unsafe fn device_link(info: *const vk::DeviceCreateInfo) -> Option<(vk::PFN_vkGetInstanceProcAddr, vk::PFN_vkGetDeviceProcAddr)> {
    unsafe {
        let c = find((*info).p_next, vk::StructureType::LOADER_DEVICE_CREATE_INFO, LINK)?;
        let link = (*c).what.cast::<DeviceLink>();
        let get = (!link.is_null()).then(|| ((*link).get_instance_proc_addr, (*link).get_device_proc_addr))?;
        (*c).what = (*link).next.cast();
        Some(get)
    }
}

/// The loader's function that makes a command buffer of the layer's own usable.
///
/// # Safety
/// As [`device_link`].
pub unsafe fn device_loader_data(info: *const vk::DeviceCreateInfo) -> Option<SetDeviceLoaderData> {
    unsafe {
        let c = find((*info).p_next, vk::StructureType::LOADER_DEVICE_CREATE_INFO, LOADER_DATA)?;
        // SAFETY: with this `function` the pointer is a function of this type, or null.
        std::mem::transmute::<*mut c_void, Option<SetDeviceLoaderData>>((*c).what)
    }
}
