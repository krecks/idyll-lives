//! The sim link's browser side (RUST-PLAN.md 1.2): the shared snapshot's triple buffer, and the form its messages
//! take on the port. A port of web/src/core/snapshot.ts:221-299 (A-03).
//!
//! The shared snapshot is a triple buffer: three slots, each the Int32 number of the sim step it shows (padded) and
//! then the snapshot's floats. The writer (the sim worker) fills a slot of its own, the reader (the client) copies
//! out of a slot of its own, and the third is the newest one written, waiting: each side swaps its slot for that one
//! with an atomic exchange. Neither ever touches a slot the other has, so the reader can't see one half written. (A
//! seqlock, checking a counter before and after a plain copy, isn't safe in JavaScript: nothing keeps the copy's
//! reads between the two checks, and on ARM they can move past the second.) The reader copies only the rows the
//! snapshot's counts say are used (`Rows`).
//!
//! A message on the port is an array: the JSON (UTF-8 bytes, `client_base::protocol_worker`) and then its binary
//! parts, each buffer transferred (`post`, `open`).

use client_base::snapshot_layout::SnapshotLayout;
use js_sys::{
    Array, ArrayBuffer, Atomics, Float32Array, Int32Array, Reflect, SharedArrayBuffer, Uint8Array,
};
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

const SLOT_HEADER_BYTES: u32 = 16;
/// Bytes before the slots: the Int32 state, the waiting slot (0..2) plus `FRESH` while it's newer than what the
/// reader has.
const SHARED_HEADER_BYTES: u32 = 16;
const FRESH: i32 = 4;
const SLOTS: usize = 3;

fn slot_bytes(capacity: usize) -> u32 {
    SLOT_HEADER_BYTES + capacity as u32 * 4
}

/// The bytes of the shared snapshot for `capacity` floats.
pub fn byte_length(capacity: usize) -> u32 {
    SHARED_HEADER_BYTES + SLOTS as u32 * slot_bytes(capacity)
}

/// The state word and the three slots, as both sides see them.
pub trait Slots {
    fn load(&self) -> i32;
    fn exchange(&self, value: i32) -> i32;
    /// Slot `slot` set to `src` (from its start), showing sim step `step`.
    fn write(&self, slot: usize, step: i32, src: &[f32]);
    fn step(&self, slot: usize) -> i32;
    /// `into` filled from slot `slot`'s floats at `from`.
    fn copy(&self, slot: usize, from: usize, into: &mut [f32]);
}

/// The writer's side. The buffer starts zeroed: slot 0 waiting (not fresh), the reader holding slot 1 and the
/// writer slot 2.
pub struct Writer<S> {
    slots: S,
    own: usize,
}

impl<S: Slots> Writer<S> {
    pub fn new(slots: S) -> Self {
        Writer { slots, own: 2 }
    }

    /// `step`: the sim step it shows (snapshots published between steps, after a command, repeat it).
    pub fn write(&mut self, src: &[f32], step: i32) {
        self.slots.write(self.own, step, src);
        // (The exchange publishes the writes before it; the slot that was waiting is the writer's now.)
        self.own = (self.slots.exchange(self.own as i32 | FRESH) & !FRESH) as usize;
    }
}

/// Where a snapshot's used floats are: the header, the residents' and servers' rows, the cars', their ways', the
/// signal heads'. (Rows past the counts are stale; nothing reads them.)
#[derive(Debug, Clone, PartialEq)]
pub struct Rows {
    capacity: usize,
    header_len: usize,
    sim_stride: usize,
    sim_count: usize,
    staff_count: Option<usize>,
    /// `[base, stride, count index, trail field, trail length field]`.
    cars: Option<[usize; 5]>,
    /// `[base, stride]`.
    trails: Option<[usize; 2]>,
    /// `[base, stride, count index]`.
    lights: Option<[usize; 3]>,
}

impl Rows {
    /// Every float (a buffer of `capacity` floats read whole).
    pub fn whole(capacity: usize) -> Rows {
        Rows {
            capacity,
            header_len: capacity,
            sim_stride: 0,
            sim_count: usize::MAX,
            staff_count: None,
            cars: None,
            trails: None,
            lights: None,
        }
    }

