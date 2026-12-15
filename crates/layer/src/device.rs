//! The program's Vulkan devices, and what the layer remembers about each.

use ash::vk::{self, Handle};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

use crate::chain::SetDeviceLoaderData;
use crate::frame::Phase;
use crate::maps::{Table, held};
use crate::next::Next;
use crate::record::{Filter, Recording};
use crate::resources::{Buffer, Image, Pipeline, Shader, Targets, View};
use crate::sets::{Layout, Set, Template};

pub struct Instance {
    pub handle: vk::Instance,
    pub get: vk::PFN_vkGetInstanceProcAddr,
    pub api: u32,
}

impl Instance {
    /// # Safety
    /// `T` is the type of the function of that name.
    pub unsafe fn function<T: Copy>(&self, name: &std::ffi::CStr) -> Option<T> {
        const { assert!(size_of::<T>() == size_of::<usize>()) };
        // SAFETY: the instance is alive as long as it is in the list; `T` is as the caller says.
        unsafe { (self.get)(self.handle, name.as_ptr()).map(|f| std::mem::transmute_copy::<unsafe extern "system" fn(), T>(&f)) }
    }
}

/// A list short enough to look through on every call. Entries are never freed: a call that just
/// looked one up may still use it.
struct Few<T, const N: usize>([(AtomicUsize, AtomicPtr<T>); N]);

impl<T, const N: usize> Few<T, N> {
    const fn new() -> Self {
        Self([const { (AtomicUsize::new(0), AtomicPtr::new(std::ptr::null_mut())) }; N])
    }

    fn get(&self, key: usize) -> Option<&'static T> {
        for (k, v) in &self.0 {
            if k.load(Ordering::Acquire) == key {
                // SAFETY: only leaked boxes are stored.
                return unsafe { v.load(Ordering::Acquire).as_ref() };
            }
        }
        None
    }

    /// False when full.
    fn put(&self, key: usize, v: T) -> Result<&'static T, T> {
        static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
        let _one = held(&ONE_AT_A_TIME);
        for (k, p) in &self.0 {
            let now = k.load(Ordering::Acquire);
            if now == 0 || now == key {
                let v: &'static T = Box::leak(Box::new(v));
                p.store(std::ptr::from_ref(v).cast_mut(), Ordering::Release);
                k.store(key, Ordering::Release);
                return Ok(v);
            }
        }
        Err(v)
    }

    fn remove(&self, key: usize) {
        if let Some((k, _)) = self.0.iter().find(|(k, _)| k.load(Ordering::Acquire) == key) {
            k.store(0, Ordering::Release);
        }
    }
}

static INSTANCES: Few<Instance, 16> = Few::new();
static DEVICES: Few<Device, 16> = Few::new();

/// The loader writes the address of its function table at the start of every object calls are made
/// on; objects of one device (or instance) share it.
fn key(handle: u64) -> usize {
    let p = handle as *const usize;
    // SAFETY: the program passed a live handle of such an object.
    if p.is_null() { 0 } else { unsafe { *p } }
}

pub fn instance_of(handle: impl Handle) -> Option<&'static Instance> {
    Some(key(handle.as_raw())).filter(|k| *k != 0).and_then(|k| INSTANCES.get(k))
}

pub fn add_instance(i: Instance) -> bool {
    INSTANCES.put(key(i.handle.as_raw()), i).is_ok()
}

pub fn remove_instance(handle: vk::Instance) {
    INSTANCES.remove(key(handle.as_raw()));
}

/// The device a queue or command buffer belongs to, or the device itself.
#[inline]
pub fn of(handle: impl Handle) -> Option<&'static Device> {
    Some(key(handle.as_raw())).filter(|k| *k != 0).and_then(|k| DEVICES.get(k))
}

pub fn add(d: Device) -> bool {
    DEVICES.put(key(d.handle.as_raw()), d).is_ok()
}

pub fn remove(handle: vk::Device) {
    DEVICES.remove(key(handle.as_raw()));
}

#[derive(Default)]
pub struct Tables {
    pub buffers: Table<Buffer>,
    /// Memory the program can write to directly.
    pub open_memory: Table<()>,
    pub images: Table<Image>,
    pub views: Table<View>,
    pub shaders: Table<Shader>,
    pub pipelines: Table<Arc<Pipeline>>,
    pub render_passes: Table<Arc<Vec<Targets>>>,
    pub set_layouts: Table<Arc<Layout>>,
    pub pipeline_layouts: Table<Arc<Vec<Option<Arc<Layout>>>>>,
    pub templates: Table<Arc<Template>>,
    pub sets: Table<Set>,
    pub pools: Table<Vec<vk::DescriptorSet>>,
    pub recordings: Table<Recording>,
    /// Code of vertex shaders by name.
    pub code: Mutex<HashMap<u64, Arc<[u32]>>>,
}

pub struct Device {
    pub handle: vk::Device,
    pub next: Next,
    pub set_loader_data: Option<SetDeviceLoaderData>,
    pub memory: vk::PhysicalDeviceMemoryProperties,
    /// Formats the device can copy out of, asked once each.
    pub physical: vk::PhysicalDevice,
    pub format_properties: Option<vk::PFN_vkGetPhysicalDeviceFormatProperties>,
    pub copyable: Mutex<HashMap<i32, bool>>,
    pub name: String,
    pub api: u32,

