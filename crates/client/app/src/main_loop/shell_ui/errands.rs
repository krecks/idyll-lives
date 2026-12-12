//! Work off the frame: the errands under way, the icons, the menu's still and the interface's uploads.

use super::*;

impl ShellUi {
    /// An errand off the frame: its answer comes back as `Done` and wakes the loop.
    pub(super) fn errand(&self, work: impl std::future::Future<Output = Done> + 'static) {
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let d = work.await;
            done.borrow_mut().push(d);
            wake();
        });
    }

    /// The icons `names` fetched (the manifest's list once) and handed to the interface's drawings.
    pub(super) fn icons(&self, names: Vec<String>) {
        let (done, wake) = (self.done.clone(), self.wake.clone());
        let (assets, cache) = (self.assets.clone(), self.manifest.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let known = cache.borrow().clone();
            let entries = match known {
                Some(entries) => entries,
                None => {
                    let Ok(manifest) = bundle::text(&format!("{assets}/manifest.json")).await
                    else {
                        return;
                    };
                    let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&manifest) else {
                        return;
                    };
                    let entries = manifest["entries"]
                        .as_object()
                        .or(manifest.as_object())
                        .cloned()
                        .unwrap_or_default();
                    let entries = Rc::new(entries);
                    *cache.borrow_mut() = Some(entries.clone());
                    entries
                }
            };
            for name in names {
                let Some(file) = entries.get(&name).and_then(|e| e["url"].as_str()) else {
                    continue;
                };
                let (assets, file, done, wake) =
                    (assets.clone(), file.to_string(), done.clone(), wake.clone());
                // (All at once: the menu's icons come in together.)
                wasm_bindgen_futures::spawn_local(async move {
                    if let Ok(svg) = bundle::text(&format!("{assets}/{file}")).await
                        && let Some(drawing) = Drawing::svg(&svg)
                    {
                        done.borrow_mut().push(Done::Icon(name, drawing));
                        wake();
                    }
                });
            }
        });
    }

    pub(super) fn still(&self) {
        let url = self.url.clone();
        let (done, wake) = (self.done.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            // None kept yet (a first visit, or none kept before New game): the one shipped with the game
            // (`menu/still.jpg` at the site's root, beside `rs/`).
            let kept = match persist::load_still(&url).await {
                Some(kept) => Some(kept),
                None => {
                    let page = url.split(['?', '#']).next().unwrap_or(&url);
                    let dir = page[..page.rfind('/').map_or(0, |i| i + 1)].trim_end_matches('/');
                    let first = format!("{}/menu/still.jpg", &dir[..dir.rfind('/').unwrap_or(0)]);
                    client_web::fetch::fetch_bytes(&first)
                        .await
                        .ok()
                        .map(|b| (b, "Elmview".to_string()))
                }
            };
            let Some((bytes, name)) = kept else {
                return;
            };
            match blob(&bytes) {
                Ok(b) => match decode(b).await {
                    Ok(bitmap) => {
                        done.borrow_mut().push(Done::Still(bitmap, name));
                        wake();
                    }
                    Err(e) => web_sys::console::warn_2(&"[menu] its picture".into(), &e),
                },
                Err(e) => web_sys::console::warn_2(&"[menu] its picture".into(), &e),
            }
        });
    }

    /// The saves listed again.
    pub(super) fn list(&self) {
        let saves = self.saves.clone();
        self.errand(async move {
            let began = worker::now();
            let list = saves.list().await;
            crate::debug::span("menu: saves", began, || {
                list.as_ref().ok().map(|l| format!("{} saves", l.len()))
            });
            Done::Saves(list)
        });
    }

    /// A browser-decoded picture as painter image `id`: its size.
    pub(super) fn upload(&mut self, gpu: &Gpu, id: u32, bitmap: &JsValue) -> (f32, f32) {
        let side = |name: &str| {
            Reflect::get(bitmap, &name.into())
                .ok()
                .and_then(|v| v.as_f64())
                .unwrap_or(1.0)
        };
        let (w, h) = (
            (side("width") as u32).max(1),
            (side("height") as u32).max(1),
        );
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("ui picture"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        #[cfg(target_arch = "wasm32")]
        gpu.queue.copy_external_image_to_texture(
            &wgpu::CopyExternalImageSourceInfo {
                source: wgpu::ExternalImageSource::ImageBitmap(bitmap.clone().unchecked_into()),
                origin: wgpu::Origin2d::ZERO,
                flip_y: false,
            },
            wgpu::CopyExternalImageDestInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
                color_space: wgpu::PredefinedColorSpace::Srgb,
                premultiplied_alpha: true,
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        if let Ok(close) =
            Reflect::get(bitmap, &"close".into()).and_then(|c| c.dyn_into::<Function>())
        {
            let _ = close.call0(bitmap);
        }
        let view = texture.create_view(&Default::default());
        self.painter.set_image(gpu, id, &view);
        (w as f32, h as f32)
    }
}