    pub fn of(layout: &SnapshotLayout) -> Rows {
        let n = |v: f64| v as usize;
        let h = &layout.header;
        Rows {
            capacity: n(layout.capacity),
            header_len: n(layout.header_len),
            sim_stride: n(layout.sim_stride),
            sim_count: n(h.sim_count),
            staff_count: h.staff_count.map(n),
            cars: match (layout.car_base, layout.car_stride, h.car_count, &layout.car) {
                (Some(base), Some(stride), Some(count), Some(car)) => Some([
                    n(base),
                    n(stride),
                    n(count),
                    car.trail.map_or(usize::MAX, n),
                    car.trail_len.map_or(usize::MAX, n),
                ]),
                _ => None,
            },
            trails: layout
                .trail_base
                .zip(layout.trail_stride)
                .map(|(b, s)| [n(b), n(s)]),
            lights: match (layout.light_base, layout.light_stride, h.light_count) {
                (Some(base), Some(stride), Some(count)) => Some([n(base), n(stride), n(count)]),
                _ => None,
            },
        }
    }

    /// `into` given the used floats, each run through `copy(from, into[from..to])`: the header first, which says how
    /// many rows follow, and the cars before their ways.
    fn fill(&self, into: &mut [f32], copy: &mut dyn FnMut(usize, &mut [f32])) {
        let end = self.capacity.min(into.len());
        let mut run = |into: &mut [f32], from: usize, len: usize| {
            let to = from.saturating_add(len).min(end);
            if from < to {
                copy(from, &mut into[from..to]);
            }
        };
        run(into, 0, self.header_len);
        // (A count is a float: NaN or below 0 comes out 0.)
        let count = |into: &[f32], at: usize| into.get(at).map_or(0, |&v| v as usize);
        let rows = count(into, self.sim_count) + self.staff_count.map_or(0, |i| count(into, i));
        run(into, self.header_len, rows.saturating_mul(self.sim_stride));
        if let Some([base, stride, at, trail, trail_len]) = self.cars {
            let cars = count(into, at).min(end.saturating_sub(base) / stride.max(1));
            run(into, base, cars * stride);
            if let Some([trail_base, trail_stride]) = self.trails {
                let points = (0..cars)
                    .map(|i| {
                        let row = base + i * stride;
                        let field = |f: usize| count(into, row.saturating_add(f));
                        field(trail).saturating_add(field(trail_len))
                    })
                    .max()
                    .unwrap_or(0);
                run(into, trail_base, points.saturating_mul(trail_stride));
            }
        }
        if let Some([base, stride, at]) = self.lights {
            run(into, base, count(into, at).saturating_mul(stride));
        }
    }
}

/// The reader's side (the client): copies the newest snapshot out, its used rows only.
pub struct Reader<S> {
    slots: S,
    own: usize,
    rows: Rows,
    /// The sim step of the snapshot last read.
    pub step: i32,
}

impl<S: Slots> Reader<S> {
    pub fn new(slots: S, rows: Rows) -> Self {
        Reader {
            slots,
            own: 1,
            rows,
            step: 0,
        }
    }

    /// Copies the newest snapshot into `into`. False if nothing new has been written since the last read.
    pub fn read(&mut self, into: &mut [f32]) -> bool {
        if self.slots.load() & FRESH == 0 {
            return false;
        }
        // (The exchange sees everything written before the writer's: the slot is whole, and the writer's no more.)
        self.own = (self.slots.exchange(self.own as i32) & !FRESH) as usize;
        let (slots, own) = (&self.slots, self.own);
        self.rows
            .fill(into, &mut |from, part| slots.copy(own, from, part));
        self.step = self.slots.step(own);
        true
    }
}

/// The slots of a `SharedArrayBuffer` (views made once: a shared buffer is never detached).
pub struct Shared {
    state: Int32Array,
    steps: [Int32Array; SLOTS],
    data: [Float32Array; SLOTS],
}

impl Shared {
    /// A new zeroed buffer for `capacity` floats.
    pub fn create(capacity: usize) -> (SharedArrayBuffer, Shared) {
        let buffer = SharedArrayBuffer::new(byte_length(capacity));
        let shared = Shared::over(&buffer, capacity);
        (buffer, shared)
    }

