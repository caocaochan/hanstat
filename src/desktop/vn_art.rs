//! Local, bounded artwork for the VN stage. Keep only the selected scene at full size.
use crate::{app::YeduApp, quote_export::rgba_to_render_image};
use gpui::{Context, RenderImage};
use hanstat_reading_core::vn as core_vn;
use image::{DynamicImage, ImageDecoder, ImageReader};
use std::{io::Cursor, path::Path, sync::Arc};

pub const SCENES: &[(&str, &str, &[u8])] = &[
    (
        "moon",
        "Moonlight",
        include_bytes!("../../assets/vn/moon.webp"),
    ),
    (
        "lanterns",
        "Lanterns",
        include_bytes!("../../assets/vn/lanterns.webp"),
    ),
    (
        "spring",
        "Blossom",
        include_bytes!("../../assets/vn/spring.webp"),
    ),
    (
        "snow",
        "Snowfall",
        include_bytes!("../../assets/vn/snow.webp"),
    ),
    (
        "grove",
        "Bamboo",
        include_bytes!("../../assets/vn/grove.webp"),
    ),
    (
        "autumn",
        "Maples",
        include_bytes!("../../assets/vn/autumn.webp"),
    ),
    (
        "stars",
        "Starlight",
        include_bytes!("../../assets/vn/stars.webp"),
    ),
];

#[derive(Default)]
pub struct StageArt {
    id: String,
    pub image: Option<Arc<RenderImage>>,
    pub previews: Vec<(String, String, Arc<RenderImage>)>,
    loading_previews: bool,
    source: Option<Arc<RenderImage>>,
    gate: Option<String>,
    position: f32,
    drag: Option<GateDrag>,
    pub scene: Option<Arc<RenderImage>>,
    pub previous: Option<Arc<RenderImage>>,
    pub epoch: usize,
    chapter: Option<(String, usize)>,
    changed: Option<std::time::Instant>,
}

fn folder() -> std::path::PathBuf {
    hanstat::models::app_dir().join("vn-backgrounds")
}

fn valid_import(id: &str) -> bool {
    core_vn::is_valid_local_scene_id(id)
}

type ArtResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn decode(bytes: &[u8]) -> ArtResult<DynamicImage> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    if !core_vn::valid_image_dimensions(w, h) {
        return Err("Image exceeds 48 MP or 16384 pixels per side".into());
    }
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    Ok(image)
}

fn load(id: &str) -> Option<DynamicImage> {
    if valid_import(id) {
        let path = folder().join(format!("{id}.jpg"));
        return decode(&std::fs::read(path).ok()?).ok();
    }
    let (_, _, bytes) = SCENES.iter().find(|(key, ..)| *key == id)?;
    decode(bytes).ok()
}

fn import(path: &Path) -> ArtResult<String> {
    if path.metadata()?.len() > core_vn::VN_MAX_IMPORT_BYTES {
        return Err("Image exceeds 48 MiB".into());
    }
    let bytes = std::fs::read(path)?;
    let id = core_vn::local_scene_id_from_bytes(&bytes);
    let source = decode(&bytes)?;
    let max_side = core_vn::VN_MAX_STORED_SIDE;
    let resized = if source.width().max(source.height()) > max_side {
        source.thumbnail(max_side, max_side)
    } else {
        source
    };
    let mut jpg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg, core_vn::VN_JPEG_QUALITY)
        .encode_image(&resized.to_rgb8())?;
    std::fs::create_dir_all(folder())?;
    std::fs::write(folder().join(format!("{id}.jpg")), jpg)?;
    Ok(id)
}

