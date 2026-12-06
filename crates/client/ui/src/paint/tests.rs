use super::*;
use crate::a11y::Kind;
use crate::kit::theme;
use crate::layout::{Access, Element, Flow, Label};
use crate::text::{self, tests::text};
use client_base::quality::{GraphicsPreset, RenderQuality, quality};
use client_render::device::Hooks;
use client_render::frame::{Diag, Renderer};
use taffy::prelude::*;

const INK: Color = rgb(0x1c2430, 1.0);
const RED: Color = [1.0, 0.0, 0.0, 1.0];

/// A panel: glass, a title, a red button.
fn panel(text: &mut Text) -> (Tree, [taffy::NodeId; 3]) {
    let mut tree = Tree::new(Style {
        padding: Rect::length(40.0),
        align_items: AlignItems::START,
        ..Default::default()
    });
    let glass = tree.add(
        tree.root(),
        Style {
            flex_direction: FlexDirection::Column,
            gap: Size::length(8.0),
            padding: Rect::length(12.0),
            size: Size {
                width: length(200.0),
                height: auto(),
            },
            ..Default::default()
        },
        Element {
            look: Look {
                radius: 14.0,
                ..theme::glass()
            },
            ..Default::default()
        },
    );
    let title = tree.add(
        glass,
        Style::default(),
        Element {
            label: Some(Label::new("Household", text::Style::new(13.0, 650), INK)),
            ..Default::default()
        },
    );
    let button = tree.add(
        glass,
        Style {
            size: Size {
                width: length(80.0),
                height: length(28.0),
            },
            ..Default::default()
        },
        Element {
            id: 1,
            look: Look::fill(RED, 10.0),
            access: Some(Access {
                kind: Kind::Button,
                name: "Count".into(),
                value: String::new(),
                attrs: Vec::new(),
            }),
            ..Default::default()
        },
    );
    tree.layout(text, 640.0, 360.0, 0.0);
    (tree, [glass, title, button])
}

#[test]
fn a_tree_becomes_quads_at_device_pixels() {
    let mut text = text();
    let (tree, _) = panel(&mut text);
    let (mut list, mut atlas, drawings) = (List::default(), Atlas::default(), Drawings::default());
    fn scene<'a>(text: &'a mut Text, atlas: &'a mut Atlas, drawings: &'a Drawings) -> Scene<'a> {
        Scene {
            text,
            atlas,
            drawings,
            scale: 2.0,
            ring: None,
            glass: true,
            bars: &[],
        }
    }
    draw(
        &mut list,
        &tree,
        &mut scene(&mut text, &mut atlas, &drawings),
    );
    // The glass (with its shadow), nine letters, the button.
    assert_eq!(list.len(), 1 + 9 + 1);
    // "Household" has eight different letters: eight rasterised (the two o's sit at different quarter pixels or
    // share one), none twice on a second build.
    let made = atlas.rasterised;
    assert!((8..=9).contains(&made), "{made}");
    draw(
        &mut list,
        &tree,
        &mut scene(&mut text, &mut atlas, &drawings),
    );
    assert_eq!(atlas.rasterised, made);
    assert_eq!(list.len(), 11);
    // One run: nothing is clipped and no image is read.
    assert_eq!(list.runs().len(), 1);
    // The glass' quad in device pixels: the box (40 px in, 200 wide) and 25 px of shadow round it (15 of blur
    // and 10 of drop).
    let floats: Vec<f32> = list
        .data
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    assert_eq!(floats[0..3], [80.0 - 50.0, 80.0 - 50.0, 400.0 + 100.0]);
}

#[test]
fn a_full_atlas_is_emptied_and_the_list_built_again() {
    let mut text = text();
    let mut atlas = Atlas::default();
    // Big glyphs fill the 2048² atlas: about 100 × 130 texels each.
    let mut keys = Vec::new();
    for (i, c) in ('A'..='Z').chain('a'..='z').enumerate() {
        for size in [150.0, 160.0, 170.0, 180.0, 190.0, 200.0] {
            let shaped = text.shape(
                &c.to_string(),
                text::Style::new(size, 400 + (i as u16 % 5) * 100),
                None,
                Flow::Line,
            );
            keys.push(shaped.glyphs[0].0.physical((0.0, 0.0), 1.0).cache_key);
        }
    }
    for key in &keys {
        let slot = atlas.slot(&mut text, *key).expect("ink");
        assert!(
            u32::from(slot.x) + u32::from(slot.w) <= ATLAS
                && u32::from(slot.y) + u32::from(slot.h) <= ATLAS
        );
    }
    assert!(atlas.epoch > 0, "the atlas filled");
}

fn now() -> f64 {
    0.0
}