    pub tables: Tables,
    numbers: AtomicU64,
    /// Bytes of vertex shader code kept.
    pub kept_code: AtomicUsize,
    /// Queue families by queue.
    pub families: Mutex<HashMap<u64, u32>>,

    /// Command buffers are looked at.
    pub watching: AtomicBool,
    /// Which draws of them.
    pub filter: Mutex<Arc<Filter>>,
    /// Frames shown, or batches sent off by a program without a window.
    pub frames: AtomicU64,
    pub has_window: AtomicBool,
    pub screen: [AtomicU32; 2],
    /// The frame that is being waited for or taken. `busy` says without the lock if there is one.
    pub phase: Mutex<Phase>,
    pub busy: AtomicBool,
    pub bell: Condvar,

    pub worker: Mutex<Option<JoinHandle<()>>>,
    pub started: AtomicBool,
    pub closing: AtomicBool,
    /// Something went wrong in here. The layer then only passes calls on.
    pub broken: AtomicBool,
}

impl Device {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        handle: vk::Device,
        next: Next,
        set_loader_data: Option<SetDeviceLoaderData>,
        memory: vk::PhysicalDeviceMemoryProperties,
        physical: vk::PhysicalDevice,
        format_properties: Option<vk::PFN_vkGetPhysicalDeviceFormatProperties>,
        name: String,
        api: u32,
    ) -> Self {
        Self {
            handle,
            next,
            set_loader_data,
            memory,
            physical,
            format_properties,
            copyable: Mutex::default(),
            name,
            api,
            tables: Tables::default(),
            numbers: AtomicU64::new(1),
            kept_code: AtomicUsize::new(0),
            families: Mutex::default(),
            watching: AtomicBool::new(false),
            filter: Mutex::default(),
            frames: AtomicU64::new(0),
            has_window: AtomicBool::new(false),
            screen: [const { AtomicU32::new(0) }; 2],
            phase: Mutex::new(Phase::Idle),
            busy: AtomicBool::new(false),
            bell: Condvar::new(),
            worker: Mutex::new(None),
            started: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            broken: AtomicBool::new(false),
        }
    }

    /// A number never given before, for objects and for writes.
    pub fn number(&self) -> u64 {
        self.numbers.fetch_add(1, Ordering::Relaxed)
    }

    /// Runs the layer's own part of a call. A fault in here must not reach the program.
    pub fn aside<R>(&self, f: impl FnOnce(&Tables) -> R) -> Option<R> {
        if self.broken.load(Ordering::Relaxed) {
            return None;
        }
        let r = catch_unwind(AssertUnwindSafe(|| f(&self.tables)));
        if r.is_err() {
            self.broken.store(true, Ordering::Relaxed);
            self.watching.store(false, Ordering::Relaxed);
        }
        r.ok()
    }

    /// Runs `f` on what is recorded of a command buffer, if it is being looked at.
    #[inline]
    pub fn record(&self, commands: vk::CommandBuffer, f: impl FnOnce(&mut Recording, &Tables)) {
        if self.watching() {
            self.aside(|t| t.recordings.with(commands.as_raw(), |r| f(r, t)));
        }
    }

    #[inline]
    pub fn watching(&self) -> bool {
        self.watching.load(Ordering::Relaxed)
    }

    pub fn closing(&self) -> bool {
        self.closing.load(Ordering::Acquire) || self.broken.load(Ordering::Relaxed)
    }

    /// Whether pictures of this format can be copied from at all.
    pub fn can_copy(&self, format: vk::Format) -> bool {
        if capture::probe::block(format.as_raw() as u32).is_none() {
            return false;
        }
        let Some(get) = self.format_properties else { return false };
        *held(&self.copyable).entry(format.as_raw()).or_insert_with(|| {
            let mut p = vk::FormatProperties::default();
            // SAFETY: the physical device outlives the device.
            unsafe { get(self.physical, format, &mut p) };
            p.optimal_tiling_features.contains(vk::FormatFeatureFlags::TRANSFER_SRC)
        })
    }
}

/// The next function of that name; gives the program an error if there is none, which cannot be as
/// the layer only stands before functions it found.
#[macro_export]
macro_rules! pass {
    ($d:expr, $f:ident, $($a:expr),*) => {
        match $d.next.$f {
            // SAFETY: the program's own arguments, or copies that live through the call.
            #[allow(clippy::macro_metavars_in_unsafe)]
            Some(f) => unsafe { f($($a),*) },
            None => Default::default(),
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_short_list_finds_replaces_and_forgets() {
        let l: Few<u32, 2> = Few::new();
        assert!(l.get(8).is_none());
        l.put(8, 1).unwrap();
        l.put(16, 2).unwrap();
        assert_eq!(l.put(24, 3), Err(3), "full");
        assert_eq!((l.get(8), l.get(16)), (Some(&1), Some(&2)));
        l.put(8, 4).unwrap();
        assert_eq!(l.get(8), Some(&4));
        l.remove(8);
        assert!(l.get(8).is_none());
        l.put(24, 3).unwrap();
        assert_eq!((l.get(24), l.get(16)), (Some(&3), Some(&2)));
    }
}