// GPUI rounds the *fitted* image before clipping to the element. Crop
// to the gate's aspect ratio first, keeping the renderer's native pixel order.
fn gate_portrait(image: &Arc<RenderImage>, position: f32) -> Arc<RenderImage> {
    let size = image.size(0);
    let (w, h) = (usize::from(size.width), usize::from(size.height));
    let side = w.min(h);
    if w == h || side == 0 {
        return image.clone();
    }
    let pixels = image.as_bytes(0).expect("decoded scene frame");
    let mut square = Vec::with_capacity(side * side * 4);
    let position = position.clamp(0.0, 1.0);
    let x = ((w - side) as f32 * position).round() as usize;
    let y = ((h - side) as f32 * position).round() as usize;
    for row in y..y + side {
        let start = (row * w + x) * 4;
        square.extend_from_slice(&pixels[start..start + side * 4]);
    }
    let frame = image::RgbaImage::from_raw(side as u32, side as u32, square).unwrap();
    Arc::new(RenderImage::new(vec![image::Frame::new(frame)]))
}

struct GateDrag {
    horizontal: bool,
    pointer: gpui::Point<gpui::Pixels>,
    travel: f32,
    position: f32,
}

impl StageArt {
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub fn movable(&self) -> bool {
        self.gate.is_some()
            && self
                .source
                .as_ref()
                .is_some_and(|im| im.size(0).width != im.size(0).height)
    }

    pub fn begin_drag(&mut self, pointer: gpui::Point<gpui::Pixels>, diameter: f32) {
        let Some(source) = &self.source else { return };
        let size = source.size(0);
        let (w, h) = (usize::from(size.width), usize::from(size.height));
        if w == h || self.gate.is_none() {
            return;
        }
        self.drag = Some(GateDrag {
            horizontal: w > h,
            pointer,
            position: self.position,
            travel: diameter.max(1.0) * w.abs_diff(h) as f32 / w.min(h) as f32,
        });
    }

    pub fn pan(&mut self, pointer: gpui::Point<gpui::Pixels>) {
        let Some(drag) = &mut self.drag else { return };
        let delta = if drag.horizontal {
            pointer.x - drag.pointer.x
        } else {
            pointer.y - drag.pointer.y
        };
        drag.pointer = pointer;
        drag.position = (drag.position - f32::from(delta) / drag.travel).clamp(0.0, 1.0);
    }

    fn finish_drag(&mut self) -> Option<(String, f32)> {
        let drag = self.drag.take()?;
        Some((self.gate.clone()?, drag.position))
    }

    pub fn switch(
        &mut self,
        book: &str,
        chapter: usize,
        scene: Option<Arc<RenderImage>>,
        gate: Option<(String, f32)>,
        animate: bool,
    ) -> Option<Arc<RenderImage>> {
        let round = gate.is_some();
        let changed = self.gate.as_ref() != gate.as_ref().map(|(key, _)| key)
            || self
                .chapter
                .as_ref()
                .is_none_or(|(id, idx)| id != book || *idx != chapter)
            || match (&self.source, &scene) {
                (Some(a), Some(b)) => !Arc::ptr_eq(a, b),
                (None, None) => false,
                _ => true,
            };
        if changed {
            self.epoch = self.epoch.wrapping_add(1);
            self.previous = self.scene.take().filter(|_| {
                animate
                    && round == self.gate.is_some()
                    && self.chapter.as_ref().is_some_and(|(id, _)| id == book)
            });
            self.drag = None;
            self.position = gate.as_ref().map_or(0.5, |(_, pos)| *pos);
            self.gate = gate.map(|(key, _)| key);
            self.scene = if round {
                scene.as_ref().map(|im| gate_portrait(im, self.position))
            } else {
                scene.clone()
            };
            self.source = scene;
            self.chapter = Some((book.to_owned(), chapter));
            self.changed = Some(std::time::Instant::now());
            return None;
        }
        if !animate || self.changed.is_some_and(|t| t.elapsed().as_millis() > 500) {
            self.previous = None;
        }
        // Coalesce pointer events into one crop per frame. A drag must not
        // restart the scene transition or fill the GPU atlas with old crops.
        if let Some((_, saved)) = gate
            && let Some(source) = &self.source
        {
            let position = self.drag.as_ref().map_or(saved, |drag| drag.position);
            if position != self.position {
                self.position = position;
                self.previous = None;
                return self.scene.replace(gate_portrait(source, position));
            }
        }
        None
    }
}

