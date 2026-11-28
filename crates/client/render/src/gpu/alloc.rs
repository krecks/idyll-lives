//! The offset allocator of the mega buffers and of the batch and slot ranges (RUST-PLAN.md 2.2 "Mega buffers"):
//! first fit over a free list kept in offset order, neighbours joined when freed. Units are the caller's
//! (vertices, indices, rows).

/// Free and used ranges of `size` units.
#[derive(Clone, Debug)]
pub struct Alloc {
    /// Free ranges `(offset, length)`, by offset, never touching.
    free: Vec<(u32, u32)>,
    size: u32,
}

impl Alloc {
    pub fn new(size: u32) -> Alloc {
        Alloc {
            free: if size > 0 { vec![(0, size)] } else { vec![] },
            size,
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn used(&self) -> u32 {
        self.size - self.free.iter().map(|(_, len)| len).sum::<u32>()
    }

    /// `len` units in a row, or None when no free range is that long.
    pub fn alloc(&mut self, len: u32) -> Option<u32> {
        if len == 0 {
            return Some(0);
        }
        let i = self.free.iter().position(|(_, free)| *free >= len)?;
        let (offset, free) = self.free[i];
        if free == len {
            self.free.remove(i);
        } else {
            self.free[i] = (offset + len, free - len);
        }
        Some(offset)
    }

    /// Gives back `len` units at `offset` (a range `alloc` gave).
    pub fn free(&mut self, offset: u32, len: u32) {
        if len == 0 {
            return;
        }
        let i = self.free.partition_point(|(at, _)| *at < offset);
        debug_assert!(i == self.free.len() || offset + len <= self.free[i].0);
        debug_assert!(i == 0 || self.free[i - 1].0 + self.free[i - 1].1 <= offset);
        let joins_next = i < self.free.len() && self.free[i].0 == offset + len;
        let joins_last = i > 0 && self.free[i - 1].0 + self.free[i - 1].1 == offset;
        match (joins_last, joins_next) {
            (true, true) => {
                self.free[i - 1].1 += len + self.free[i].1;
                self.free.remove(i);
            }
            (true, false) => self.free[i - 1].1 += len,
            (false, true) => self.free[i] = (offset, len + self.free[i].1),
            (false, false) => self.free.insert(i, (offset, len)),
        }
    }

    /// More room at the end: `size` units in all.
    pub fn grow(&mut self, size: u32) {
        if size > self.size {
            let (at, len) = (self.size, size - self.size);
            self.size = size;
            self.free(at, len);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allocates_frees_and_joins() {
        let mut a = Alloc::new(100);
        let (x, y, z) = (
            a.alloc(10).unwrap(),
            a.alloc(20).unwrap(),
            a.alloc(30).unwrap(),
        );
        assert_eq!((x, y, z, a.used()), (0, 10, 30, 60));
        assert_eq!(a.alloc(50), None, "40 left");
        a.free(y, 20);
        assert_eq!(a.alloc(15), Some(10), "first fit in the hole");
        a.free(10, 15);
        a.free(x, 10);
        a.free(z, 30);
        assert_eq!((a.used(), a.free.len()), (0, 1), "all joined again");
        assert_eq!(a.alloc(100), Some(0));
        a.grow(150);
        assert_eq!(a.alloc(50), Some(100));
        assert_eq!(a.alloc(0), Some(0));
    }
}
