//! A 256-point complex FFT (radix 2, in place, split real and imaginary parts), for the rooms' convolvers.

pub const N: usize = 256;

pub struct Fft {
    cos: [f32; N / 2],
    sin: [f32; N / 2],
    rev: [u8; N],
}

impl Fft {
    pub fn init(&mut self) {
        for k in 0..N / 2 {
            let a = -2.0 * std::f64::consts::PI * k as f64 / N as f64;
            self.cos[k] = a.cos() as f32;
            self.sin[k] = a.sin() as f32;
        }
        for (i, r) in self.rev.iter_mut().enumerate() {
            *r = (i as u8).reverse_bits();
        }
    }

    /// The forward transform (`e^(-2πi kn/N)`), unscaled.
    pub fn forward(&self, re: &mut [f32; N], im: &mut [f32; N]) {
        for (i, &j) in self.rev.iter().enumerate() {
            let j = j as usize;
            if j > i {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2;
        while len <= N {
            let half = len / 2;
            let step = N / len;
            for start in (0..N).step_by(len) {
                for k in 0..half {
                    let (wr, wi) = (self.cos[k * step], self.sin[k * step]);
                    let (a, b) = (start + k, start + k + half);
                    let tr = re[b] * wr - im[b] * wi;
                    let ti = re[b] * wi + im[b] * wr;
                    re[b] = re[a] - tr;
                    im[b] = im[a] - ti;
                    re[a] += tr;
                    im[a] += ti;
                }
            }
            len <<= 1;
        }
    }

    /// The inverse transform, unscaled (`N` times too large): the forward one with the parts swapped.
    pub fn inverse(&self, re: &mut [f32; N], im: &mut [f32; N]) {
        self.forward(im, re);
    }
}