    pub fn over(buffer: &SharedArrayBuffer, capacity: usize) -> Shared {
        let at = |i: usize| SHARED_HEADER_BYTES + i as u32 * slot_bytes(capacity);
        Shared {
            state: Int32Array::new_with_byte_offset_and_length(buffer, 0, 1),
            steps: std::array::from_fn(|i| {
                Int32Array::new_with_byte_offset_and_length(buffer, at(i), 1)
            }),
            data: std::array::from_fn(|i| {
                Float32Array::new_with_byte_offset_and_length(
                    buffer,
                    at(i) + SLOT_HEADER_BYTES,
                    capacity as u32,
                )
            }),
        }
    }
}

impl Slots for Shared {
    fn load(&self) -> i32 {
        Atomics::load(&self.state, 0).unwrap_or(0)
    }

    fn exchange(&self, value: i32) -> i32 {
        Atomics::exchange(&self.state, 0, value).unwrap_or(0)
    }

    fn write(&self, slot: usize, step: i32, src: &[f32]) {
        let len = src.len().min(self.data[slot].length() as usize);
        self.data[slot]
            .subarray(0, len as u32)
            .copy_from(&src[..len]);
        self.steps[slot].set_index(0, step);
    }

    fn step(&self, slot: usize) -> i32 {
        self.steps[slot].get_index(0)
    }

    fn copy(&self, slot: usize, from: usize, into: &mut [f32]) {
        self.data[slot]
            .subarray(from as u32, (from + into.len()) as u32)
            .copy_to(into);
    }
}

/// `bytes` as a new `Uint8Array` (a copy out of wasm memory, to be transferred).
pub fn bytes(bytes: &[u8]) -> Uint8Array {
    Uint8Array::from(bytes)
}

/// Posts a message: `json`, then `parts` (typed arrays, a shared buffer, null), every non-shared buffer
/// transferred (they are the receiver's after this).
pub fn post(port: &MessagePort, json: &[u8], parts: &[JsValue]) -> Result<(), JsValue> {
    let message = Array::new();
    let transfer = Array::new();
    let head = bytes(json);
    transfer.push(&head.buffer());
    message.push(&head);
    for part in parts {
        message.push(part);
        if ArrayBuffer::is_view(part) {
            let buffer = Reflect::get(part, &"buffer".into())?;
            // (A shared buffer cannot be in a transfer list; it is shared as it is.)
            if buffer.is_instance_of::<ArrayBuffer>() {
                transfer.push(&buffer);
            }
        }
    }
    port.post_message_with_transferable(&message, &transfer)
}

/// A message's JSON bytes and its parts (`post`'s form); None for anything else.
pub fn open(data: &JsValue) -> Option<(Vec<u8>, Vec<JsValue>)> {
    let message = data.dyn_ref::<Array>()?;
    let head = message.get(0).dyn_into::<Uint8Array>().ok()?;
    Some((head.to_vec(), message.iter().skip(1).collect()))
}

