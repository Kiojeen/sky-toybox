//! Descriptor sets: which buffers and textures a shader's bindings stand for.

use ash::vk;
use std::sync::Arc;

#[derive(Clone, Copy, Default, PartialEq)]
#[cfg_attr(test, derive(Debug))]
pub enum Slot {
    /// Nothing, or something the app has no use for, like a sampler.
    #[default]
    Empty,
    Buffer {
        buffer: vk::Buffer,
        offset: u64,
        range: u64,
        dynamic: bool,
        storage: bool,
    },
    Image {
        view: vk::ImageView,
        layout: vk::ImageLayout,
    },
}

/// Larger arrays are tables of everything the program has; their later elements are not followed.
const LONGEST: u32 = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayoutBinding {
    pub binding: u32,
    /// Place of its first element among the set's slots.
    first: u32,
    /// Elements in the layout, and how many of them are followed.
    count: u32,
    kept: u32,
    pub dynamic: bool,
}

/// Bindings in ascending order.
#[derive(Debug, Default, PartialEq)]
pub struct Layout {
    bindings: Vec<LayoutBinding>,
    slots: u32,
}

impl Layout {
    pub fn new(bindings: impl Iterator<Item = (u32, vk::DescriptorType, u32)>) -> Self {
        let mut all: Vec<_> = bindings.collect();
        all.sort_by_key(|b| b.0);
        let mut out = Self::default();
        for (binding, ty, count) in all {
            // The count of an inline block is in bytes, and it has no descriptor.
            let count = if ty == vk::DescriptorType::INLINE_UNIFORM_BLOCK { 0 } else { count };
            let kept = count.min(LONGEST);
            let dynamic = matches!(ty, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC | vk::DescriptorType::STORAGE_BUFFER_DYNAMIC);
            out.bindings.push(LayoutBinding { binding, first: out.slots, count, kept, dynamic });
            out.slots = out.slots.saturating_add(kept);
        }
        out
    }
}

#[derive(Clone)]
pub struct Set {
    layout: Arc<Layout>,
    slots: Vec<Slot>,
}

impl Set {
    pub fn new(layout: Arc<Layout>) -> Self {
        let slots = vec![Slot::Empty; layout.slots as usize];
        Self { layout, slots }
    }

    /// Runs `f` on the place of each of `count` descriptors from `element` of `binding` on. An
    /// update longer than its binding goes on in the next one.
    fn places(&self, binding: u32, element: u32, count: u32, mut f: impl FnMut(u32, Option<usize>)) {
        let mut at = self.layout.bindings.partition_point(|b| b.binding < binding);
        let mut element = element;
        for i in 0..count {
            while self.layout.bindings.get(at).is_some_and(|b| element >= b.count) {
                element -= self.layout.bindings[at].count;
                at += 1;
            }
            let Some(b) = self.layout.bindings.get(at) else { return };
            f(i, (element < b.kept).then_some((b.first + element) as usize));
            element += 1;
        }
    }

    pub fn write(&mut self, binding: u32, element: u32, count: u32, value: impl Fn(u32) -> Slot) {
        let mut at = Vec::new();
        self.places(binding, element, count, |i, place| at.extend(place.map(|p| (i, p))));
        for (i, p) in at {
            self.slots[p] = value(i);
        }
    }

    /// Reads for a copy to another set.
    pub fn read(&self, binding: u32, element: u32, count: u32) -> Vec<Slot> {
        let mut out = vec![Slot::Empty; count.min(LONGEST) as usize];
        self.places(binding, element, count.min(LONGEST), |i, place| {
            if let Some(p) = place {
                out[i as usize] = self.slots[p];
            }
        });
        out
    }

    pub fn has_layout(&self, l: &Arc<Layout>) -> bool {
        Arc::ptr_eq(&self.layout, l) || *self.layout == **l
    }

    pub fn dynamic_count(&self) -> usize {
        self.layout.bindings.iter().filter(|b| b.dynamic).map(|b| b.count as usize).sum()
    }