#[derive(Default)]
pub struct AutoPlay {
    pub running: bool,
    position: Option<(usize, usize)>,
    delay_start: Option<std::time::Instant>,
    speech: Option<Arc<std::sync::atomic::AtomicBool>>,
}

impl YeduApp {
    pub fn finish_gate_drag(&mut self, cx: &mut Context<Self>) {
        if let Some((key, position)) = self.vn_art.finish_drag() {
            self.reader_prefs.vn.gate_positions.insert(key, position);
            self.save_reader_prefs();
            cx.notify();
        }
    }
    pub fn stop_vn_auto(&mut self) {
        if self
            .vn_auto
            .speech
            .as_ref()
            .is_some_and(|flag| Arc::ptr_eq(flag, &self.tts.stop_flag))
        {
            self.tts.stop();
        }
        self.vn_auto = AutoPlay::default();
    }

    pub fn tick_vn_auto(&mut self, cx: &mut Context<Self>) {
        use crate::app::{ReaderLayoutMode, Route};
        if self.route != Route::Reader || self.reader_layout != ReaderLayoutMode::VisualNovel {
            self.stop_vn_auto();
            return;
        }
        if self.vn_art.dragging()
            || self.active_modal.is_some()
            || self.reader_contents_open
            || self.reader_aa_open
            || self.reader_search_open
            || self.reader_stats_open
            || self.reader_tts_open
            || self.vn_backlog_open
            || self.vn_card_hidden
            || self.reader_context_menu.is_some()
            || self.active_lookup.is_some()
            || self.reader_translation.is_some()
            || self
                .reader_selection
                .as_ref()
                .is_some_and(|s| !s.text.is_empty())
            || self.mascot_view.read(cx).state.is_speaking_aloud()
            || cx.active_window().is_none()
        {
            self.vn_auto.delay_start = None;
            return;
        }
        let Some(open) = self.store.open_book.as_ref() else {
            return;
        };
        let pos = (open.current_chapter, open.current_page);
        let Some(slide) = self.vn_slides_cache.get(pos.1) else {
            return;
        };
        let finished_book =
            pos.0 + 1 >= open.chapters.len() && pos.1 + 1 >= self.vn_slides_cache.len();
        let voice = self.reader_prefs.vn.auto_voice && slide.text().is_some();
        if self.vn_auto.position != Some(pos) {
            self.vn_auto.position = Some(pos);
            self.vn_auto.delay_start = None;
            if self
                .vn_auto
                .speech
                .take()
                .is_some_and(|flag| Arc::ptr_eq(&flag, &self.tts.stop_flag))
            {
                self.tts.stop();
            }
            if voice {
                self.vn_speak_slide_idx(pos.1, cx);
                self.vn_auto.speech = Some(self.tts.stop_flag.clone());
            }
        }
        if voice {
            // Each start replaces the stop token. A manual stop, replacement
            // or synthesis error must never count as a finished narration.
            if self.vn_auto.speech.as_ref().is_none_or(|flag| {
                !Arc::ptr_eq(flag, &self.tts.stop_flag)
                    || flag.load(std::sync::atomic::Ordering::SeqCst)
            }) || self.tts.last_error().is_some()
            {
                self.stop_vn_auto();
                cx.notify();
                return;
            }
        }
        if self.tts.is_active() || self.vn_is_revealing() {
            return;
        }
        let start = self
            .vn_auto
            .delay_start
            .get_or_insert_with(std::time::Instant::now);
        let seconds = if voice {
            0.25
        } else {
            self.reader_prefs.vn.auto_seconds.clamp(1, 30) as f32
        };
        if start.elapsed().as_secs_f32() < seconds {
            return;
        }
        if finished_book {
            self.stop_vn_auto();
        } else {
            self.vn_auto.delay_start = None;
            self.vn_advance(cx);
        }
        cx.notify();
    }

    pub fn vn_background(&self) -> &str {
        let book = self.store.open_book.as_ref().map_or("", |b| b.id.as_str());
        self.reader_prefs.vn.background_id(book)
    }

