//! A table of rows on the CPU with its copy in a storage buffer (RUST-PLAN.md 2.2 "Instances", pass 1): the CPU
//! keeps the rows, a write marks its rows dirty, and `flush` uploads the dirty ranges merged (ranges with a gap
//! under 4 KB become one; at most `MAX_WRITES` uploads a table a frame: each is a glue call and a staging copy).
//! A table that outgrows its buffer gets a new one of twice the size (`generation` says so: bind groups and bundles
//! that hold the old one are made again); that happens behind the loading cover or a streaming swap, never in play.

use bytemuck::Pod;
use std::marker::PhantomData;
use std::ops::Range;

/// Dirty ranges closer than this are uploaded as one (bytes).
pub const MERGE_GAP: u64 = 4096;
/// Uploads a table makes in one flush, at most.
pub const MAX_WRITES: usize = 8;

/// Merges row ranges: sorted, overlapping and near ones (a gap under `gap` rows) joined, then the smallest gaps
/// closed until at most `max` are left.
pub fn merge_ranges(dirty: &mut Vec<Range<u32>>, gap: u32, max: usize) {
    dirty.retain(|r| r.start < r.end);
    dirty.sort_unstable_by_key(|r| r.start);
    // (In place: a frame's flush allocates nothing.)
    let mut kept = 0;
    for i in 0..dirty.len() {
        let r = dirty[i].clone();
        if kept > 0 && r.start <= dirty[kept - 1].end.saturating_add(gap) {
            dirty[kept - 1].end = dirty[kept - 1].end.max(r.end);
        } else {
            dirty[kept] = r;
            kept += 1;
        }
    }
    dirty.truncate(kept);
    while dirty.len() > max.max(1) {
        let i = (1..dirty.len())
            .min_by_key(|i| dirty[*i].start - dirty[*i - 1].end)
            .expect("more than one range");
        dirty[i - 1].end = dirty[i].end;
        dirty.remove(i);
    }
}

pub struct Table<T> {
    pub rows: Vec<T>,
    pub buffer: wgpu::Buffer,
    /// Rows the buffer holds.
    capacity: u32,
    dirty: Vec<Range<u32>>,
    /// Bumped when the buffer is replaced by a larger one.
    pub generation: u32,
    usage: wgpu::BufferUsages,
    label: &'static str,
    row: PhantomData<T>,
}

impl<T: Pod> Table<T> {
    const SIZE: u64 = std::mem::size_of::<T>() as u64;

    /// A table with room for `capacity` rows (at least one) in a storage buffer (`usage` added).
    pub fn new(
        device: &wgpu::Device,
        label: &'static str,
        capacity: u32,
        usage: wgpu::BufferUsages,
    ) -> Table<T> {
        let usage = usage | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let capacity = capacity.max(1);
        Table {
            rows: Vec::new(),
            buffer: Self::make(device, label, capacity, usage),
            capacity,
            dirty: Vec::new(),
            generation: 0,
            usage,
            label,
            row: PhantomData,
        }
    }

    fn make(
        device: &wgpu::Device,
        label: &str,
        capacity: u32,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: u64::from(capacity) * Self::SIZE,
            usage,
            mapped_at_creation: false,
        })
    }

    pub fn len(&self) -> u32 {
        self.rows.len() as u32
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    /// The buffer's size in bytes.
    pub fn bytes(&self) -> u64 {
        u64::from(self.capacity) * Self::SIZE
    }

    /// A new last row; its index.
    pub fn push(&mut self, row: T) -> u32 {
        self.rows.push(row);
        let i = self.len() - 1;
        self.mark(i..i + 1);
        i
    }

    /// Row `i` written.
    pub fn set(&mut self, i: u32, row: T) {
        self.rows[i as usize] = row;
        self.mark(i..i + 1);
    }

    /// Row `i` to change in place.
    pub fn edit(&mut self, i: u32) -> &mut T {
        self.mark(i..i + 1);
        &mut self.rows[i as usize]
    }

    /// The table is `len` rows long (new ones zeroed).
    pub fn resize(&mut self, len: u32) {
        let was = self.len();
        self.rows.resize(len as usize, T::zeroed());
        if len > was {
            self.mark(was..len);
        }
    }

    /// Rows `range` were written through `rows`.
    pub fn mark(&mut self, range: Range<u32>) {
        if let Some(last) = self.dirty.last_mut()
            && range.start <= last.end
            && range.start >= last.start
        {
            // (Rows written in order: one range, not one a row.)
            last.end = last.end.max(range.end);
            return;
        }
        self.dirty.push(range);
    }

    /// The rows written since the last `flush`.
    pub fn dirty(&self) -> &[Range<u32>] {
        &self.dirty
    }

    /// Uploads what changed through `write` (`Frame::write` in a frame, the queue's outside one). Whether the
    /// buffer is a new one.
    pub fn flush(
        &mut self,
        device: &wgpu::Device,
        mut write: impl FnMut(&wgpu::Buffer, u64, &[u8]),
    ) -> bool {
        let grown = self.len() > self.capacity;
        if grown {
            self.capacity = self.len().next_power_of_two();
            self.buffer = Self::make(device, self.label, self.capacity, self.usage);
            self.generation += 1;
            self.dirty.clear();
            self.dirty.push(0..self.len());
        }
        let gap = (MERGE_GAP / Self::SIZE) as u32;
        merge_ranges(&mut self.dirty, gap, MAX_WRITES);
        for r in self.dirty.drain(..) {
            let rows = &self.rows[r.start as usize..(r.end as usize).min(self.rows.len())];
            write(
                &self.buffer,
                u64::from(r.start) * Self::SIZE,
                bytemuck::cast_slice(rows),
            );
        }
        grown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_ranges_merge_under_the_gap_and_stay_few() {
        let mut d = vec![10..12, 0..2, 11..20, 80..81, 300..310];
        merge_ranges(&mut d, 64, 8);
        assert_eq!(d, [0..81, 300..310], "near ranges are one upload");
        let mut d: Vec<_> = (0..20).map(|i| i * 1000..i * 1000 + 1).collect();
        d.push(5010..5011);
        merge_ranges(&mut d, 64, 8);
        assert_eq!(d.len(), 8, "at most 8 uploads");
        assert_eq!((d[0].start, d.last().unwrap().end), (0, 19_001));
        let mut d = vec![5..5, 7..9];
        merge_ranges(&mut d, 0, 8);
        assert_eq!(d.len(), 1);
        assert_eq!(d[0], 7..9);
    }
}