    /// Every descriptor in use with its binding and element, the dynamic offsets added in.
    /// Of an array only the first `most` elements.
    pub fn filled<'a>(&'a self, offsets: &'a [u32], most: u32) -> impl Iterator<Item = (u32, u32, Slot)> + 'a {
        let mut dynamic = 0usize;
        self.layout.bindings.iter().flat_map(move |b| {
            let base = dynamic;
            if b.dynamic {
                dynamic += b.count as usize;
            }
            (0..b.kept.min(most)).filter_map(move |e| {
                let slot = match self.slots[(b.first + e) as usize] {
                    Slot::Empty => return None,
                    Slot::Buffer { buffer, offset, range, dynamic: true, storage } => {
                        let more = offsets.get(base + e as usize).copied().unwrap_or(0);
                        Slot::Buffer { buffer, offset: offset.saturating_add(u64::from(more)), range, dynamic: true, storage }
                    }
                    s => s,
                };
                Some((b.binding, e, slot))
            })
        })
    }
}

/// One descriptor out of the program's own data, whose shape depends on its type.
///
/// # Safety
/// `data` points at a `VkDescriptorImageInfo` or `VkDescriptorBufferInfo` as `ty` asks for, or is null.
pub unsafe fn slot(ty: vk::DescriptorType, data: *const u8) -> Slot {
    use vk::DescriptorType as T;
    if data.is_null() {
        return Slot::Empty;
    }
    match ty {
        T::COMBINED_IMAGE_SAMPLER | T::SAMPLED_IMAGE => {
            let i = unsafe { data.cast::<vk::DescriptorImageInfo>().read_unaligned() };
            if i.image_view == vk::ImageView::null() { Slot::Empty } else { Slot::Image { view: i.image_view, layout: i.image_layout } }
        }
        T::UNIFORM_BUFFER | T::STORAGE_BUFFER | T::UNIFORM_BUFFER_DYNAMIC | T::STORAGE_BUFFER_DYNAMIC => {
            let b = unsafe { data.cast::<vk::DescriptorBufferInfo>().read_unaligned() };
            if b.buffer == vk::Buffer::null() {
                return Slot::Empty;
            }
            Slot::Buffer {
                buffer: b.buffer,
                offset: b.offset,
                range: b.range,
                dynamic: matches!(ty, T::UNIFORM_BUFFER_DYNAMIC | T::STORAGE_BUFFER_DYNAMIC),
                storage: matches!(ty, T::STORAGE_BUFFER | T::STORAGE_BUFFER_DYNAMIC),
            }
        }
        _ => Slot::Empty,
    }
}

/// Applies one `VkWriteDescriptorSet`.
///
/// # Safety
/// `w` is valid as Vulkan requires of it.
pub unsafe fn apply(set: &mut Set, w: &vk::WriteDescriptorSet) {
    use vk::DescriptorType as T;
    let (data, step) = match w.descriptor_type {
        T::COMBINED_IMAGE_SAMPLER | T::SAMPLED_IMAGE => (w.p_image_info.cast::<u8>(), size_of::<vk::DescriptorImageInfo>()),
        T::UNIFORM_BUFFER | T::STORAGE_BUFFER | T::UNIFORM_BUFFER_DYNAMIC | T::STORAGE_BUFFER_DYNAMIC => {
            (w.p_buffer_info.cast::<u8>(), size_of::<vk::DescriptorBufferInfo>())
        }
        T::INLINE_UNIFORM_BLOCK => return,
        _ => (std::ptr::null(), 0),
    };
    set.write(w.dst_binding, w.dst_array_element, w.descriptor_count, |i| {
        // SAFETY: the array has `descriptor_count` elements.
        if data.is_null() { Slot::Empty } else { unsafe { slot(w.descriptor_type, data.add(i as usize * step)) } }
    });
}