    pub fn select_vn_background(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(book) = &self.store.open_book {
            self.reader_prefs
                .vn
                .book_backgrounds
                .insert(book.id.clone(), id);
            self.save_reader_prefs();
            cx.notify();
        }
    }

    pub fn prepare_vn_art(&mut self, cx: &mut Context<Self>) {
        let id = match self.vn_background() {
            "chapter" => "moon",
            id => id,
        };
        if self.vn_art.id == id {
            return;
        }
        let id = id.to_owned();
        self.vn_art.id.clone_from(&id);
        // Crossfade within a book, but never show another book's artwork during loading.
        if self.vn_art.chapter.as_ref().map(|(book, _)| book)
            != self.store.open_book.as_ref().map(|b| &b.id)
        {
            self.vn_art.image = None;
        }
        if matches!(id.as_str(), "page" | "desk" | "bar") {
            self.vn_art.image = None;
            return;
        }
        cx.spawn(async move |this, cx| {
            let (id, art) = cx
                .background_executor()
                .spawn(async move {
                    let art = load(&id).map(|im| rgba_to_render_image(im.into_rgba8()));
                    (id, art)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.vn_art.id != id {
                    return;
                }
                app.vn_art.image = art;
                if app.vn_art.image.is_none() {
                    app.push_toast("Background unavailable. Using the reader desk colour.", cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn prepare_vn_previews(&mut self, cx: &mut Context<Self>) {
        if self.vn_art.loading_previews || !self.vn_art.previews.is_empty() {
            return;
        }
        self.vn_art.loading_previews = true;
        cx.spawn(async move |this, cx| {
            let previews = cx
                .background_executor()
                .spawn(async {
                    let mut options = SCENES
                        .iter()
                        .map(|(key, label, _)| (key.to_string(), label.to_string()))
                        .collect::<Vec<_>>();
                    let mut ids = std::fs::read_dir(folder())
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter_map(|f| {
                            f.file_name()
                                .to_str()?
                                .strip_suffix(".jpg")
                                .map(str::to_owned)
                        })
                        .filter(|id| valid_import(id))
                        .collect::<Vec<_>>();
                    ids.sort();
                    options.extend(
                        ids.into_iter()
                            .enumerate()
                            .map(|(i, id)| (id, format!("Import {}", i + 1))),
                    );
                    options
                        .into_iter()
                        .filter_map(|(id, label)| {
                            let thumb = load(&id)?.thumbnail(180, 110);
                            Some((id, label, rgba_to_render_image(thumb.into_rgba8())))
                        })
                        .collect()
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.vn_art.loading_previews = false;
                app.vn_art.previews = previews;
                cx.notify();
            });
        })
        .detach();
    }

    /// Whether the background is one the user imported, which can be deleted.
    pub fn is_own_background(id: &str) -> bool {
        valid_import(id)
    }

    pub fn remove_vn_background(
        &mut self,
        id: &str,
        everywhere: bool,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if !valid_import(id) {
            return Err("Only imported backgrounds can be deleted.".to_owned());
        }
        let name = format!("{id}.jpg");
        std::fs::remove_file(folder().join(&name)).map_err(|e| e.to_string())?;
        crate::sync_files::note_deleted("vn_bg", &[name], everywhere);
        self.reader_prefs.vn.book_backgrounds.retain(|_, b| b != id);
        self.save_reader_prefs();
        self.vn_art.previews.clear();
        cx.notify();
        Ok("Deleted background".to_owned())
    }

    pub fn import_vn_background(&mut self, cx: &mut Context<Self>) {
        let Some(book_id) = self.store.open_book.as_ref().map(|b| b.id.clone()) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter("Background", &["png", "jpg", "jpeg", "webp"])
                .pick_file()
                .await
            else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move { import(file.path()) })
                .await;
            let _ = this.update(cx, |app, cx| match result {
                Ok(id) => {
                    crate::sync_files::note_added("vn_bg", &[format!("{id}.jpg")]);
                    app.vn_art.previews.clear();
                    app.reader_prefs.vn.book_backgrounds.insert(book_id, id);
                    app.save_reader_prefs();
                    cx.notify();
                }
                Err(e) => app.push_toast(format!("Couldn't import background: {e}"), cx),
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scenes_are_readable_and_imports_stay_local() {
        for (id, ..) in SCENES {
            let art = load(id).unwrap();
            assert!(art.width() > art.height() && art.width() >= 1500);
        }
        assert!(!valid_import("local-../reader"));
        assert!(!valid_import("local-0000000000000000000000000000000/"));
        assert!(decode(b"not an image").is_err());
    }
    #[test]
    fn gate_crops_only_the_visible_portrait() {
        let scene = rgba_to_render_image(load("spring").unwrap().into_rgba8());
        let mut stage = StageArt::default();
        let gate = Some(("one:spring".to_string(), 0.5));
        stage.switch("one", 0, Some(scene.clone()), gate.clone(), true);
        let portrait = stage.scene.clone().unwrap();
        assert_eq!(portrait.size(0).width, scene.size(0).height);
        assert_eq!(portrait.size(0).height, scene.size(0).height);
        stage.switch("one", 0, Some(scene.clone()), gate, true);
        assert!(Arc::ptr_eq(&portrait, stage.scene.as_ref().unwrap()));
        stage.switch("one", 0, Some(scene.clone()), None, true);
        assert!(Arc::ptr_eq(&scene, stage.scene.as_ref().unwrap()));
        stage.switch("two", 0, None, None, true);
        assert!(stage.scene.is_none() && stage.previous.is_none());
    }

    #[test]
    fn gate_drag_tracks_the_long_axis_and_restores_per_image() {
        use gpui::{point, px};
        for (w, h) in [(8, 4), (4, 8)] {
            let image =
                image::RgbaImage::from_fn(w, h, |x, y| image::Rgba([0, (x + y) as u8, 0, 255]));
            let source = rgba_to_render_image(image);
            let mut stage = StageArt::default();
            let key = "a:local-image".to_string();
            let initial = Some((key.clone(), 0.5));
            stage.switch("a", 0, Some(source.clone()), initial.clone(), true);
            let epoch = stage.epoch;
            stage.begin_drag(point(px(50.), px(50.)), 100.);
            stage.pan(if w > h {
                point(px(25.), px(90.))
            } else {
                point(px(90.), px(25.))
            });
            assert!(
                stage
                    .switch("a", 0, Some(source.clone()), initial, true)
                    .is_some()
            );
            assert_eq!(stage.epoch, epoch);
            assert_eq!(stage.scene.as_ref().unwrap().as_bytes(0).unwrap()[1], 3);
            let mut settings = crate::vn::VnSettings::default();
            let (id, fraction) = stage.finish_drag().unwrap();
            settings.gate_positions.insert(id, fraction);
            let restored: crate::vn::VnSettings =
                serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
            assert_eq!(restored.gate_positions[&key], 0.75);
            assert!(!restored.gate_positions.contains_key("b:local-image"));
            stage.begin_drag(point(px(50.), px(50.)), 200.);
            stage.pan(point(px(-500.), px(-500.)));
            assert_eq!(stage.finish_drag().unwrap().1, 1.);
        }
    }

    #[test]
    fn legacy_reader_and_independent_choices() {
        let mut settings: crate::vn::VnSettings =
            serde_json::from_str(r#"{"scene_illustrations":false}"#).unwrap();
        assert_eq!(settings.background_id("new"), "desk");
        settings.background = "spring".into();
        settings.style = crate::vn::VnStyle::MoonGate;
        settings
            .book_backgrounds
            .insert("a".into(), "local-0123456789abcdef0123456789abcdef".into());
        settings.book_backgrounds.insert("b".into(), "page".into());
        let restored: crate::vn::VnSettings =
            serde_json::from_str(&serde_json::to_string(&settings).unwrap()).unwrap();
        assert_eq!(restored, settings);
        assert_eq!(
            restored.background_id("a"),
            "local-0123456789abcdef0123456789abcdef"
        );
        assert_eq!(restored.background_id("b"), "page");
        assert_eq!(restored.background_id("new"), "spring");
    }
}