/// A part as text (UTF-8 bytes), else None.
pub fn text(part: &JsValue) -> Option<String> {
    String::from_utf8(part.dyn_ref::<Uint8Array>()?.to_vec()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::sync::atomic::{AtomicI32, Ordering};

    /// The slots in plain memory, for the protocol's tests.
    struct Plain {
        state: AtomicI32,
        slots: RefCell<Vec<(i32, Vec<f32>)>>,
    }

    impl Plain {
        fn new(capacity: usize) -> Plain {
            Plain {
                state: AtomicI32::new(0),
                slots: RefCell::new(vec![(0, vec![0.0; capacity]); SLOTS]),
            }
        }
    }

    impl Slots for &Plain {
        fn load(&self) -> i32 {
            self.state.load(Ordering::SeqCst)
        }
        fn exchange(&self, value: i32) -> i32 {
            self.state.swap(value, Ordering::SeqCst)
        }
        fn write(&self, slot: usize, step: i32, src: &[f32]) {
            let mut slots = self.slots.borrow_mut();
            slots[slot].0 = step;
            slots[slot].1[..src.len()].copy_from_slice(src);
        }
        fn step(&self, slot: usize) -> i32 {
            self.slots.borrow()[slot].0
        }
        fn copy(&self, slot: usize, from: usize, into: &mut [f32]) {
            into.copy_from_slice(&self.slots.borrow()[slot].1[from..from + into.len()]);
        }
    }

    const CAPACITY: usize = 8;

    // workerProtocol "shared snapshot": the reader gets the newest snapshot, once.
    #[test]
    fn the_reader_gets_the_newest_snapshot_once() {
        let plain = Plain::new(CAPACITY);
        let mut writer = Writer::new(&plain);
        let mut reader = Reader::new(&plain, Rows::whole(CAPACITY));
        let mut into = [0.0; CAPACITY];
        assert!(!reader.read(&mut into));
        for step in 1..=5 {
            writer.write(&[step as f32; CAPACITY], step);
            if step == 3 {
                continue;
            }
            assert!(reader.read(&mut into));
            assert_eq!(reader.step, step);
            assert_eq!(into, [step as f32; CAPACITY]);
            assert!(!reader.read(&mut into));
        }
    }

    // workerProtocol "shared snapshot": several writes between reads: the newest, whole.
    #[test]
    fn several_writes_between_reads_the_newest_whole() {
        let plain = Plain::new(CAPACITY);
        let mut writer = Writer::new(&plain);
        let mut reader = Reader::new(&plain, Rows::whole(CAPACITY));
        let mut into = [0.0; CAPACITY];
        for round in 1..50 {
            for k in 0..(round % 4) + 1 {
                let step = round * 10 + k;
                writer.write(&[step as f32; CAPACITY], step);
            }
            assert!(reader.read(&mut into));
            assert!(into.iter().all(|&v| v == into[0]));
            assert_eq!(into[0], reader.step as f32);
            assert_eq!(reader.step, round * 10 + (round % 4));
        }
    }

    #[test]
    fn only_the_used_rows_are_copied() {
        // Header of 4: residents' count at 0, servers' at 1, cars' at 2, lights' at 3. Rows of 2 from 4 (room for 3),
        // cars of 3 from 10 (trail, length at 1, 2; room for 2), ways of 1 from 16 (room for 4), lights of 1 from 20.
        let layout: SnapshotLayout = serde_json::from_str(
            r#"{"capacity":22,"headerLen":4,"simStride":2,"maxSims":3,
            "header":{"simCount":0,"staffCount":1,"carCount":2,"lightCount":3},
            "carBase":10,"carStride":3,"car":{"trail":1,"trailLen":2},"trailBase":16,"trailStride":1,
            "lightBase":20,"lightStride":1}"#,
        )
        .unwrap();
        let mut src: Vec<f32> = (0..22).map(|i| 100.0 + i as f32).collect();
        src[..4].copy_from_slice(&[1.0, 1.0, 1.0, 1.0]);
        // The one car's way: points 1 and 2.
        src[11] = 1.0;
        src[12] = 2.0;
        let plain = Plain::new(22);
        let mut writer = Writer::new(&plain);
        let mut reader = Reader::new(&plain, Rows::of(&layout));
        writer.write(&src, 1);
        let mut into = vec![-1.0; 22];
        assert!(reader.read(&mut into));
        let copied: Vec<usize> = (0..22).filter(|&i| into[i] != -1.0).collect();
        assert_eq!(copied, [0, 1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 16, 17, 18, 20]);
        assert!(copied.iter().all(|&i| into[i] == src[i]));
        // Counts past the room are held to the buffer, a NaN or negative one is none.
        let mut huge = src.clone();
        huge[..4].copy_from_slice(&[1e9, f32::NAN, -3.0, 1e9]);
        writer.write(&huge, 2);
        let mut into = vec![-1.0; 22];
        assert!(reader.read(&mut into));
        let copied: Vec<usize> = (0..22).filter(|&i| into[i] != -1.0).collect();
        assert_eq!(copied, (0..22).collect::<Vec<_>>());
    }

    #[test]
    fn the_buffer_holds_the_header_and_three_slots() {
        assert_eq!(byte_length(176_688), 16 + 3 * (16 + 176_688 * 4));
    }
}
