//! A room's convolver (`ConvolverNode`, mono in, stereo out): uniformly partitioned overlap-save in 128-frame
//! partitions over a 256-point FFT. The response's partitions are transformed a few a quantum after it arrives
//! (`prepare`), and the ones ready are used at once, so a long response never costs one quantum all of its work.

use crate::Q;
use crate::fft::{Fft, N};

/// Bins kept a spectrum (0 to 128 of the 256; the rest mirror them), padded to a multiple of 4 for SIMD.
pub const BINS: usize = 132;
const HALF: usize = N / 2 + 1;
/// Partitions a response may have: 0.8 s at 96 kHz. A longer one is cut there.
pub const PARTS: usize = 600;

pub struct Conv {
    /// Partitions of the response, and how many are transformed.
    pub total: u32,
    pub ready: u32,
    /// The newest input spectrum's slot.
    head: u32,
    /// Quanta of silence in a row: past `total`, every spectrum kept is zero and so is the output.
    quiet: u32,
    /// The last two quanta of input.
    input: [f32; N],
    /// The response's spectra, left and right, partition by partition.
    hl_re: [f32; PARTS * BINS],
    hl_im: [f32; PARTS * BINS],
    hr_re: [f32; PARTS * BINS],
    hr_im: [f32; PARTS * BINS],
    /// The input's spectra, newest at `head`, one a quantum back per slot.
    x_re: [f32; PARTS * BINS],
    x_im: [f32; PARTS * BINS],
    re: [f32; N],
    im: [f32; N],
}

impl Conv {
    /// A new response of `frames` frames: nothing of it transformed yet, the input forgotten.
    pub fn reset(&mut self, frames: u32) {
        self.total = (frames as usize).div_ceil(Q).min(PARTS) as u32;
        self.ready = 0;
        self.head = 0;
        self.quiet = 0;
        self.input = [0.0; N];
        let used = self.total as usize * BINS;
        self.x_re[..used].fill(0.0);
        self.x_im[..used].fill(0.0);
    }

    /// Up to `most` more partitions of the response (`left`, `right`: its two channels) transformed.
    pub fn prepare(&mut self, fft: &Fft, left: &[f32], right: &[f32], most: u32) {
        let end = (self.ready + most).min(self.total);
        for p in self.ready as usize..end as usize {
            let from = (p * Q).min(left.len());
            let to = (from + Q).min(left.len());
            self.re = [0.0; N];
            self.im = [0.0; N];
            self.re[..to - from].copy_from_slice(&left[from..to]);
            self.im[..to - from].copy_from_slice(&right[from..to]);
            fft.forward(&mut self.re, &mut self.im);
            // Two real spectra out of one complex one: L = (Z[k] + conj Z[N-k]) / 2, R = (Z[k] - conj Z[N-k]) / 2i.
            let at = p * BINS;
            for k in 0..HALF {
                let nk = (N - k) % N;
                let (zr, zi, wr, wi) = (self.re[k], self.im[k], self.re[nk], self.im[nk]);
                self.hl_re[at + k] = (zr + wr) * 0.5;
                self.hl_im[at + k] = (zi - wi) * 0.5;
                self.hr_re[at + k] = (zi + wi) * 0.5;
                self.hr_im[at + k] = (wr - zr) * 0.5;
            }
        }
        self.ready = end;
    }

    /// One quantum of `input` convolved, added into `left` and `right`. A room quiet for longer than its response
    /// costs nothing (exactly: what it would add is zeros).
    pub fn run(&mut self, fft: &Fft, input: &[f32; Q], left: &mut [f32; Q], right: &mut [f32; Q]) {
        if self.total == 0 {
            return;
        }
        if input.iter().all(|&x| x == 0.0) {
            if self.quiet > self.total {
                return;
            }
            self.quiet += 1;
        } else {
            self.quiet = 0;
        }
        self.input.copy_within(Q.., 0);
        self.input[Q..].copy_from_slice(input);
        self.re = self.input;
        self.im = [0.0; N];
        fft.forward(&mut self.re, &mut self.im);
        let total = self.total as usize;
        self.head = (self.head + 1) % self.total;
        let at = self.head as usize * BINS;
        self.x_re[at..at + HALF].copy_from_slice(&self.re[..HALF]);
        self.x_im[at..at + HALF].copy_from_slice(&self.im[..HALF]);

        let (mut lr, mut li, mut rr, mut ri) = (
            [0.0f32; BINS],
            [0.0f32; BINS],
            [0.0f32; BINS],
            [0.0f32; BINS],
        );
        for p in 0..self.ready as usize {
            let s = (self.head as usize + total - p) % total * BINS;
            let h = p * BINS;
            let (xr, xi) = (&self.x_re[s..s + BINS], &self.x_im[s..s + BINS]);
            let (alr, ali) = (&self.hl_re[h..h + BINS], &self.hl_im[h..h + BINS]);
            let (arr, ari) = (&self.hr_re[h..h + BINS], &self.hr_im[h..h + BINS]);
            for k in 0..BINS {
                lr[k] += xr[k] * alr[k] - xi[k] * ali[k];
                li[k] += xr[k] * ali[k] + xi[k] * alr[k];
                rr[k] += xr[k] * arr[k] - xi[k] * ari[k];
                ri[k] += xr[k] * ari[k] + xi[k] * arr[k];
            }
        }
        // Both outputs from one inverse transform: Z = L + iR, Z[N-k] = conj L[k] + i conj R[k].
        for k in 0..HALF {
            self.re[k] = lr[k] - ri[k];
            self.im[k] = li[k] + rr[k];
            if k > 0 && k < N / 2 {
                self.re[N - k] = lr[k] + ri[k];
                self.im[N - k] = rr[k] - li[k];
            }
        }
        fft.inverse(&mut self.re, &mut self.im);
        let scale = 1.0 / N as f32;
        for i in 0..Q {
            left[i] += self.re[Q + i] * scale;
            right[i] += self.im[Q + i] * scale;
        }
    }
}