/// An update template's entries.
pub struct Template(pub Vec<vk::DescriptorUpdateTemplateEntry>);

impl Template {
    /// # Safety
    /// `data` holds what the template describes.
    pub unsafe fn apply(&self, set: &mut Set, data: *const u8) {
        for e in &self.0 {
            if e.descriptor_type == vk::DescriptorType::INLINE_UNIFORM_BLOCK {
                continue;
            }
            set.write(e.dst_binding, e.dst_array_element, e.descriptor_count, |i| {
                // SAFETY: as the entry says where each descriptor lies.
                unsafe { slot(e.descriptor_type, data.add(e.offset + i as usize * e.stride)) }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ash::vk::Handle;

    fn image(n: u64) -> Slot {
        Slot::Image { view: vk::ImageView::from_raw(n), layout: vk::ImageLayout::GENERAL }
    }

    fn layout() -> Arc<Layout> {
        use vk::DescriptorType as T;
        Arc::new(Layout::new(
            [
                (9, T::SAMPLED_IMAGE, 2),
                (0, T::UNIFORM_BUFFER_DYNAMIC, 1),
                (4, T::COMBINED_IMAGE_SAMPLER, 3),
                (2, T::UNIFORM_BUFFER_DYNAMIC, 2),
                (12, T::SAMPLED_IMAGE, 100_000),
            ]
            .into_iter(),
        ))
    }

    #[test]
    fn a_long_write_goes_on_in_the_next_binding() {
        let mut s = Set::new(layout());
        s.write(4, 1, 4, |i| image(u64::from(i) + 1));
        let got: Vec<_> = s.filled(&[], 16).collect();
        assert_eq!(got, [(4, 1, image(1)), (4, 2, image(2)), (9, 0, image(3)), (9, 1, image(4))]);
        assert_eq!(s.read(4, 2, 2), [image(2), image(3)]);
        // Past the end, and into the part of a huge array that is not kept.
        s.write(12, 99_990, 100, |_| image(9));
        s.write(77, 0, 5, |_| image(9));
        assert_eq!(s.filled(&[], 2000).count(), 4);
    }

    #[test]
    fn dynamic_offsets_go_to_dynamic_bindings_in_order() {
        let mut s = Set::new(layout());
        let buffer = |n: u64, offset: u64, dynamic| Slot::Buffer { buffer: vk::Buffer::from_raw(n), offset, range: 64, dynamic, storage: false };
        s.write(0, 0, 1, |_| buffer(1, 0, true));
        s.write(2, 0, 2, |i| buffer(2 + u64::from(i), 100, true));
        assert_eq!(s.dynamic_count(), 3);
        let got: Vec<_> = s.filled(&[256, 512, 1024], 16).map(|g| g.2).collect();
        assert_eq!(got, [buffer(1, 256, true), buffer(2, 612, true), buffer(3, 1124, true)]);
    }

    #[test]
    fn writes_and_templates_read_the_same() {
        let infos = [1u64, 2].map(|n| vk::DescriptorImageInfo {
            sampler: vk::Sampler::null(),
            image_view: vk::ImageView::from_raw(n),
            image_layout: vk::ImageLayout::GENERAL,
        });
        let mut a = Set::new(layout());
        let w = vk::WriteDescriptorSet::default().dst_binding(9).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&infos);
        unsafe { apply(&mut a, &w) };
        let mut b = Set::new(layout());
        let t = Template(vec![vk::DescriptorUpdateTemplateEntry {
            dst_binding: 9,
            dst_array_element: 0,
            descriptor_count: 2,
            descriptor_type: vk::DescriptorType::SAMPLED_IMAGE,
            offset: 0,
            stride: size_of::<vk::DescriptorImageInfo>(),
        }]);
        unsafe { t.apply(&mut b, infos.as_ptr().cast()) };
        assert_eq!(a.slots, b.slots);
        assert_eq!(a.filled(&[], 16).count(), 2);
    }
}