const HOOKS: Hooks = Hooks {
    lost: |why| panic!("{why}"),
    error: |error| panic!("{error}"),
    now,
};

/// On the machine's GPU (skipped where there is none): the shaders validate, a scene frame runs the stand-in, the
/// glass copy and pass 14, an interface-only frame pass 14 alone, and the canvas shows the quads where the layout
/// put them.
#[test]
fn pass_14_draws_the_picture_then_the_quads() {
    let gpu = match pollster::block_on(Gpu::new(None, 640, 360, HOOKS)) {
        Ok(gpu) => gpu,
        Err(why) => return eprintln!("skipped: {why}"),
    };
    let mut painter = pollster::block_on(Painter::new(&gpu, false));
    let preset = GraphicsPreset::Medium;
    let mut renderer = Renderer::new(
        gpu,
        RenderQuality {
            settings: quality(preset),
            preset,
        },
        1080.0,
        0.0,
        Diag::default(),
    );
    let mut text = text();
    let (tree, [glass, title, button]) = panel(&mut text);
    let (mut list, mut atlas, drawings) = (List::default(), Atlas::default(), Drawings::default());
    let mut scene = Scene {
        text: &mut text,
        atlas: &mut atlas,
        drawings: &drawings,
        scale: 1.0,
        ring: None,
        glass: true,
        bars: &[],
    };
    draw(&mut list, &tree, &mut scene);

    let (w, h, _) = renderer.render_size();
    renderer.frame(0.0, 0.0, |frame| {
        painter.backdrop(frame, (w, h), GLASS_BLUR);
        painter.present(frame, &list, &mut atlas);
    });
    assert_eq!(
        renderer.stats.last.passes, 5,
        "scene, three glass passes, present"
    );
    assert_eq!(renderer.stats.last.draws, 6);
    assert!(painter.uploads >= 8 && atlas.pending.is_empty());
    // The interface changed: pass 14 alone, nothing uploaded again.
    renderer.gate.interface_changed();
    renderer.frame(16.0, 16.0, |frame| {
        painter.backdrop(frame, (w, h), GLASS_BLUR);
        painter.present(frame, &list, &mut atlas);
    });
    assert_eq!(
        (
            renderer.stats.last.passes,
            renderer.stats.last.draws,
            renderer.stats.last.writes
        ),
        (1, 2, 0)
    );
    assert_eq!(painter.uploads, 0);

    let pixels = read(&renderer.gpu);
    let at = |x: f32, y: f32| {
        let i = (y as usize * 640 + x as usize) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    // The button is red; its corner (radius 10) is not.
    let [bx, by, bw, bh] = tree.rect(button).expect("shown");
    assert_eq!(at(bx + bw / 2.0, by + bh / 2.0), [255, 0, 0]);
    assert_ne!(at(bx, by), [255, 0, 0]);
    // The glass is the picture under 72 % white: light everywhere, lighter than the sky beside it.
    let [gx, gy, gw, gh] = tree.rect(glass).expect("shown");
    let inside = at(gx + gw - 6.0, gy + gh / 2.0);
    assert!(inside.iter().all(|c| *c > 180), "{inside:?}");
    assert!(at(gx + gw + 60.0, gy + gh / 2.0)[0] < inside[0]);
    // Its shadow darkens the picture just under it: darker than the same row of sky well beside the panel.
    let (below, beside) = (
        at(gx + gw / 2.0, gy + gh + 6.0),
        at(gx + gw + 150.0, gy + gh + 6.0),
    );
    assert!(below[0] + 8 < beside[0], "{below:?} {beside:?}");
    // The title has ink: dark pixels in its box, none in the gap under it.
    let [tx, ty, tw, th] = tree.rect(title).expect("shown");
    let dark = |x0: f32, y0: f32, x1: f32, y1: f32| {
        let mut n = 0;
        for y in y0 as usize..y1 as usize {
            for x in x0 as usize..x1 as usize {
                n += usize::from(at(x as f32, y as f32)[0] < 110);
            }
        }
        n
    };
    assert!(
        dark(tx, ty, tx + tw, ty + th) > 80,
        "{}",
        dark(tx, ty, tx + tw, ty + th)
    );
    assert_eq!(dark(tx, ty + th + 1.0, tx + tw, ty + th + 7.0), 0);
}

/// The stand-in canvas' pixels (RGBA, a row after another).
fn read(gpu: &Gpu) -> Vec<u8> {
    let (w, h) = gpu.size();
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(w * h * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        gpu.stand_in().expect("a stand-in canvas").as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * 4),
                rows_per_image: None,
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("mapped"));
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    buffer
        .slice(..)
        .get_mapped_range()
        .expect("mapped")
        .to_vec()
}
