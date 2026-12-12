//! A picture atlas (portraits and catalog pictures stay GPU textures the interface
//! samples; no read-back, no encoding): one texture of square cells, each a picture under its key, the least
//! recently used given to the next picture when all are taken. A cell's generation moves on when it is given to
//! another key, so whoever shows an old `Cell` sees it is gone (`current`) and asks again.
//!
//! A picture is drawn into the atlas' own scratch target of the cell's size (the studio's post chain presents onto
//! it) and copied into its cell in the same encoder.

use crate::device::Gpu;

/// A picture's place in its atlas.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Cell {
    pub index: u16,
    pub generation: u32,
}

pub struct Atlas {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    scratch: wgpu::Texture,
    pub scratch_view: wgpu::TextureView,
    /// Cells a row and rows; a cell's side (px).
    pub cols: u32,
    pub rows: u32,
    pub px: u32,
    /// Per cell: its key (None: free), its generation, when it was last used.
    keys: Vec<Option<String>>,
    generations: Vec<u32>,
    used: Vec<u64>,
    clock: u64,
}

impl Atlas {
    /// `cols` × `rows` cells of `px` in the canvas' format (the post chain's `present` writes it).
    pub fn new(gpu: &Gpu, label: &'static str, px: u32, cols: u32, rows: u32) -> Atlas {
        let make = |label, w, h, usage| {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: gpu.format,
                usage,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            (texture, view)
        };
        let (texture, view) = make(
            label,
            px * cols,
            px * rows,
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
        );
        let (scratch, scratch_view) = make(
            "preview scratch",
            px,
            px,
            wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        );
        let n = (cols * rows) as usize;
        Atlas {
            texture,
            view,
            scratch,
            scratch_view,
            cols,
            rows,
            px,
            keys: vec![None; n],
            generations: vec![0; n],
            used: vec![0; n],
            clock: 0,
        }
    }

    /// GPU bytes held.
    pub fn bytes(&self) -> u64 {
        u64::from(self.px * self.px * 4) * (u64::from(self.cols * self.rows) + 1)
    }

    /// `key`'s cell, if it is drawn (now the most recently used).
    pub fn get(&mut self, key: &str) -> Option<Cell> {
        let i = self.keys.iter().position(|k| k.as_deref() == Some(key))?;
        self.clock += 1;
        self.used[i] = self.clock;
        Some(Cell {
            index: i as u16,
            generation: self.generations[i],
        })
    }

    /// Whether `key` is drawn (not counted as a use).
    pub fn has(&self, key: &str) -> bool {
        self.keys.iter().any(|k| k.as_deref() == Some(key))
    }

    /// Whether `cell` still holds the picture it was handed out with.
    pub fn current(&self, cell: Cell) -> bool {
        self.generations.get(usize::from(cell.index)) == Some(&cell.generation)
    }

    /// A cell for `key`: its own, a free one, or the least recently used one (its picture gone).
    pub fn take(&mut self, key: &str) -> Cell {
        if let Some(cell) = self.get(key) {
            return cell;
        }
        let i = (0..self.keys.len())
            .min_by_key(|&i| (self.keys[i].is_some(), self.used[i]))
            .expect("cells");
        self.keys[i] = Some(key.to_string());
        self.generations[i] += 1;
        self.clock += 1;
        self.used[i] = self.clock;
        Cell {
            index: i as u16,
            generation: self.generations[i],
        }
    }

    /// The cell's rectangle in the texture (u0, v0, u1, v1).
    pub fn uv(&self, cell: Cell) -> [f32; 4] {
        let (c, r) = (
            u32::from(cell.index) % self.cols,
            u32::from(cell.index) / self.cols,
        );
        let (w, h) = (self.cols as f32, self.rows as f32);
        [
            c as f32 / w,
            r as f32 / h,
            (c + 1) as f32 / w,
            (r + 1) as f32 / h,
        ]
    }

    /// The scratch target (drawn into just now) copied into `cell`.
    pub fn copy(&self, encoder: &mut wgpu::CommandEncoder, cell: Cell) {
        let (c, r) = (
            u32::from(cell.index) % self.cols,
            u32::from(cell.index) / self.cols,
        );
        encoder.copy_texture_to_texture(
            self.scratch.as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: c * self.px,
                    y: r * self.px,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: self.px,
                height: self.px,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cells as keys come: free ones first, then the least recently used, its generation moved on.
    #[test]
    fn cells_go_to_the_least_recently_used() {
        let Some(renderer) = crate::gpu::measure::tests::renderer(16, 16) else {
            return;
        };
        let mut a = Atlas::new(&renderer.gpu, "test atlas", 8, 2, 1);
        let x = a.take("x");
        let y = a.take("y");
        assert_ne!(x.index, y.index);
        assert_eq!(a.take("x"), x);
        // (x used last: y gives way.)
        let z = a.take("z");
        assert_eq!(z.index, y.index);
        assert!(!a.current(y) && a.current(z) && a.current(x));
        assert_eq!(a.get("y"), None);
        assert_eq!(a.uv(z), [0.5, 0.0, 1.0, 1.0]);
    }
}
