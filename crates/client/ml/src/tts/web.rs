//! The speech runtime's pack streamed in the ML worker (`Loader`): to the GPU (fetch → `DecompressionStream` → staging
//! → `writeBuffer`); only its CPU section stays in wasm memory.

use super::gpu::GpuBackend;
use crate::spike::pack::{self, meta_num};
use std::cell::RefCell;
use std::rc::Rc;

/// Bytes staged before a `writeBuffer` (wasm memory never shrinks: kept small).
pub(crate) const STAGE: usize = 2 << 20;

/// The pack streamed: its header first, the GPU section to the weights buffer in `STAGE` chunks, the rest kept.
pub(crate) struct Loader {
    pub(crate) head: Vec<u8>,
    pub(crate) header: Option<pack::Header>,
    pub(crate) gpu_end: usize,
    pub(crate) at: usize,
    pub(crate) stage: Vec<u8>,
    pub(crate) staged_at: usize,
    pub(crate) tail: Vec<u8>,
    pub(crate) backend: Rc<RefCell<GpuBackend>>,
}

impl Loader {
    pub(crate) fn flush(&mut self) {
        if self.stage.is_empty() {
            return;
        }
        self.stage.resize(self.stage.len().next_multiple_of(4), 0);
        self.backend
            .borrow()
            .upload(self.staged_at as u64, &self.stage);
        self.stage.clear();
    }

    pub(crate) fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        if self.header.is_none() {
            self.head.extend_from_slice(bytes);
            if self.head.len() < 12 || self.head.len() < pack::header_len(&self.head)? {
                return Ok(());
            }
            let h = pack::header(&self.head)?;
            self.gpu_end = h.data_at
                + meta_num(&h.meta, "gpu_bytes").ok_or("tts pack: no gpu_bytes")? as usize;
            self.backend
                .borrow_mut()
                .reserve(meta_num(&h.meta, "gpu_bytes").unwrap() as u64);
            let head = std::mem::take(&mut self.head);
            self.header = Some(h);
            return self.feed(&head);
        }
        let data_at = self.header.as_ref().unwrap().data_at;
        while !bytes.is_empty() {
            if self.at < data_at {
                let skip = (data_at - self.at).min(bytes.len());
                self.at += skip;
                bytes = &bytes[skip..];
            } else if self.at < self.gpu_end {
                if self.stage.is_empty() {
                    self.staged_at = self.at - data_at;
                }
                let take = (self.gpu_end - self.at)
                    .min(bytes.len())
                    .min(STAGE - self.stage.len());
                self.stage.extend_from_slice(&bytes[..take]);
                self.at += take;
                bytes = &bytes[take..];
                if self.stage.len() == STAGE || self.at == self.gpu_end {
                    self.flush();
                }
            } else {
                self.tail.extend_from_slice(bytes);
                self.at += bytes.len();
                bytes = &[];
            }
        }
        Ok(())
    }
}
