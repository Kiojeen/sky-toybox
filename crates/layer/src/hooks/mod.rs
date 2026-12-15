//! The calls the layer stands before. Each passes the call on and notes what it needs.

pub mod commands;
pub mod make;
pub mod queue;

use ash::vk;

/// The elements of an array the program passed; none for a null pointer.
///
/// # Safety
/// `p` is null or points at `n` elements.
unsafe fn list<'a, T>(p: *const T, n: u32) -> &'a [T] {
    if p.is_null() || n == 0 { &[] } else { unsafe { std::slice::from_raw_parts(p, n as usize) } }
}

/// The structure of type `ty` in a chain.
///
/// # Safety
/// `p` starts a valid chain, and `T` is the structure `ty` names.
unsafe fn chained<'a, T>(p: *const std::ffi::c_void, ty: vk::StructureType) -> Option<&'a T> {
    let mut p = p.cast::<vk::BaseInStructure>();
    while !p.is_null() {
        unsafe {
            if (*p).s_type == ty {
                return Some(&*p.cast::<T>());
            }
            p = (*p).p_next;
        }
    }
    None
}
