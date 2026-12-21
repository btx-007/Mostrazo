//! The window: image, EXIF bar, thumbnail strip, settings.

use crate::{
    config::{self, Config},
    decode::{self, Decoded, ZOOM_VIEW},
    loader::{Entry, Event, File, Job, Loader},
    meta::Meta,
};
use egui::{
    Align2, Color32, Context, CursorIcon, FontId, Key, Pos2, Rect, Sense, StrokeKind, TextureFilter,
    TextureHandle, TextureOptions, Ui, Vec2, ViewportCommand, pos2, vec2,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const BACKGROUND: Color32 = Color32::from_gray(12);
pub const BAR: Color32 = Color32::from_gray(22);
const TEXT: Color32 = Color32::from_gray(225);
const DIM: Color32 = Color32::from_gray(150);
const ACCENT: Color32 = Color32::from_rgb(255, 176, 60);

/// Size when not fullscreen.
pub const WINDOW_SIZE: Vec2 = vec2(1200.0, 800.0);
pub const BAR_HEIGHT: f32 = 52.0;
pub const GAP: f32 = 8.0;
const MAX_ZOOM: f32 = 16.0;
/// Images kept ready on each side of the current one.
const KEEP: usize = 3;

const SHORTCUTS: &[(&str, &str)] = &[
    ("Left  Right  Space", "previous / next image"),
    ("Home  End", "first / last image"),
    ("Mouse wheel  + −", "zoom (drag to move)"),
    ("Click  Z", "100 % / fit to screen"),
    ("E", "open in PhotoCraft"),
    ("I", "show / hide EXIF bar"),
    ("T", "show / hide thumbnails"),
    ("H", "image only"),
    ("O", "open a file"),
    ("F", "fullscreen / window"),
    ("S  F1", "this panel"),
    ("Esc", "quit"),
];

struct Picture {
    texture: TextureHandle,
    full: [usize; 2],
    meta: Meta,
}

/// The outcome of a job, kept with the size it was made for.
struct Loaded {
    view: [u32; 2],
    result: Result<Picture, String>,
}

impl Loaded {
    fn new(
        ctx: &Context,
        job: Job,
        result: Result<Decoded, String>,
        options: TextureOptions,
    ) -> (File, Self) {
        let (file, view) = job;
        let result = result.map(|d| Picture {
            texture: ctx.load_texture(file.to_string_lossy(), d.image, options),
            full: d.full,
            meta: d.meta,
        });
        (file, Self { view, result })
    }

    /// Would decoding again for `view` give other pixels?
    fn fits(&self, view: [u32; 2]) -> bool {
        self.view == view
            || self
                .result
                .as_ref()
                .is_ok_and(|p| p.texture.resolution() == p.full && decode::fit(p.full, view) == p.full)
    }
}

pub struct App {
    config: Config,
    saved: Config,
    loader: Loader,

    files: Vec<Entry>,
    index: usize,
    current: Option<File>,

    images: HashMap<File, Loaded>,
    thumbs: HashMap<File, Loaded>,
    /// The current image in full resolution, only once zoomed in.
    zoomed: Option<(File, Loaded)>,

    /// Screen pixels per image pixel; None: fit to screen.
    zoom: Option<f32>,
    /// Centre of the image relative to the centre of the view, in screen pixels.
    pan: Vec2,

    strip: f32,
    strip_target: f32,
    /// The strip jumps instead of gliding the first time.
    strip_placed: bool,

    settings_open: bool,
    message: Option<(String, Instant)>,
    title: String,
    focused: bool,
    /// When the window last came to the front.
    focused_at: Option<Instant>,
    /// The mouse button went down to bring the window to the front, not to zoom.
    activating: bool,
    #[cfg(windows)]
    splash: Option<crate::splash::Splash>,
    frames: u32,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: Config,
        loader: Loader,
        start: Option<PathBuf>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        ctx.set_theme(egui::Theme::Dark);
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        loader.attach(ctx);
        let mut app = Self {
            saved: config.clone(),
            config,
            loader,
            files: vec![],
            index: 0,
            current: None,
            images: HashMap::new(),
            thumbs: HashMap::new(),
            zoomed: None,
            zoom: None,
            pan: Vec2::ZERO,
            strip: 0.0,
            strip_target: 0.0,
            strip_placed: false,
            settings_open: false,
            message: None,
            title: String::new(),
            focused: true,
            focused_at: None,
            activating: false,
            #[cfg(windows)]
            splash: None,
            frames: 0,
        };
        if let Some(path) = start {
            app.open(&path);
        }
        app
    }

    #[cfg(windows)]
    pub fn close_when_visible(&mut self, splash: Option<crate::splash::Splash>) {
        self.splash = splash;
    }

    /// Opens a file, or the first image of a folder.
    fn open(&mut self, path: &Path) {
        self.files.clear();
        self.index = 0;
        self.strip_placed = false;
        if path.is_dir() {
            self.current = None;
            self.loader.list_folder(path);
        } else if path.is_file() {
            self.show(path.into());
            self.loader.list_folder(path.parent().unwrap_or(path));
        } else {
            self.say(format!("Not found: {}", path.display()));
        }
    }

    fn show(&mut self, file: File) {
        self.current = Some(file);
        self.zoom = None;
        self.pan = Vec2::ZERO;
        self.zoomed = None;
    }

    fn go(&mut self, index: usize) {
        let index = index.min(self.files.len().saturating_sub(1));
        if let Some(entry) = self.files.get(index)
            && self.current.as_ref() != Some(&entry.path)
        {
            self.index = index;
            self.show(entry.path.clone());
        }
    }

    fn say(&mut self, text: impl Into<String>) {
        self.message = Some((text.into(), Instant::now()));
    }

    fn save_config(&mut self) {
        if self.config != self.saved {
            if let Err(e) = self.config.save() {
                self.say(format!("Could not save the settings: {e}"));
            }
            self.saved = self.config.clone();
        }
    }

    fn open_in_photocraft(&mut self) {
        let Some(file) = self.current.clone() else { return };
        let Some(exe) = self.config.photocraft() else {
            self.settings_open = true;
            return self.say("PhotoCraft not found: please choose the program");
        };
        // Only the program in front may let others come to the front. Without this, a PhotoCraft that is
        // already open could stay hidden behind Mostrazo.
        #[cfg(windows)]
        // SAFETY: a plain call without pointers.
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};
            AllowSetForegroundWindow(ASFW_ANY);
        }
        match config::open_command(&exe, &file).spawn() {
            Ok(_) => self.say("Opening in PhotoCraft…"),
            Err(e) => self.say(format!("Could not start {}: {e}", exe.display())),
        }
    }

    fn choose_file(&mut self, frame: &eframe::Frame) {
        let mut dialog = rfd::FileDialog::new().set_parent(frame);
        if let Some(dir) = self.current.as_deref().and_then(Path::parent) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.open(&path);
        }
    }

    // ------------------------------------------------------------------------------ loading

    fn receive(&mut self, ctx: &Context) {
        while let Some(event) = self.loader.poll() {
            match event {
                Event::Folder(files) => self.update_folder(files),
                Event::Thumb(job, result) => {
                    let (file, loaded) = Loaded::new(ctx, job, result, TextureOptions::LINEAR);
                    self.thumbs.insert(file, loaded);
                }
                Event::Image(job, result) if job.1[0] >= ZOOM_VIEW => {
                    if self.current.as_ref() == Some(&job.0) {
                        // Mipmaps keep it clean at zoom levels between "fit" and 100 %.
                        let options = TextureOptions {
                            mipmap_mode: Some(TextureFilter::Linear),
                            ..TextureOptions::LINEAR
                        };
                        self.zoomed = Some(Loaded::new(ctx, job, result, options));
                    }
                }
                Event::Image(job, result) => {
                    let (file, loaded) = Loaded::new(ctx, job, result, TextureOptions::LINEAR);
                    self.images.insert(file, loaded);
                }
            }
        }
    }

    /// Takes over a new folder listing: at the start, and when the window gets the focus back.
    fn update_folder(&mut self, mut files: Vec<Entry>) {
        // Forget what has changed on disk, for example after saving in PhotoCraft.
        let old: HashMap<_, _> = self.files.iter().map(|e| (&e.path, e.modified)).collect();
        for e in &files {
            if old.get(&e.path).is_some_and(|m| *m != e.modified) {
                self.images.remove(&e.path);
                self.thumbs.remove(&e.path);
                self.zoomed.take_if(|z| z.0 == e.path);
            }
        }
        if let Some(current) = &self.current {
            let same = |e: &Entry| {
                let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
                name(&e.path) == name(current)
            };
            match files.iter().position(same) {
                Some(i) => {
                    files[i].path = current.clone(); // perhaps typed in other letter case
                    self.index = i;
                }
                None if current.is_file() => {
                    files.insert(0, Entry { path: current.clone(), modified: None });
                    self.index = 0;
                }
                None => self.current = None, // deleted: move on to its neighbour
            }
        }
        self.files = files;
        if self.current.is_none() {
            self.go(self.index);
            if self.files.is_empty() {
                self.say("No images in this folder");
            }
        }
    }

    /// Tells the loader what is needed for the current state, most urgent first.
    fn request(&mut self, view: [u32; 2], thumb: [u32; 2], visible: std::ops::Range<usize>, max: u32) {
        let mut images = Vec::new();
        let mut thumbs = Vec::new();
        if let Some(current) = &self.current {
            let ready = |f: &File| self.images.get(f).is_some_and(|l| l.fits(view));
            if !ready(current) {
                images.push((current.clone(), view));
            }
            if let Some(Loaded { result: Ok(p), .. }) = self.images.get(current)
                && self.zoom.is_some()
                && p.texture.resolution() != p.full
                && self.zoomed.is_none()
            {
                images.push((current.clone(), [max.clamp(ZOOM_VIEW, 16384); 2]));
            }
            // Nothing may slow down the image being waited for.
            if self.images.contains_key(current) {
                let i = self.index;
                let near = [Some(i + 1), i.checked_sub(1), Some(i + 2)];
                let near = near.into_iter().flatten().filter_map(|i| self.files.get(i));
                images.extend(near.filter(|e| !ready(&e.path)).map(|e| (e.path.clone(), view)));
            }
        }

        // The visible thumbnails from the middle outwards, then one more screen on both sides.
        let middle = (visible.start + visible.end) / 2;
        let reach = visible.len();
        let range = |by: usize| visible.start.saturating_sub(by)..(visible.end + by).min(self.files.len());
        if !visible.is_empty() {
            let mut wanted: Vec<usize> = range(reach).collect();
            wanted.sort_by_key(|i| i.abs_diff(middle));
            let missing = |f: &File| self.thumbs.get(f).is_none_or(|l| !l.fits(thumb));
            let files = wanted.iter().map(|i| &self.files[*i].path).filter(|f| missing(f));
            thumbs = files.map(|f| (f.clone(), thumb)).collect();
        }

        // Keep the memory use bounded.
        if self.images.len() > 2 * KEEP + 1 {
            let keep = self.index.saturating_sub(KEEP)..self.index + KEEP + 1;
            let keep: HashSet<_> =
                self.files.iter().skip(keep.start).take(keep.len()).map(|e| &e.path).collect();
            self.images.retain(|f, _| keep.contains(f));
        }
        if self.thumbs.len() > 400 + 4 * reach {
            let keep: HashSet<_> = self.files[range(100 + reach)].iter().map(|e| &e.path).collect();
            self.thumbs.retain(|f, _| keep.contains(f));
        }
        self.loader.want(images, thumbs);
    }

    // ------------------------------------------------------------------------------ input

    fn input(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let focused = ctx.input(|i| i.focused);
        if focused && !self.focused {
            self.focused_at = Some(Instant::now());
        }
        if ctx.input(|i| i.pointer.primary_pressed()) {
            // Windows reports the window coming to the front just before the click that did it.
            self.activating = self.focused_at.is_some_and(|t| t.elapsed().as_secs_f32() < 0.25);
        }
        if focused
            && !self.focused
            && let Some(folder) = self.current.as_deref().and_then(Path::parent)
        {
            self.loader.list_folder(folder);
        }
        self.focused = focused;

        let dropped = ctx.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_owned()));
        if let Some(path) = dropped {
            self.open(&path);
        }

        let pressed = |key| ctx.input(|i| i.key_pressed(key));
        if pressed(Key::Escape) {
            if self.settings_open {
                self.settings_open = false;
                self.save_config();
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if ctx.egui_wants_keyboard_input() {
            return; // typing in the settings
        }
        let last = self.files.len().saturating_sub(1);
        if pressed(Key::ArrowRight) || pressed(Key::Space) || pressed(Key::PageDown) {
            self.go(self.index + 1);
        }
        if pressed(Key::ArrowLeft) || pressed(Key::Backspace) || pressed(Key::PageUp) {
            self.go(self.index.saturating_sub(1));
        }
        if pressed(Key::Home) {
            self.go(0);
        }
        if pressed(Key::End) {
            self.go(last);
        }
        if pressed(Key::I) {
            self.config.show_info ^= true;
        }
        if pressed(Key::T) {
            self.config.show_thumbs ^= true;
        }
        if pressed(Key::H) {
            let show = !(self.config.show_info || self.config.show_thumbs);
            self.config.show_info = show;
            self.config.show_thumbs = show;
        }
        if pressed(Key::F) || pressed(Key::F11) {
            self.config.fullscreen ^= true;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.config.fullscreen));
            if !self.config.fullscreen {
                ctx.send_viewport_cmd(ViewportCommand::InnerSize(WINDOW_SIZE));
            }
        }
        if pressed(Key::S) || pressed(Key::F1) {
            self.settings_open ^= true;
            self.save_config();
        }
        if pressed(Key::E) {
            self.open_in_photocraft();
        }
        if pressed(Key::O) {
            self.choose_file(frame);
        }
    }

    // ------------------------------------------------------------------------------ drawing

    /// The best available version of the current image. The thumbnail fills in while it loads.
    fn picture(&self) -> Option<&Picture> {
        let current = self.current.as_ref()?;
        let images = [self.images.get(current), self.thumbs.get(current)];
        images.into_iter().flatten().find_map(|l| l.result.as_ref().ok())
    }

    fn draw_image(&mut self, ui: &Ui, rect: Rect, view: [u32; 2]) {
        let ctx = ui.ctx();
        let ppp = ctx.pixels_per_point();
        let response = ui.interact(rect, ui.scope_id().with("image"), Sense::click_and_drag());
        let painter = ui.painter().with_clip_rect(rect);

        let Some(picture) = self.picture() else {
            let note = match &self.current {
                None if self.files.is_empty() => {
                    "Press O to open an image, or drop one here.   S: settings and shortcuts".into()
                }
                None => String::new(),
                Some(file) => match self.images.get(file) {
                    Some(Loaded { result: Err(e), .. }) => format!("Cannot show this file: {e}"),
                    _ => String::new(),
                },
            };
            painter.text(rect.center(), Align2::CENTER_CENTER, note, FontId::proportional(18.0), DIM);
            return;
        };
        let full = picture.full;
        let full_size = vec2(full[0] as f32, full[1] as f32);
        let view_size = vec2(view[0] as f32, view[1] as f32);
        let fitted = decode::fit(full, view);
        let fit_scale = fitted[0] as f32 / full_size.x;

        // Zooming keeps the point under the mouse in place.
        let centre = rect.center();
        let mouse = response.hover_pos().map_or(Vec2::ZERO, |p| (p - centre) * ppp);
        let mut target = None;
        let (wheel, pinch, plus, minus, toggle) = ctx.input(|i| {
            let plus = i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals);
            (
                i.smooth_scroll_delta().y,
                i.zoom_delta(),
                plus,
                i.key_pressed(Key::Minus),
                i.key_pressed(Key::Z),
            )
        });
        let scale = self.zoom.unwrap_or(fit_scale);
        let typing = ctx.egui_wants_keyboard_input();
        if response.hovered() && (wheel != 0.0 || pinch != 1.0) {
            target = Some((scale * (wheel * 0.005).exp() * pinch, mouse));
        }
        if !typing && (plus || minus) {
            target = Some((scale * if plus { 1.25 } else { 0.8 }, Vec2::ZERO));
        }
        // A click, not a drag: pressed and released without moving.
        if (response.clicked() && !self.activating) || (toggle && !typing) {
            let to = if self.zoom.is_some() { 0.0 } else { 1.0 };
            target = Some((to, mouse));
        }
        if let Some((to, anchor)) = target {
            let to = to.min(MAX_ZOOM);
            if to <= fit_scale {
                self.zoom = None;
            } else {
                self.pan = anchor - (anchor - self.pan) * (to / scale);
                self.zoom = Some(to);
            }
        }
        if self.zoom.is_some() {
            self.pan += response.drag_delta() * ppp;
            ctx.set_cursor_icon(if response.dragged() {
                CursorIcon::Grabbing
            } else if response.hovered() {
                CursorIcon::Grab
            } else {
                CursorIcon::Default
            });
        }

        // All sizes in whole screen pixels, so that a fitted image is shown 1:1 and crisp.
        let size = match self.zoom {
            Some(zoom) => (full_size * zoom).round(),
            None => vec2(fitted[0] as f32, fitted[1] as f32),
        };
        let room = ((size - view_size) / 2.0).max(Vec2::ZERO);
        self.pan = if self.zoom.is_some() { self.pan.clamp(-room, room) } else { Vec2::ZERO };
        let corner = (rect.min.to_vec2() * ppp).round() + ((view_size - size) / 2.0 + self.pan).floor();
        let target = Rect::from_min_size((corner / ppp).to_pos2(), size / ppp);

        let sharp = self.zoomed.as_ref().filter(|z| Some(&z.0) == self.current.as_ref());
        let texture = match sharp.and_then(|z| z.1.result.as_ref().ok()) {
            Some(sharp) if self.zoom.is_some() => &sharp.texture,
            _ => &self.picture().unwrap().texture,
        };
        painter.image(texture.id(), target, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }

    fn draw_info(&mut self, ui: &mut Ui, rect: Rect, view: [u32; 2]) {
        let Some(file) = self.current.clone() else { return };
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, BAR);

        // Buttons on the right
        let mut clicked = (false, false);
        let mut right = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect.shrink2(vec2(14.0, 0.0)))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        clicked.0 = right.button("Settings").clicked();
        clicked.1 = right.button("Open in PhotoCraft").clicked();
        let limit = right.min_rect().left() - 12.0;
        if clicked.0 {
            self.settings_open ^= true;
        }
        if clicked.1 {
            self.open_in_photocraft();
        }

        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let mut facts = Vec::new();
        let mut exif = Vec::new();
        if !self.files.is_empty() {
            facts.push(format!("{} / {}", self.index + 1, self.files.len()));
        }
        if let Some(p) = self.picture() {
            let [w, h] = p.full;
            facts.push(format!("{w} × {h}"));
            facts.push(format!("{:.1} MP", (w * h) as f64 / 1e6));
            let scale = self.zoom.unwrap_or(decode::fit(p.full, view)[0] as f32 / w as f32);
            facts.push(format!("{:.0} %", scale * 100.0));
            exif.extend([p.meta.camera.clone(), p.meta.lens.clone()]);
            exif.extend(p.meta.exposure.iter().cloned());
            exif.push(p.meta.date.clone());
            exif.retain(|s| !s.is_empty());
            if exif.is_empty() {
                exif.push("No EXIF data".into());
            }
        }
        let text = painter.with_clip_rect(rect.with_max_x(limit));
        let at = rect.min + vec2(16.0, 16.0);
        let end = text.text(at, Align2::LEFT_CENTER, name, FontId::proportional(15.0), TEXT).right();
        let facts = facts.join("   ·   ");
        text.text(pos2(end + 18.0, at.y), Align2::LEFT_CENTER, facts, FontId::proportional(13.0), DIM);
        let below = at + vec2(0.0, 21.0);
        text.text(below, Align2::LEFT_CENTER, exif.join("   ·   "), FontId::proportional(13.5), ACCENT);
    }

    /// Returns the range of thumbnails on screen.
    fn draw_strip(&mut self, ui: &Ui, rect: Rect, cell: Vec2) -> std::ops::Range<usize> {
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 0.0, BAR);
        if self.files.is_empty() {
            return 0..0;
        }
        let step = cell.x + GAP;
        let total = step * self.files.len() as f32 + GAP;
        let response = ui.interact(rect, ui.scope_id().with("strip"), Sense::click_and_drag());

        // A short strip is centred, a long one keeps within its ends.
        let clamp = |x: f32| {
            if total <= rect.width() {
                (total - rect.width()) / 2.0
            } else {
                x.clamp(0.0, total - rect.width())
            }
        };
        let (wheel, dt) = ui.input(|i| (i.smooth_scroll_delta(), i.stable_dt.min(0.05)));
        let moved = if response.hovered() { wheel.x + wheel.y * 2.0 } else { 0.0 } + response.drag_delta().x;
        if moved != 0.0 {
            self.strip = clamp(self.strip - moved);
            self.strip_target = self.strip;
        }
        self.strip_target = clamp(self.strip_target);
        let distance = self.strip_target - self.strip;
        if distance.abs() > 0.5 && self.strip_placed {
            self.strip += distance * (1.0 - (-18.0 * dt).exp());
            ui.ctx().request_repaint();
        } else {
            self.strip = self.strip_target;
        }
        self.strip_placed = true;

        let first = ((self.strip - GAP) / step).floor().max(0.0) as usize;
        let last = (((self.strip + rect.width()) / step).ceil() as usize).min(self.files.len());
        let mut clicked = None;
        for i in first..last {
            let x = rect.left() + GAP + i as f32 * step - self.strip;
            let frame = Rect::from_min_size(pos2(x, rect.top() + GAP), cell);
            let hovered = response.hover_pos().is_some_and(|p| frame.contains(p));
            let file = &self.files[i].path;
            let mut outline = frame;
            match self.thumbs.get(file).map(|l| &l.result) {
                Some(Ok(p)) => {
                    let size = p.texture.resolution_vec2();
                    let size = size * (cell.x / size.x).min(cell.y / size.y).min(1.0);
                    outline = Rect::from_center_size(frame.center(), size);
                    let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
                    let lit = hovered || i == self.index;
                    let tint = if lit { Color32::WHITE } else { Color32::from_gray(200) };
                    painter.image(p.texture.id(), outline, uv, tint);
                }
                other => {
                    painter.rect_filled(frame, 2.0, Color32::from_gray(32));
                    if other.is_some() {
                        let font = FontId::proportional(12.0);
                        painter.text(frame.center(), Align2::CENTER_CENTER, "unreadable", font, DIM);
                    }
                }
            }
            if i == self.index {
                painter.rect_stroke(outline.expand(2.0), 2.0, (2.5, ACCENT), StrokeKind::Middle);
            }
            if hovered && response.clicked() {
                clicked = Some(i);
            }
        }
        if let Some(i) = clicked {
            self.go(i);
        }
        first..last
    }

    fn draw_settings(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let mut open = self.settings_open;
        egui::Window::new("Mostrazo")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.set_width(520.0);
                ui.strong("PhotoCraft program");
                ui.horizontal(|ui| {
                    let found = self.config.photocraft();
                    let hint = match (&found, self.config.photocraft_path.is_empty()) {
                        (Some(p), true) => format!("found: {}", p.display()),
                        _ => "path of the PhotoCraft program".into(),
                    };
                    let edit = egui::TextEdit::singleline(&mut self.config.photocraft_path);
                    ui.add(edit.hint_text(hint).desired_width(430.0));
                    if ui.button("Browse…").clicked() {
                        let mut dialog = rfd::FileDialog::new().set_parent(frame);
                        if cfg!(windows) {
                            dialog = dialog.add_filter("Programs", &["exe"]);
                        }
                        if let Some(path) = dialog.pick_file() {
                            self.config.photocraft_path = path.to_string_lossy().into_owned();
                        }
                    }
                });
                if self.config.photocraft().is_none() {
                    ui.colored_label(ACCENT, "This file does not exist.");
                } else if !self.config.photocraft_path.is_empty()
                    && ui.link("Find it automatically").clicked()
                {
                    self.config.photocraft_path.clear();
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.strong("Thumbnail size");
                    ui.add(egui::Slider::new(&mut self.config.thumb_height, 80.0..=320.0).step_by(10.0));
                });
                ui.add_space(10.0);
                ui.separator();
                egui::Grid::new("shortcuts").num_columns(2).spacing([28.0, 5.0]).show(ui, |ui| {
                    for (keys, what) in SHORTCUTS {
                        ui.strong(*keys);
                        ui.label(*what);
                        ui.end_row();
                    }
                });
                ui.add_space(6.0);
                ui.weak(format!("Settings file: {}", Config::file().display()));
            });
        if self.settings_open && !open {
            self.settings_open = false;
            self.save_config();
        }
    }

    fn draw_message(&mut self, ui: &Ui, rect: Rect) {
        let Some((text, since)) = &self.message else { return };
        let left = Duration::from_secs(4).saturating_sub(since.elapsed());
        if left.is_zero() {
            self.message = None;
            return;
        }
        ui.ctx().request_repaint_after(left);
        let painter = ui.painter();
        let galley = painter.layout_no_wrap(text.clone(), FontId::proportional(15.0), TEXT);
        let box_ = Align2::CENTER_BOTTOM
            .anchor_size(rect.center_bottom() - vec2(0.0, 24.0), galley.size() + vec2(32.0, 18.0));
        painter.rect_filled(box_, 6.0, Color32::from_black_alpha(220));
        painter.galley(box_.min + vec2(16.0, 9.0), galley, TEXT);
    }
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        BACKGROUND.to_normalized_gamma_f32()
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // The window becomes visible after its first frame; wait a little more to avoid a flash.
        self.frames = self.frames.saturating_add(1);
        #[cfg(windows)]
        if self.splash.is_some() {
            if self.frames > 4 {
                self.splash = None;
            }
            ctx.request_repaint();
        }
        let index_before = (self.index, self.files.len());
        self.receive(&ctx);
        self.input(&ctx, frame);

        // Image area between the two bars, on whole screen pixels.
        let ppp = ctx.pixels_per_point();
        let snap = |points: f32| (points * ppp).round() / ppp;
        let screen = ctx.content_rect();
        let cell = vec2(snap(self.config.thumb_height * 1.4), snap(self.config.thumb_height));
        let top = if self.config.show_info && self.current.is_some() { snap(BAR_HEIGHT) } else { 0.0 };
        let bottom = if self.config.show_thumbs { snap(cell.y + 2.0 * GAP) } else { 0.0 };
        let area = Rect::from_min_max(
            screen.min + vec2(0.0, top),
            pos2(screen.right(), (screen.bottom() - bottom).max(screen.top() + top + 1.0)),
        );
        let pixels = |size: Vec2| [(size.x * ppp).round() as u32, (size.y * ppp).round() as u32];
        let view = pixels(area.size()).map(|v| v.clamp(1, ZOOM_VIEW - 1));

        ui.painter().rect_filled(screen, 0.0, BACKGROUND);
        self.draw_image(ui, area, view);
        if top > 0.0 {
            self.draw_info(ui, screen.with_max_y(area.top()), view);
        }
        let mut visible = 0..0;
        if bottom > 0.0 {
            if index_before != (self.index, self.files.len()) {
                let middle = GAP + (cell.x + GAP) * self.index as f32 + cell.x / 2.0;
                self.strip_target = middle - screen.width() / 2.0;
            }
            let strip = screen.with_min_y(area.bottom());
            visible = self.draw_strip(ui, strip, cell);
        }
        if self.settings_open {
            self.draw_settings(&ctx, frame);
        }
        self.draw_message(ui, area);

        if self.current.is_some() && ctx.input(|i| i.viewport().minimized != Some(true)) {
            self.config.last_view = view;
        }
        let max = ctx.input(|i| i.max_texture_side) as u32;
        self.request(view, pixels(cell), visible, max);

        let name = self.current.as_ref().and_then(|f| f.file_name()).unwrap_or_default();
        let title = format!("{} - Mostrazo", name.to_string_lossy());
        if title != self.title && self.current.is_some() {
            ctx.send_viewport_cmd(ViewportCommand::Title(title.clone()));
            self.title = title;
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.save_config();
    }
}
