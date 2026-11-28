//! A mega buffer (RUST-PLAN.md 2.2 "Mega buffers"): one GPU buffer for every mesh's vertices of one format, or for
//! every mesh's indices, sub-allocated by an offset allocator. A region (a lot, a street group, a land ring)
//! reserves its capacity at world build and allocates inside it, so streaming a group in and out never moves
//! another's data. The buffer grows by doubling into a new one, only when asked (behind the loading cover or a
//! streaming swap): `generation` then says that bind groups and bundles holding the old buffer are stale.

use super::alloc::Alloc;
use crate::device::Gpu;

pub struct Mega {
    pub buffer: wgpu::Buffer,
    alloc: Alloc,
    /// Bytes a unit (a vertex, an index).
    stride: u64,
    usage: wgpu::BufferUsages,
    label: &'static str,
    /// Bumped when the buffer is replaced by a larger one.
    pub generation: u32,
    /// The most units the device allows (its buffer size, and its storage binding size: cluster pulling binds the
    /// whole buffer as storage).
    limit: u32,
}

/// A region's reserved range of a mega buffer, allocated from like the buffer itself.
pub struct Reserved {
    base: u32,
    alloc: Alloc,
}

impl Reserved {
    /// `units` in a row inside the reservation (the buffer's own offset), or None when it is full.
    pub fn alloc(&mut self, units: u32) -> Option<u32> {
        self.alloc.alloc(units).map(|at| self.base + at)
    }

    pub fn free(&mut self, at: u32, units: u32) {
        self.alloc.free(at - self.base, units);
    }

    pub fn contains(&self, at: u32) -> bool {
        (self.base..self.base + self.alloc.size()).contains(&at)
    }

    pub fn used(&self) -> u32 {
        self.alloc.used()
    }
}

impl Mega {
    /// A buffer of `units` units of `stride` bytes (a multiple of 4), usable as `usage` and as storage.
    pub fn new(
        gpu: &Gpu,
        label: &'static str,
        stride: u64,
        units: u32,
        usage: wgpu::BufferUsages,
    ) -> Mega {
        let usage = usage
            | wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC;
        let bytes = gpu
            .limits
            .max_buffer_size
            .min(gpu.limits.max_storage_buffer_binding_size);
        let limit = (bytes / stride).min(u64::from(u32::MAX)) as u32;
        let units = units.clamp(1, limit);
        Mega {
            buffer: Self::make(&gpu.device, label, stride, units, usage),
            alloc: Alloc::new(units),
            stride,
            usage,
            label,
            generation: 0,
            limit,
        }
    }

    fn make(
        device: &wgpu::Device,
        label: &str,
        stride: u64,
        units: u32,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: u64::from(units) * stride,
            usage,
            mapped_at_creation: false,
        })
    }

    pub fn size(&self) -> u32 {
        self.alloc.size()
    }

    pub fn used(&self) -> u32 {
        self.alloc.used()
    }

    /// The buffer's size in bytes.
    pub fn bytes(&self) -> u64 {
        u64::from(self.size()) * self.stride
    }

    /// `units` in a row, or None when no free range is that long (`grow`, behind the cover).
    pub fn alloc(&mut self, units: u32) -> Option<u32> {
        self.alloc.alloc(units)
    }

    pub fn free(&mut self, at: u32, units: u32) {
        self.alloc.free(at, units);
    }

    /// A region's capacity: `units` in a row kept for it.
    pub fn reserve(&mut self, units: u32) -> Option<Reserved> {
        Some(Reserved {
            base: self.alloc.alloc(units)?,
            alloc: Alloc::new(units),
        })
    }

    /// A region's capacity given back (with everything allocated in it).
    pub fn release(&mut self, reserved: Reserved) {
        self.alloc.free(reserved.base, reserved.alloc.size());
    }

    /// A new buffer at least twice as large, with room for `units` more, the old one's bytes copied into it.
    /// False at the device's limit. Never in a drawn frame: every bind group and bundle holding the old buffer is
    /// stale after it.
    pub fn grow(&mut self, gpu: &Gpu, units: u32) -> bool {
        let was = self.size();
        let size = was
            .saturating_mul(2)
            .max(was.saturating_add(units))
            .min(self.limit);
        if size <= was {
            return false;
        }
        let buffer = Self::make(&gpu.device, self.label, self.stride, size, self.usage);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.buffer, 0, &buffer, 0, self.bytes());
        gpu.queue.submit([encoder.finish()]);
        self.buffer = buffer;
        self.alloc.grow(size);
        self.generation += 1;
        true
    }

    /// Writes `data` at unit `at`.
    pub fn write(&self, queue: &wgpu::Queue, at: u32, data: &[u8]) {
        queue.write_buffer(&self.buffer, u64::from(at) * self.stride, data);
    }
}
