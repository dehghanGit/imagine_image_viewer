use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Color32, ColorImage, Key, Rect, TextureFilter, TextureHandle, TextureOptions, TextureWrapMode,
    Vec2, ViewportCommand,
};
use image::RgbaImage;

use crate::image_ops::{
    apply_adjustments, apply_channel_view, compute_histogram, default_save_path,
    downscale_if_needed, format_bytes, guess_export_format, inspect_image_metadata,
    is_supported_image, load_image_from_path, load_thumbnail_color_image, make_preview_image,
    render_annotations_onto_image, rgba_to_color_image, rotate_arbitrary, save_image, scan_folder,
    sort_folder_items, LoadedImage,
};
use crate::settings::AppSettings;
use crate::state::{
    Adjustments, AnimationFrame, Annotation, AnnotationKind, BgMode, ChannelView, CropAspect,
    CropState, ExportSettings, FolderItem, HistogramData, ImageMetadata, InspectorTab, PixelSample,
    RenameDialogState, ResizeDialogState, SlideshowState, SortOrder, ToolMode,
};
use crate::ui;

const MAX_HISTORY: usize = 25;
const PREVIEW_MAX_DIM: u32 = 1400;
const FIT_TEXTURE_MAX_DIM: u32 = 2560;

#[derive(Clone)]
pub struct HistorySnapshot {
    pub rgba: RgbaImage,
    pub annotations: Vec<Annotation>,
    pub dirty: bool,
}

pub struct LoadedDocument {
    pub base_rgba: RgbaImage,
    pub fit_rgba: Option<RgbaImage>,
    pub preview_rgba: Option<RgbaImage>,
    pub frames: Vec<AnimationFrame>,
    pub anim_playing: bool,
    pub anim_frame_idx: usize,
    pub anim_last_tick: Instant,
    pub anim_speed: f32,
    pub metadata: ImageMetadata,
    pub undo_stack: Vec<HistorySnapshot>,
    pub redo_stack: Vec<HistorySnapshot>,
    pub dirty: bool,
}

pub struct AsyncLoadPayload {
    pub seq: u64,
    pub path: PathBuf,
    pub result: Result<(LoadedImage, Option<RgbaImage>), String>,
}

pub struct ImagineApp {
    pub doc: Option<LoadedDocument>,
    pub adjustments: Adjustments,
    pub free_rotate_deg: f32,
    pub annotations: Vec<Annotation>,
    pub active_annotation: Option<Annotation>,

    pub display_texture: Option<TextureHandle>,
    pub display_is_fullres: bool,
    pub original_texture: Option<TextureHandle>,
    pub checker_texture: Option<TextureHandle>,
    pub histogram: Option<HistogramData>,
    pub textures_dirty: bool,
    pub needs_fullres_refresh: bool,
    pub last_adj_change: Option<Instant>,

    pub zoom: f32,
    pub pan: Vec2,
    pub fit_mode: bool,
    pub last_viewport_size: Vec2,
    pub last_viewport_rect: Rect,

    pub dock_auto_hide: bool,
    pub dock_item_size: f32,
    pub dock_visibility: f32,
    pub dock_hovered: bool,
    pub dock_menu_open: bool,
    pub dock_last_interact: Instant,
    pub last_dock_rect: Rect,
    pub active_zoom_until: Option<Instant>,
    pub badge_last_interact: Instant,
    pub badge_visibility: f32,
    pub last_badge_rect: Rect,

    pub show_gallery: bool,
    pub gallery_item_size: f32,
    pub gallery_filter: String,

    pub tool: ToolMode,
    pub channel_view: ChannelView,
    pub bg_mode: BgMode,
    pub show_pixel_grid: bool,
    pub show_minimap: bool,
    pub split_compare: bool,
    pub split_pos: f32,
    pub dragging_split: bool,

    pub zen_mode: bool,
    pub show_left_tools: bool,
    pub show_right_panel: bool,
    pub show_filmstrip: bool,
    pub inspector_tab: InspectorTab,
    pub dark_theme: bool,
    pub auto_orient: bool,
    pub open_in_new_window: bool,

    pub annot_color: [u8; 4],
    pub annot_width: f32,
    pub eyedropper_sample: Option<PixelSample>,
    pub crop_state: Option<CropState>,
    pub resize_dialog: ResizeDialogState,
    pub export_settings: ExportSettings,
    pub slideshow: SlideshowState,

    pub current_dir: Option<PathBuf>,
    pub folder_items: Vec<FolderItem>,
    pub current_index: Option<usize>,
    pub sort_order: SortOrder,
    pub recent_files: Vec<PathBuf>,

    pub thumb_cache: HashMap<PathBuf, (TextureHandle, u32)>,
    thumb_rx: Receiver<(PathBuf, ColorImage, u32, u64)>,
    thumb_requested: HashMap<PathBuf, u32>,
    thumb_queue: Arc<(Mutex<Vec<(PathBuf, u32, u64)>>, Condvar)>,
    thumb_gen: Arc<AtomicU64>,

    load_seq: u64,
    load_tx: Sender<AsyncLoadPayload>,
    load_rx: Receiver<AsyncLoadPayload>,
    pub loading_path: Option<PathBuf>,
    egui_ctx: egui::Context,

    pub status_message: Option<(String, Instant)>,
    pub error_message: Option<String>,
    pub show_shortcuts_modal: bool,
    pub show_delete_confirm: bool,
    pub delete_target_path: Option<PathBuf>,
    pub show_settings_modal: bool,
    pub rename_dialog: RenameDialogState,
    pub info_modal_meta: Option<ImageMetadata>,
    pub last_window_title: String,
    #[cfg(target_os = "macos")]
    open_with_cache: Option<(PathBuf, Vec<(String, PathBuf)>)>,
}

impl ImagineApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let (thumb_tx, thumb_rx) = mpsc::channel();
        let (load_tx, load_rx) = mpsc::channel();
        let thumb_queue = Arc::new((Mutex::new(Vec::<(PathBuf, u32, u64)>::new()), Condvar::new()));
        let thumb_gen = Arc::new(AtomicU64::new(1));

        // Spawn 2 dedicated LIFO thumbnail worker threads
        for _ in 0..2 {
            let queue_arc = Arc::clone(&thumb_queue);
            let gen_arc = Arc::clone(&thumb_gen);
            let tx = thumb_tx.clone();
            let ctx = cc.egui_ctx.clone();
            std::thread::spawn(move || loop {
                let item = {
                    let (lock, cvar) = &*queue_arc;
                    let mut q = lock.lock().unwrap();
                    while q.is_empty() {
                        q = cvar.wait(q).unwrap();
                    }
                    q.pop()
                };
                if let Some((path, target_dim, gen)) = item {
                    if gen != gen_arc.load(Ordering::Relaxed) {
                        continue;
                    }
                    if let Some(img) = load_thumbnail_color_image(&path, target_dim) {
                        if gen == gen_arc.load(Ordering::Relaxed) {
                            let _ = tx.send((path, img, target_dim, gen));
                            ctx.request_repaint();
                        }
                    }
                }
            });
        }

        // Single-quad 2x2 repeating checkerboard texture
        let light = Color32::from_gray(195);
        let dark = Color32::from_gray(145);
        let checker_img = ColorImage {
            size: [2, 2],
            pixels: vec![light, dark, dark, light],
        };
        let checker_tex = cc.egui_ctx.load_texture(
            "imagine_checker_2x2",
            checker_img,
            TextureOptions {
                magnification: TextureFilter::Nearest,
                minification: TextureFilter::Nearest,
                wrap_mode: TextureWrapMode::Repeat,
                mipmap_mode: None,
            },
        );

        let saved = AppSettings::load();

        let mut app = Self {
            doc: None,
            adjustments: Adjustments::default(),
            free_rotate_deg: 0.0,
            annotations: Vec::new(),
            active_annotation: None,

            display_texture: None,
            display_is_fullres: false,
            original_texture: None,
            checker_texture: Some(checker_tex),
            histogram: None,
            textures_dirty: false,
            needs_fullres_refresh: false,
            last_adj_change: None,

            zoom: 1.0,
            pan: Vec2::ZERO,
            fit_mode: true,
            last_viewport_size: Vec2::new(1100.0, 720.0),
            last_viewport_rect: Rect::from_min_size(egui::Pos2::ZERO, Vec2::new(1100.0, 720.0)),

            dock_auto_hide: saved.dock_auto_hide,
            dock_item_size: saved.dock_item_size,
            dock_visibility: 1.0,
            dock_hovered: false,
            dock_menu_open: false,
            dock_last_interact: Instant::now(),
            last_dock_rect: Rect::NOTHING,
            active_zoom_until: None,
            badge_last_interact: Instant::now(),
            badge_visibility: 1.0,
            last_badge_rect: Rect::NOTHING,

            show_gallery: false,
            gallery_item_size: saved.gallery_item_size,
            gallery_filter: String::new(),

            tool: ToolMode::Pan,
            channel_view: ChannelView::Rgba,
            bg_mode: BgMode::Checkerboard,
            show_pixel_grid: saved.show_pixel_grid,
            show_minimap: saved.show_minimap,
            split_compare: false,
            split_pos: 0.5,
            dragging_split: false,

            zen_mode: false,
            // Tools & Inspector hidden by default so image opens in full window size;
            // user activates them via right-click context menu or shortcuts.
            show_left_tools: false,
            show_right_panel: false,
            show_filmstrip: saved.show_filmstrip,
            inspector_tab: InspectorTab::Info,
            dark_theme: saved.dark_theme,
            auto_orient: saved.auto_orient,
            open_in_new_window: saved.open_in_new_window,

            annot_color: [255, 65, 65, 255],
            annot_width: 4.0,
            eyedropper_sample: None,
            crop_state: None,
            resize_dialog: ResizeDialogState::default(),
            export_settings: ExportSettings::default(),
            slideshow: SlideshowState::default(),

            current_dir: None,
            folder_items: Vec::new(),
            current_index: None,
            sort_order: SortOrder::NameAsc,
            recent_files: Vec::new(),

            thumb_cache: HashMap::new(),
            thumb_rx,
            thumb_requested: HashMap::new(),
            thumb_queue,
            thumb_gen,

            load_seq: 0,
            load_tx,
            load_rx,
            loading_path: None,
            egui_ctx: cc.egui_ctx.clone(),

            status_message: None,
            error_message: None,
            show_shortcuts_modal: false,
            show_delete_confirm: false,
            delete_target_path: None,
            show_settings_modal: false,
            rename_dialog: RenameDialogState::default(),
            info_modal_meta: None,
            last_window_title: String::new(),
            #[cfg(target_os = "macos")]
            open_with_cache: None,
        };

        app.apply_theme(&cc.egui_ctx);

        #[cfg(target_os = "macos")]
        {
            crate::macos::install_open_file_handler(cc.egui_ctx.clone());
            if let Some(msg) = crate::macos::ensure_default_image_viewer_on_first_launch() {
                app.set_status(msg);
            }
        }

        if let Some(p) = initial_path {
            if p.is_dir() {
                app.load_folder(p);
            } else if p.exists() {
                app.load_path(p, true);
            }
        }

        app
    }

    #[cfg(target_os = "macos")]
    pub fn set_default_image_viewer(&mut self) {
        match crate::macos::set_as_default_image_viewer() {
            Ok(n) => self.set_status(format!("Set Imagine as default app ({n} image types)")),
            Err(e) => self.error_message = Some(e),
        }
    }

    pub fn save_settings(&self) {
        AppSettings {
            open_in_new_window: self.open_in_new_window,
            dark_theme: self.dark_theme,
            auto_orient: self.auto_orient,
            show_filmstrip: self.show_filmstrip,
            show_pixel_grid: self.show_pixel_grid,
            show_minimap: self.show_minimap,
            dock_auto_hide: self.dock_auto_hide,
            dock_item_size: self.dock_item_size,
            gallery_item_size: self.gallery_item_size,
        }
        .save();
    }

    pub fn apply_theme(&self, ctx: &egui::Context) {
        if self.dark_theme {
            ctx.set_visuals(egui::Visuals::dark());
        } else {
            ctx.set_visuals(egui::Visuals::light());
        }
    }

    pub fn set_status(&mut self, msg: impl Into<String>) {
        self.status_message = Some((msg.into(), Instant::now()));
    }

    pub fn has_animation(&self) -> bool {
        self.doc
            .as_ref()
            .map(|d| d.frames.len() > 1)
            .unwrap_or(false)
    }

    pub fn load_path(&mut self, path: PathBuf, rescan_folder: bool) {
        if path.is_dir() {
            self.load_folder(path);
            return;
        }

        self.load_seq += 1;
        let seq = self.load_seq;
        self.loading_path = Some(path.clone());
        self.dock_last_interact = Instant::now();
        self.badge_last_interact = Instant::now();

        // Immediately update folder index & recent list so filmstrip selection feels instant
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path.clone());
        self.recent_files.truncate(12);

        if let Some(parent) = path.parent() {
            let parent_buf = parent.to_path_buf();
            if rescan_folder || self.current_dir.as_ref() != Some(&parent_buf) {
                self.current_dir = Some(parent_buf.clone());
                self.folder_items = scan_folder(&parent_buf, self.sort_order);
                self.clear_thumb_cache();
            }
            self.current_index = self.folder_items.iter().position(|it| it.path == path);
        }

        let auto_orient = self.auto_orient;
        let tx = self.load_tx.clone();
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let result = load_image_from_path(&path, auto_orient).map(|loaded| {
                let fit_rgba = downscale_if_needed(&loaded.base_rgba, FIT_TEXTURE_MAX_DIM);
                (loaded, fit_rgba)
            });
            let _ = tx.send(AsyncLoadPayload {
                seq,
                path,
                result,
            });
            ctx.request_repaint();
        });
    }

    fn drain_loaded_images(&mut self, ctx: &egui::Context) {
        while let Ok(payload) = self.load_rx.try_recv() {
            if payload.seq != self.load_seq {
                continue; // Discard stale superseded loads
            }
            self.loading_path = None;
            match payload.result {
                Ok((loaded, fit_rgba)) => {
                    let (w, h) = loaded.base_rgba.dimensions();
                    self.export_settings.format = guess_export_format(&payload.path);
                    self.export_settings.target_width = w;
                    self.export_settings.target_height = h;

                    let has_anim = loaded.frames.len() > 1;
                    self.doc = Some(LoadedDocument {
                        base_rgba: loaded.base_rgba,
                        fit_rgba,
                        preview_rgba: None,
                        frames: loaded.frames,
                        anim_playing: has_anim,
                        anim_frame_idx: 0,
                        anim_last_tick: Instant::now(),
                        anim_speed: 1.0,
                        metadata: loaded.metadata,
                        undo_stack: Vec::new(),
                        redo_stack: Vec::new(),
                        dirty: false,
                    });
                    self.adjustments = Adjustments::default();
                    self.free_rotate_deg = 0.0;
                    self.annotations.clear();
                    self.active_annotation = None;
                    self.crop_state = None;
                    if self.tool == ToolMode::Crop {
                        self.tool = ToolMode::Pan;
                    }
                    self.eyedropper_sample = None;
                    self.fit_mode = true;
                    self.pan = Vec2::ZERO;
                    self.histogram = None;
                    self.original_texture = None;
                    self.display_is_fullres = false;
                    self.textures_dirty = true;
                    self.needs_fullres_refresh = false;
                    self.last_adj_change = None;
                    self.badge_last_interact = Instant::now();

                    self.set_status(format!(
                        "Loaded {}",
                        payload
                            .path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image")
                    ));
                    ctx.request_repaint();
                }
                Err(err) => {
                    self.error_message = Some(err);
                }
            }
        }
    }

    fn clear_thumb_cache(&mut self) {
        self.thumb_gen.fetch_add(1, Ordering::Relaxed);
        if let Ok(mut q) = self.thumb_queue.0.lock() {
            q.clear();
        }
        self.thumb_cache.clear();
        self.thumb_requested.clear();
    }

    pub fn load_folder(&mut self, dir: PathBuf) {
        let items = scan_folder(&dir, self.sort_order);
        self.current_dir = Some(dir);
        self.folder_items = items;
        self.clear_thumb_cache();
        if let Some(first) = self.folder_items.first().cloned() {
            self.load_path(first.path, false);
        } else {
            self.set_status("No supported images found in folder");
        }
    }

    pub fn resort_folder(&mut self) {
        let cur_path = self
            .current_index
            .and_then(|i| self.folder_items.get(i))
            .map(|it| it.path.clone());
        sort_folder_items(&mut self.folder_items, self.sort_order);
        if let Some(p) = cur_path {
            self.current_index = self.folder_items.iter().position(|it| it.path == p);
        }
    }

    pub fn open_file_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter(
            "Images",
            &[
                "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "tga", "ico", "qoi",
                "hdr", "exr", "pnm",
            ],
        );
        if let Some(dir) = &self.current_dir {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.load_path(path, true);
        }
    }

    pub fn open_folder_dialog(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(dir) = &self.current_dir {
            dialog = dialog.set_directory(dir);
        }
        if let Some(dir) = dialog.pick_folder() {
            self.load_folder(dir);
        }
    }

    pub fn next_image(&mut self) {
        if self.folder_items.is_empty() {
            return;
        }
        let next_idx = match self.current_index {
            Some(i) => (i + 1) % self.folder_items.len(),
            None => 0,
        };
        let path = self.folder_items[next_idx].path.clone();
        self.load_path(path, false);
    }

    pub fn prev_image(&mut self) {
        if self.folder_items.is_empty() {
            return;
        }
        let len = self.folder_items.len();
        let prev_idx = match self.current_index {
            Some(i) => (i + len - 1) % len,
            None => 0,
        };
        let path = self.folder_items[prev_idx].path.clone();
        self.load_path(path, false);
    }

    pub fn first_image(&mut self) {
        if let Some(first) = self.folder_items.first().cloned() {
            self.load_path(first.path, false);
        }
    }

    pub fn last_image(&mut self) {
        if let Some(last) = self.folder_items.last().cloned() {
            self.load_path(last.path, false);
        }
    }

    pub fn request_thumbnail_sized(&mut self, path: &PathBuf, target_dim: u32) {
        let clamped_dim = target_dim.clamp(96, 640);
        if let Some((_, cached_dim)) = self.thumb_cache.get(path) {
            if *cached_dim * 10 >= clamped_dim * 9 {
                return;
            }
        }
        if let Some(&req_dim) = self.thumb_requested.get(path) {
            if req_dim * 10 >= clamped_dim * 9 {
                return;
            }
        }
        self.thumb_requested.insert(path.clone(), clamped_dim);
        let gen = self.thumb_gen.load(Ordering::Relaxed);
        let (lock, cvar) = &*self.thumb_queue;
        if let Ok(mut q) = lock.lock() {
            q.push((path.clone(), clamped_dim, gen));
            cvar.notify_one();
        }
    }

    fn drain_thumbnails(&mut self, ctx: &egui::Context) {
        let cur_gen = self.thumb_gen.load(Ordering::Relaxed);
        let mut received_any = false;
        while let Ok((path, color_img, dim, gen)) = self.thumb_rx.try_recv() {
            if gen != cur_gen {
                continue;
            }
            if let Some((_, existing_dim)) = self.thumb_cache.get(&path) {
                if *existing_dim > dim {
                    continue;
                }
            }
            let tex = ctx.load_texture(
                format!("thumb:{}:{}", path.display(), dim),
                color_img,
                TextureOptions::LINEAR,
            );
            self.thumb_cache.insert(path, (tex, dim));
            received_any = true;
        }
        if received_any {
            ctx.request_repaint();
        }
    }

    pub fn mark_adjustments_dirty(&mut self) {
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.histogram = None;
        self.last_adj_change = Some(Instant::now());
    }

    pub fn reset_adjustments(&mut self) {
        self.adjustments = Adjustments::default();
        self.free_rotate_deg = 0.0;
        self.histogram = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.last_adj_change = None;
        self.set_status("Adjustments reset");
    }

    fn push_undo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        doc.undo_stack.push(HistorySnapshot {
            rgba: doc.base_rgba.clone(),
            annotations: self.annotations.clone(),
            dirty: doc.dirty,
        });
        if doc.undo_stack.len() > MAX_HISTORY {
            doc.undo_stack.remove(0);
        }
        doc.redo_stack.clear();
    }

    pub fn can_undo(&self) -> bool {
        self.doc
            .as_ref()
            .map(|d| !d.undo_stack.is_empty())
            .unwrap_or(false)
    }

    pub fn can_redo(&self) -> bool {
        self.doc
            .as_ref()
            .map(|d| !d.redo_stack.is_empty())
            .unwrap_or(false)
    }

    pub fn undo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        let Some(prev) = doc.undo_stack.pop() else {
            return;
        };
        doc.redo_stack.push(HistorySnapshot {
            rgba: doc.base_rgba.clone(),
            annotations: self.annotations.clone(),
            dirty: doc.dirty,
        });
        doc.base_rgba = prev.rgba;
        doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
        doc.preview_rgba = None;
        let (w, h) = doc.base_rgba.dimensions();
        doc.metadata.width = w;
        doc.metadata.height = h;
        doc.dirty = prev.dirty;
        self.annotations = prev.annotations;
        self.crop_state = None;
        self.histogram = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.original_texture = None;
        self.set_status("Undo");
    }

    pub fn redo(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        let Some(next) = doc.redo_stack.pop() else {
            return;
        };
        doc.undo_stack.push(HistorySnapshot {
            rgba: doc.base_rgba.clone(),
            annotations: self.annotations.clone(),
            dirty: doc.dirty,
        });
        doc.base_rgba = next.rgba;
        doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
        doc.preview_rgba = None;
        let (w, h) = doc.base_rgba.dimensions();
        doc.metadata.width = w;
        doc.metadata.height = h;
        doc.dirty = next.dirty;
        self.annotations = next.annotations;
        self.crop_state = None;
        self.histogram = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.original_texture = None;
        self.set_status("Redo");
    }

    pub fn commit_adjustments_to_base(&mut self) {
        if self.adjustments.is_identity() || self.doc.is_none() {
            return;
        }
        self.push_undo();
        if let Some(doc) = &mut self.doc {
            doc.base_rgba = apply_adjustments(&doc.base_rgba, &self.adjustments);
            doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
            doc.preview_rgba = None;
            doc.frames.clear();
            doc.dirty = true;
        }
        self.adjustments = Adjustments::default();
        self.histogram = None;
        self.original_texture = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.set_status("Committed color adjustments");
    }

    pub fn push_annotation(&mut self, ann: Annotation) {
        self.push_undo();
        self.annotations.push(ann);
        if let Some(doc) = &mut self.doc {
            doc.dirty = true;
        }
    }

    pub fn apply_pixelate_annotation(&mut self, ann: &Annotation) {
        if self.doc.is_none() {
            return;
        }
        self.push_undo();
        if let Some(doc) = &mut self.doc {
            render_annotations_onto_image(&mut doc.base_rgba, std::slice::from_ref(ann));
            doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
            doc.preview_rgba = None;
            doc.frames.clear();
            doc.dirty = true;
        }
        self.histogram = None;
        self.original_texture = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.set_status("Applied pixelate redaction");
    }

    pub fn flatten_annotations(&mut self) {
        if self.annotations.is_empty() || self.doc.is_none() {
            return;
        }
        self.push_undo();
        if let Some(doc) = &mut self.doc {
            render_annotations_onto_image(&mut doc.base_rgba, &self.annotations);
            doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
            doc.preview_rgba = None;
            doc.frames.clear();
            doc.dirty = true;
        }
        self.annotations.clear();
        self.histogram = None;
        self.original_texture = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.set_status("Flattened annotations onto image");
    }

    pub fn clear_annotations(&mut self) {
        if self.annotations.is_empty() {
            return;
        }
        self.push_undo();
        self.annotations.clear();
        self.set_status("Cleared annotations");
    }

    pub fn rotate_90_cw(&mut self) {
        self.transform_base(|img| image::imageops::rotate90(img), "Rotated 90° CW");
    }

    pub fn rotate_90_ccw(&mut self) {
        self.transform_base(|img| image::imageops::rotate270(img), "Rotated 90° CCW");
    }

    pub fn rotate_180(&mut self) {
        self.transform_base(|img| image::imageops::rotate180(img), "Rotated 180°");
    }

    pub fn flip_horizontal(&mut self) {
        self.transform_base(|img| image::imageops::flip_horizontal(img), "Flipped horizontal");
    }

    pub fn flip_vertical(&mut self) {
        self.transform_base(|img| image::imageops::flip_vertical(img), "Flipped vertical");
    }

    pub fn apply_free_rotation(&mut self) {
        let deg = self.free_rotate_deg;
        if deg.abs() < 0.05 {
            return;
        }
        self.transform_base(
            |img| rotate_arbitrary(img, deg),
            &format!("Rotated {deg:.1}°"),
        );
        self.free_rotate_deg = 0.0;
    }

    fn transform_base(&mut self, op: impl FnOnce(&RgbaImage) -> RgbaImage, msg: &str) {
        if self.doc.is_none() {
            return;
        }
        self.push_undo();
        if let Some(doc) = &mut self.doc {
            if !self.annotations.is_empty() {
                render_annotations_onto_image(&mut doc.base_rgba, &self.annotations);
                self.annotations.clear();
            }
            doc.base_rgba = op(&doc.base_rgba);
            doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
            doc.preview_rgba = None;
            let (w, h) = doc.base_rgba.dimensions();
            doc.metadata.width = w;
            doc.metadata.height = h;
            doc.frames.clear();
            doc.dirty = true;
        }
        self.crop_state = None;
        self.histogram = None;
        self.original_texture = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
        self.set_status(msg);
    }

    pub fn enter_crop_mode(&mut self) {
        let Some(doc) = &self.doc else { return };
        let (w, h) = doc.base_rgba.dimensions();
        let pad_x = (w as f32 * 0.1).max(1.0);
        let pad_y = (h as f32 * 0.1).max(1.0);
        self.crop_state = Some(CropState {
            x: pad_x,
            y: pad_y,
            w: (w as f32 - pad_x * 2.0).max(8.0),
            h: (h as f32 - pad_y * 2.0).max(8.0),
            aspect: CropAspect::Free,
            dragging_handle: None,
            drag_start_img: [0.0, 0.0],
            orig_rect: [0.0; 4],
        });
        self.tool = ToolMode::Crop;
    }

    pub fn apply_crop(&mut self) {
        let Some(crop) = self.crop_state else { return };
        if self.doc.is_none() {
            return;
        }
        self.push_undo();
        if let Some(doc) = &mut self.doc {
            if !self.annotations.is_empty() {
                render_annotations_onto_image(&mut doc.base_rgba, &self.annotations);
                self.annotations.clear();
            }
            let (iw, ih) = doc.base_rgba.dimensions();
            let x = (crop.x.round() as i32).clamp(0, iw as i32 - 1) as u32;
            let y = (crop.y.round() as i32).clamp(0, ih as i32 - 1) as u32;
            let w = (crop.w.round() as u32).clamp(1, iw - x);
            let h = (crop.h.round() as u32).clamp(1, ih - y);
            doc.base_rgba = image::imageops::crop_imm(&doc.base_rgba, x, y, w, h).to_image();
            doc.fit_rgba = downscale_if_needed(&doc.base_rgba, FIT_TEXTURE_MAX_DIM);
            doc.preview_rgba = None;
            doc.metadata.width = w;
            doc.metadata.height = h;
            doc.frames.clear();
            doc.dirty = true;
            self.set_status(format!("Cropped to {w} x {h}"));
        }
        self.crop_state = None;
        self.tool = ToolMode::Pan;
        self.fit_mode = true;
        self.histogram = None;
        self.original_texture = None;
        self.textures_dirty = true;
        self.needs_fullres_refresh = true;
    }

    pub fn open_resize_dialog(&mut self) {
        let Some(doc) = &self.doc else { return };
        let (w, h) = doc.base_rgba.dimensions();
        self.resize_dialog.open = true;
        self.resize_dialog.width_input = w.to_string();
        self.resize_dialog.height_input = h.to_string();
        self.resize_dialog.orig_aspect = w.max(1) as f32 / h.max(1) as f32;
    }

    pub fn apply_resize(&mut self, new_w: u32, new_h: u32) {
        if self.doc.is_none() || new_w == 0 || new_h == 0 {
            return;
        }
        let filter = self.resize_dialog.filter.to_filter();
        self.transform_base(
            |img| image::imageops::resize(img, new_w, new_h, filter),
            &format!("Resized to {new_w} x {new_h}"),
        );
        self.resize_dialog.open = false;
    }

    pub fn build_composed_image(&self) -> Option<RgbaImage> {
        let doc = self.doc.as_ref()?;
        let mut out = apply_adjustments(&doc.base_rgba, &self.adjustments);
        if !self.annotations.is_empty() {
            render_annotations_onto_image(&mut out, &self.annotations);
        }
        Some(out)
    }

    pub fn save_overwrite(&mut self) {
        let Some(img) = self.build_composed_image() else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        let path = doc.metadata.file_path.clone();
        let mut settings = self.export_settings.clone();
        settings.format = guess_export_format(&path);
        settings.resize_enabled = false;
        match save_image(&img, &path, &settings) {
            Ok(()) => {
                if let Some(doc) = &mut self.doc {
                    doc.dirty = false;
                }
                self.set_status(format!("Saved {}", path.display()));
            }
            Err(e) => self.error_message = Some(e),
        }
    }

    pub fn export_save_as_dialog(&mut self) {
        let Some(img) = self.build_composed_image() else {
            return;
        };
        let Some(doc) = &self.doc else { return };
        let def = default_save_path(&doc.metadata.file_path, self.export_settings.format);
        let dir = def.parent().unwrap_or_else(|| std::path::Path::new("."));
        let fname = def
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("export.png");

        let ext = self.export_settings.format.extension();
        if let Some(save_path) = rfd::FileDialog::new()
            .set_directory(dir)
            .set_file_name(fname)
            .add_filter(self.export_settings.format.label(), &[ext])
            .save_file()
        {
            match save_image(&img, &save_path, &self.export_settings) {
                Ok(()) => {
                    self.set_status(format!(
                        "Exported {}",
                        save_path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("image")
                    ));
                }
                Err(e) => self.error_message = Some(e),
            }
        }
    }

    pub fn copy_image_to_clipboard(&mut self) {
        let Some(img) = self.build_composed_image() else {
            return;
        };
        let (w, h) = img.dimensions();
        match arboard::Clipboard::new() {
            Ok(mut cb) => {
                let data = arboard::ImageData {
                    width: w as usize,
                    height: h as usize,
                    bytes: std::borrow::Cow::Owned(img.into_raw()),
                };
                if let Err(e) = cb.set_image(data) {
                    self.error_message = Some(format!("Clipboard error: {e}"));
                } else {
                    self.set_status("Copied image to clipboard");
                }
            }
            Err(e) => self.error_message = Some(format!("Clipboard unavailable: {e}")),
        }
    }

    pub fn copy_path_to_clipboard(&mut self, ctx: &egui::Context) {
        if let Some(doc) = &self.doc {
            let p = doc.metadata.file_path.clone();
            self.copy_specific_path_to_clipboard(ctx, &p);
        }
    }

    pub fn copy_specific_path_to_clipboard(&mut self, ctx: &egui::Context, path: &Path) {
        ctx.copy_text(path.display().to_string());
        self.set_status("Copied file path");
    }

    pub fn copy_image_file_to_clipboard(&mut self, path: &Path) {
        let is_current = self
            .doc
            .as_ref()
            .map(|d| d.metadata.file_path.as_path() == path)
            .unwrap_or(false);
        if is_current {
            self.copy_image_to_clipboard();
            return;
        }
        match load_image_from_path(path, self.auto_orient) {
            Ok(loaded) => {
                let (w, h) = loaded.base_rgba.dimensions();
                match arboard::Clipboard::new() {
                    Ok(mut cb) => {
                        let data = arboard::ImageData {
                            width: w as usize,
                            height: h as usize,
                            bytes: std::borrow::Cow::Owned(loaded.base_rgba.into_raw()),
                        };
                        if let Err(e) = cb.set_image(data) {
                            self.error_message = Some(format!("Clipboard error: {e}"));
                        } else {
                            self.set_status("Copied image to clipboard");
                        }
                    }
                    Err(e) => self.error_message = Some(format!("Clipboard unavailable: {e}")),
                }
            }
            Err(e) => self.error_message = Some(e),
        }
    }

    pub fn reveal_in_finder(&mut self) {
        let Some(path) = self.doc.as_ref().map(|d| d.metadata.file_path.clone()) else {
            return;
        };
        self.reveal_specific_in_finder(&path);
    }

    pub fn reveal_specific_in_finder(&mut self, path: &Path) {
        #[cfg(target_os = "macos")]
        {
            let _ = std::process::Command::new("open").arg("-R").arg(path).spawn();
        }
        #[cfg(target_os = "windows")]
        {
            let _ = std::process::Command::new("explorer")
                .arg("/select,")
                .arg(path)
                .spawn();
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if let Some(parent) = path.parent() {
                let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
            }
        }
    }

    #[cfg(target_os = "macos")]
    pub fn get_open_with_apps(&mut self, path: &Path) -> Vec<(String, PathBuf)> {
        if let Some((cached_p, apps)) = &self.open_with_cache {
            if cached_p == path {
                return apps.clone();
            }
        }
        let apps = crate::macos::list_open_with_apps(path);
        self.open_with_cache = Some((path.to_path_buf(), apps.clone()));
        apps
    }

    pub fn open_get_info_for_path(&mut self, path: &Path) {
        if let Some(doc) = &self.doc {
            if doc.metadata.file_path.as_path() == path {
                self.info_modal_meta = Some(doc.metadata.clone());
                return;
            }
        }
        match inspect_image_metadata(path) {
            Ok(meta) => self.info_modal_meta = Some(meta),
            Err(e) => self.error_message = Some(e),
        }
    }

    pub fn open_rename_dialog(&mut self, path: &Path) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        self.rename_dialog = RenameDialogState {
            open: true,
            target_path: path.to_path_buf(),
            new_name: name,
        };
    }

    pub fn apply_rename(&mut self) {
        let old_path = self.rename_dialog.target_path.clone();
        let new_name = self.rename_dialog.new_name.trim().to_string();
        if new_name.is_empty() || new_name.contains('/') || new_name.contains('\\') {
            self.error_message = Some("Invalid filename.".into());
            return;
        }
        let Some(parent) = old_path.parent() else {
            return;
        };
        let new_path = parent.join(&new_name);
        if new_path == old_path {
            self.rename_dialog.open = false;
            return;
        }
        if new_path.exists() {
            self.error_message = Some(format!("\"{new_name}\" already exists."));
            return;
        }
        if let Err(e) = std::fs::rename(&old_path, &new_path) {
            self.error_message = Some(format!("Rename failed: {e}"));
            return;
        }

        if let Some(tex) = self.thumb_cache.remove(&old_path) {
            self.thumb_cache.insert(new_path.clone(), tex);
        }
        self.thumb_requested.remove(&old_path);
        for p in &mut self.recent_files {
            if *p == old_path {
                *p = new_path.clone();
            }
        }
        if let Some(doc) = &mut self.doc {
            if doc.metadata.file_path == old_path {
                doc.metadata.file_path = new_path.clone();
                doc.metadata.file_name = new_name.clone();
            }
        }
        if let Some(dir) = self.current_dir.clone() {
            self.folder_items = scan_folder(&dir, self.sort_order);
            if let Some(cur) = self.doc.as_ref().map(|d| &d.metadata.file_path) {
                self.current_index = self.folder_items.iter().position(|it| &it.path == cur);
            }
        }
        self.rename_dialog.open = false;
        self.set_status(format!("Renamed to {new_name}"));
    }

    pub fn duplicate_path(&mut self, path: &Path) {
        let Some(parent) = path.parent() else {
            return;
        };
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");

        let make_name = |idx: usize| -> String {
            let suffix = if idx == 1 {
                " copy".to_string()
            } else {
                format!(" copy {idx}")
            };
            if ext.is_empty() {
                format!("{stem}{suffix}")
            } else {
                format!("{stem}{suffix}.{ext}")
            }
        };

        let mut copy_path = parent.join(make_name(1));
        let mut idx = 2usize;
        while copy_path.exists() {
            copy_path = parent.join(make_name(idx));
            idx += 1;
        }

        if let Err(e) = std::fs::copy(path, &copy_path) {
            self.error_message = Some(format!("Duplicate failed: {e}"));
            return;
        }

        if let Some(dir) = self.current_dir.clone() {
            self.folder_items = scan_folder(&dir, self.sort_order);
            if let Some(cur) = self.doc.as_ref().map(|d| &d.metadata.file_path) {
                self.current_index = self.folder_items.iter().position(|it| &it.path == cur);
            }
        }
        self.dock_last_interact = Instant::now();
        self.set_status(format!(
            "Duplicated {}",
            copy_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file")
        ));
    }

    pub fn request_trash_current(&mut self) {
        if let Some(doc) = &self.doc {
            self.delete_target_path = Some(doc.metadata.file_path.clone());
            self.show_delete_confirm = true;
        }
    }

    pub fn request_trash_path(&mut self, path: &Path) {
        self.delete_target_path = Some(path.to_path_buf());
        self.show_delete_confirm = true;
    }

    pub fn confirm_trash_target(&mut self) {
        let Some(target) = self.delete_target_path.take() else {
            self.move_current_to_trash();
            return;
        };
        let is_current = self
            .doc
            .as_ref()
            .map(|d| d.metadata.file_path == target)
            .unwrap_or(false);
        if is_current {
            self.move_current_to_trash();
            return;
        }
        match trash::delete(&target) {
            Ok(()) => {
                self.thumb_cache.remove(&target);
                self.folder_items.retain(|it| it.path != target);
                if let Some(cur) = self.doc.as_ref().map(|d| &d.metadata.file_path) {
                    self.current_index = self.folder_items.iter().position(|it| &it.path == cur);
                }
                self.set_status("Moved image to Trash");
            }
            Err(e) => {
                self.error_message = Some(format!("Failed to move to Trash: {e}"));
            }
        }
    }

    pub fn move_current_to_trash(&mut self) {
        let Some(doc) = &self.doc else { return };
        let path = doc.metadata.file_path.clone();
        match trash::delete(&path) {
            Ok(()) => {
                self.thumb_cache.remove(&path);
                self.folder_items.retain(|it| it.path != path);
                if self.folder_items.is_empty() {
                    self.doc = None;
                    self.display_texture = None;
                    self.original_texture = None;
                    self.histogram = None;
                    self.current_index = None;
                } else {
                    let next = self
                        .current_index
                        .unwrap_or(0)
                        .min(self.folder_items.len() - 1);
                    let next_path = self.folder_items[next].path.clone();
                    self.load_path(next_path, false);
                }
                self.set_status("Moved image to Trash");
            }
            Err(e) => {
                self.error_message = Some(format!("Failed to move to Trash: {e}"));
            }
        }
    }

    pub fn fit_to_window(&mut self) {
        self.fit_mode = true;
        self.pan = Vec2::ZERO;
        self.badge_last_interact = Instant::now();
    }

    pub fn set_zoom_actual(&mut self) {
        self.fit_mode = false;
        self.zoom = 1.0;
        self.pan = Vec2::ZERO;
        self.badge_last_interact = Instant::now();
    }

    pub fn zoom_by(&mut self, factor: f32) {
        self.fit_mode = false;
        self.zoom = (self.zoom * factor).clamp(0.02, 64.0);
        self.active_zoom_until = Some(Instant::now() + Duration::from_millis(420));
        self.badge_last_interact = Instant::now();
    }

    pub fn toggle_slideshow(&mut self) {
        if self.folder_items.len() < 2 {
            self.slideshow.active = false;
            return;
        }
        self.slideshow.active = !self.slideshow.active;
        self.slideshow.last_advance = Instant::now();
    }

    pub fn sample_display_pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        let doc = self.doc.as_ref()?;
        let (w, h) = doc.base_rgba.dimensions();
        if x >= w || y >= h {
            return None;
        }
        Some(doc.base_rgba.get_pixel(x, y).0)
    }

    pub fn ensure_original_texture(&mut self, ctx: &egui::Context) {
        if self.original_texture.is_some() {
            return;
        }
        if let Some(doc) = &self.doc {
            let src = doc.fit_rgba.as_ref().unwrap_or(&doc.base_rgba);
            let orig_ci = rgba_to_color_image(src);
            self.original_texture = Some(ctx.load_texture(
                "imagine_orig",
                orig_ci,
                TextureOptions::NEAREST,
            ));
        }
    }

    fn refresh_textures(&mut self, ctx: &egui::Context) {
        let want_fullres = !self.fit_mode && self.zoom >= 0.70;

        // Upgrade fit-resolution texture to full-res if user zoomed in
        if !self.textures_dirty && want_fullres && !self.display_is_fullres {
            if let Some(doc) = &self.doc {
                if doc.fit_rgba.is_some() {
                    self.textures_dirty = true;
                }
            }
        }

        // Lazy histogram computation only when Inspector Info tab is visible
        if self.show_right_panel
            && self.inspector_tab == InspectorTab::Info
            && self.histogram.is_none()
        {
            if let Some(doc) = &self.doc {
                let src = if self.adjustments.is_identity() {
                    std::borrow::Cow::Borrowed(doc.fit_rgba.as_ref().unwrap_or(&doc.base_rgba))
                } else {
                    std::borrow::Cow::Owned(apply_adjustments(&doc.base_rgba, &self.adjustments))
                };
                self.histogram = Some(compute_histogram(&src));
            }
        }

        let interactive_dragging = self
            .last_adj_change
            .map(|t| t.elapsed() < Duration::from_millis(160))
            .unwrap_or(false);

        if !self.textures_dirty && self.needs_fullres_refresh && !interactive_dragging {
            self.textures_dirty = true;
        }

        if !self.textures_dirty {
            return;
        }

        let Some(doc) = &mut self.doc else { return };
        let use_preview = interactive_dragging && !self.adjustments.is_identity();

        if use_preview && doc.preview_rgba.is_none() {
            doc.preview_rgba = Some(make_preview_image(&doc.base_rgba, PREVIEW_MAX_DIM));
        }

        let (src_ref, is_full): (&RgbaImage, bool) = if use_preview {
            (doc.preview_rgba.as_ref().unwrap_or(&doc.base_rgba), false)
        } else if !want_fullres {
            if let Some(fit) = &doc.fit_rgba {
                (fit, false)
            } else {
                (&doc.base_rgba, true)
            }
        } else {
            (&doc.base_rgba, true)
        };

        // Zero-copy fast path when identity adjustments and RGB channel view
        let ci = if self.adjustments.is_identity() && self.channel_view == ChannelView::Rgba {
            rgba_to_color_image(src_ref)
        } else {
            let adjusted = apply_adjustments(src_ref, &self.adjustments);
            if self.channel_view == ChannelView::Rgba {
                rgba_to_color_image(&adjusted)
            } else {
                let viewed = apply_channel_view(&adjusted, self.channel_view);
                rgba_to_color_image(&viewed)
            }
        };

        let filter = if self.zoom >= 4.0 {
            TextureOptions::NEAREST
        } else {
            TextureOptions::LINEAR
        };
        self.display_texture = Some(ctx.load_texture("imagine_disp", ci, filter));
        self.display_is_fullres = is_full;
        self.textures_dirty = false;
        if !use_preview {
            self.needs_fullres_refresh = false;
        } else {
            ctx.request_repaint_after(Duration::from_millis(170));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.wants_keyboard_input() {
            return;
        }

        let cmd = ctx.input(|i| i.modifiers.command || i.modifiers.ctrl);
        let shift = ctx.input(|i| i.modifiers.shift);

        if cmd && ctx.input(|i| i.key_pressed(Key::O)) {
            self.open_file_dialog();
            return;
        }
        if cmd && shift && ctx.input(|i| i.key_pressed(Key::S)) {
            self.inspector_tab = InspectorTab::Export;
            self.show_right_panel = true;
            return;
        }
        if cmd && ctx.input(|i| i.key_pressed(Key::S)) {
            self.save_overwrite();
            return;
        }
        if cmd && ctx.input(|i| i.key_pressed(Key::C)) {
            self.copy_image_to_clipboard();
            return;
        }
        if cmd && shift && ctx.input(|i| i.key_pressed(Key::Z)) {
            self.redo();
            return;
        }
        if cmd && ctx.input(|i| i.key_pressed(Key::Comma)) {
            self.show_settings_modal = !self.show_settings_modal;
            return;
        }
        if cmd && ctx.input(|i| i.key_pressed(Key::Z)) {
            self.undo();
            return;
        }

        if cmd {
            return;
        }

        ctx.input(|i| {
            if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::PageDown) {
                self.next_image();
            } else if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::PageUp) {
                self.prev_image();
            } else if i.key_pressed(Key::Home) {
                self.first_image();
            } else if i.key_pressed(Key::End) {
                self.last_image();
            } else if i.key_pressed(Key::F) || i.key_pressed(Key::Num0) {
                self.fit_to_window();
            } else if i.key_pressed(Key::Num1) {
                self.set_zoom_actual();
            } else if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                self.zoom_by(1.25);
            } else if i.key_pressed(Key::Minus) {
                self.zoom_by(0.8);
            } else if i.key_pressed(Key::R) {
                if shift {
                    self.rotate_90_ccw();
                } else {
                    self.rotate_90_cw();
                }
            } else if i.key_pressed(Key::H) {
                self.flip_horizontal();
            } else if i.key_pressed(Key::V) {
                self.flip_vertical();
            } else if i.key_pressed(Key::C) {
                self.enter_crop_mode();
            } else if i.key_pressed(Key::E) {
                self.tool = ToolMode::Eyedropper;
            } else if i.key_pressed(Key::P) {
                self.tool = ToolMode::Annotate(AnnotationKind::Pen);
            } else if i.key_pressed(Key::L) {
                self.tool = ToolMode::Annotate(AnnotationKind::Line);
            } else if i.key_pressed(Key::A) {
                self.tool = ToolMode::Annotate(AnnotationKind::Arrow);
            } else if i.key_pressed(Key::U) {
                self.tool = ToolMode::Annotate(AnnotationKind::Rect);
            } else if i.key_pressed(Key::O) {
                self.tool = ToolMode::Annotate(AnnotationKind::Ellipse);
            } else if i.key_pressed(Key::X) {
                self.tool = ToolMode::Annotate(AnnotationKind::Pixelate);
            } else if i.key_pressed(Key::G) {
                if shift {
                    self.show_gallery = !self.show_gallery;
                } else {
                    self.show_pixel_grid = !self.show_pixel_grid;
                }
            } else if i.key_pressed(Key::M) {
                self.show_minimap = !self.show_minimap;
            } else if i.key_pressed(Key::I) {
                self.show_right_panel = !self.show_right_panel;
            } else if i.key_pressed(Key::B) {
                self.show_filmstrip = !self.show_filmstrip;
            } else if i.key_pressed(Key::Tab) {
                self.zen_mode = !self.zen_mode;
            } else if i.key_pressed(Key::Backslash) {
                self.split_compare = !self.split_compare;
            } else if i.key_pressed(Key::F5) {
                self.toggle_slideshow();
            } else if i.key_pressed(Key::F11) {
                let is_fs = i.viewport().fullscreen.unwrap_or(false);
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!is_fs));
            } else if i.key_pressed(Key::Questionmark) || i.key_pressed(Key::F1) {
                self.show_shortcuts_modal = !self.show_shortcuts_modal;
            } else if i.key_pressed(Key::Enter) && self.tool == ToolMode::Crop {
                self.apply_crop();
            } else if i.key_pressed(Key::Escape) {
                if self.rename_dialog.open {
                    self.rename_dialog.open = false;
                } else if self.info_modal_meta.is_some() {
                    self.info_modal_meta = None;
                } else if self.show_settings_modal {
                    self.show_settings_modal = false;
                } else if self.show_shortcuts_modal {
                    self.show_shortcuts_modal = false;
                } else if self.show_delete_confirm {
                    self.show_delete_confirm = false;
                    self.delete_target_path = None;
                } else if self.resize_dialog.open {
                    self.resize_dialog.open = false;
                } else if self.show_gallery {
                    self.show_gallery = false;
                } else if self.tool == ToolMode::Crop {
                    self.crop_state = None;
                    self.tool = ToolMode::Pan;
                } else if self.tool != ToolMode::Pan {
                    self.tool = ToolMode::Pan;
                } else if self.zen_mode {
                    self.zen_mode = false;
                }
            } else if (i.key_pressed(Key::Delete) || i.key_pressed(Key::Backspace))
                && self.doc.is_some()
                && self.tool != ToolMode::Crop
            {
                self.request_trash_current();
            }
        });
    }

    fn tick_animation(&mut self, ctx: &egui::Context) {
        let Some(doc) = &mut self.doc else { return };
        if doc.frames.len() <= 1 || !doc.anim_playing {
            return;
        }
        let cur_delay = doc.frames[doc.anim_frame_idx].delay;
        let scaled_delay = Duration::from_secs_f32(
            (cur_delay.as_secs_f32() / doc.anim_speed.max(0.1)).max(0.01),
        );
        if doc.anim_last_tick.elapsed() >= scaled_delay {
            doc.anim_frame_idx = (doc.anim_frame_idx + 1) % doc.frames.len();
            doc.base_rgba = doc.frames[doc.anim_frame_idx].rgba.clone();
            doc.fit_rgba = None;
            doc.anim_last_tick = Instant::now();
            self.textures_dirty = true;
            self.original_texture = None;
        }
        ctx.request_repaint_after(Duration::from_millis(16));
    }

    fn tick_slideshow(&mut self, ctx: &egui::Context) {
        if !self.slideshow.active || self.folder_items.len() < 2 {
            return;
        }
        let interval = Duration::from_secs_f32(self.slideshow.interval_secs.max(0.5));
        if self.slideshow.last_advance.elapsed() >= interval {
            self.slideshow.last_advance = Instant::now();
            self.next_image();
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            if let Some(path) = file.path {
                if path.is_dir() || is_supported_image(&path) {
                    self.load_path(path, true);
                    break;
                }
            }
        }
    }

    fn draw_modals(&mut self, ctx: &egui::Context) {
        if self.resize_dialog.open {
            let mut open = self.resize_dialog.open;
            egui::Window::new("Resize Image")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.checkbox(&mut self.resize_dialog.lock_aspect, "Lock Aspect Ratio");
                    ui.horizontal(|ui| {
                        ui.label("Width:");
                        if ui
                            .text_edit_singleline(&mut self.resize_dialog.width_input)
                            .changed()
                            && self.resize_dialog.lock_aspect
                        {
                            if let Ok(w) = self.resize_dialog.width_input.trim().parse::<u32>() {
                                let h = ((w as f32 / self.resize_dialog.orig_aspect).round() as u32)
                                    .max(1);
                                self.resize_dialog.height_input = h.to_string();
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Height:");
                        if ui
                            .text_edit_singleline(&mut self.resize_dialog.height_input)
                            .changed()
                            && self.resize_dialog.lock_aspect
                        {
                            if let Ok(h) = self.resize_dialog.height_input.trim().parse::<u32>() {
                                let w = ((h as f32 * self.resize_dialog.orig_aspect).round() as u32)
                                    .max(1);
                                self.resize_dialog.width_input = w.to_string();
                            }
                        }
                    });

                    egui::ComboBox::from_label("Resampling")
                        .selected_text(self.resize_dialog.filter.label())
                        .show_ui(ui, |ui| {
                            for f in crate::state::ResizeQuality::ALL {
                                ui.selectable_value(&mut self.resize_dialog.filter, f, f.label());
                            }
                        });

                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Apply Resize").clicked() {
                            if let (Ok(w), Ok(h)) = (
                                self.resize_dialog.width_input.trim().parse::<u32>(),
                                self.resize_dialog.height_input.trim().parse::<u32>(),
                            ) {
                                if w > 0 && h > 0 && w <= 32768 && h <= 32768 {
                                    self.apply_resize(w, h);
                                }
                            }
                        }
                        if ui.button("Cancel").clicked() {
                            self.resize_dialog.open = false;
                        }
                    });
                });
            if !open {
                self.resize_dialog.open = false;
            }
        }

        if self.show_delete_confirm {
            let fname = self
                .delete_target_path
                .as_ref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(String::from)
                .or_else(|| self.doc.as_ref().map(|d| d.metadata.file_name.clone()))
                .unwrap_or_default();
            egui::Window::new("Move to Trash?")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(format!("Move \"{fname}\" to the Trash?"));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Move to Trash").clicked() {
                            self.show_delete_confirm = false;
                            self.confirm_trash_target();
                        }
                        if ui.button("Cancel").clicked() {
                            self.show_delete_confirm = false;
                            self.delete_target_path = None;
                        }
                    });
                });
        }

        if self.rename_dialog.open {
            let mut open = true;
            let mut submit = false;
            egui::Window::new("Rename Image")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label("New filename:");
                    let resp = ui.text_edit_singleline(&mut self.rename_dialog.new_name);
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        submit = true;
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Rename").clicked() {
                            submit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            self.rename_dialog.open = false;
                        }
                    });
                });
            if submit {
                self.apply_rename();
            } else if !open {
                self.rename_dialog.open = false;
            }
        }

        if let Some(meta) = self.info_modal_meta.clone() {
            let mut open = true;
            egui::Window::new(format!("{} — Info", meta.file_name))
                .open(&mut open)
                .collapsible(false)
                .resizable(true)
                .default_width(340.0)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        egui::Grid::new("get_info_grid")
                            .num_columns(2)
                            .spacing([12.0, 4.0])
                            .striped(true)
                            .show(ui, |ui| {
                                ui.label(egui::RichText::new("Name").weak());
                                ui.label(&meta.file_name);
                                ui.end_row();

                                ui.label(egui::RichText::new("Path").weak());
                                ui.label(meta.file_path.display().to_string());
                                ui.end_row();

                                ui.label(egui::RichText::new("Format").weak());
                                ui.label(&meta.format_name);
                                ui.end_row();

                                if meta.width > 0 && meta.height > 0 {
                                    ui.label(egui::RichText::new("Dimensions").weak());
                                    ui.label(format!("{} × {} px", meta.width, meta.height));
                                    ui.end_row();
                                }

                                ui.label(egui::RichText::new("Size").weak());
                                ui.label(format_bytes(meta.file_size_bytes));
                                ui.end_row();

                                ui.label(egui::RichText::new("Modified").weak());
                                ui.label(&meta.modified_str);
                                ui.end_row();
                            });

                        if !meta.exif_entries.is_empty() {
                            ui.add_space(8.0);
                            ui.label(egui::RichText::new("EXIF Metadata").strong());
                            ui.separator();
                            egui::Grid::new("get_info_exif_grid")
                                .num_columns(2)
                                .spacing([12.0, 4.0])
                                .striped(true)
                                .show(ui, |ui| {
                                    for e in &meta.exif_entries {
                                        ui.label(egui::RichText::new(&e.tag).small().weak());
                                        ui.label(egui::RichText::new(&e.value).small());
                                        ui.end_row();
                                    }
                                });
                        }
                    });
                });
            if !open {
                self.info_modal_meta = None;
            }
        }

        if let Some(err) = self.error_message.clone() {
            egui::Window::new("Error")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new(err).color(Color32::from_rgb(245, 110, 110)));
                    ui.add_space(6.0);
                    if ui.button("OK").clicked() {
                        self.error_message = None;
                    }
                });
        }

        if self.show_shortcuts_modal {
            let mut open = true;
            egui::Window::new("Keyboard Shortcuts")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    let shortcuts = [
                        ("Right-Click", "Open Full Tools & Options Menu"),
                        ("Cmd/Ctrl + ,", "App Settings"),
                        ("Cmd/Ctrl + O", "Open Image"),
                        ("Cmd/Ctrl + S", "Save Overwrite"),
                        ("Cmd/Ctrl + Shift + S", "Export / Convert"),
                        ("Cmd/Ctrl + C", "Copy Image to Clipboard"),
                        ("Cmd/Ctrl + Z / Shift+Z", "Undo / Redo"),
                        ("Left / Right Arrow", "Previous / Next Image in Folder"),
                        ("Home / End", "First / Last Image"),
                        ("Mouse Wheel / + / -", "Zoom In / Out"),
                        ("Space + Drag", "Pan Canvas (any tool)"),
                        ("F or 0", "Fit Image to Window"),
                        ("1", "Actual Pixels (100%)"),
                        ("R / Shift+R", "Rotate 90° CW / CCW"),
                        ("H / V", "Flip Horizontal / Vertical"),
                        ("C (Enter / Esc)", "Crop Tool (Apply / Cancel)"),
                        ("E", "Eyedropper / Pixel Inspector"),
                        (
                            "P / L / A / U / O / X",
                            "Pen / Line / Arrow / Rect / Ellipse / Pixelate",
                        ),
                        ("G / Shift+G / M", "Pixel Grid / Gallery View / Minimap"),
                        ("\\", "Toggle Before/After Split Compare"),
                        ("I / B / Tab", "Inspector / Filmstrip / Zen Mode"),
                        ("F5 / F11", "Slideshow / Fullscreen"),
                        ("Delete / Backspace", "Move Current Image to Trash"),
                    ];
                    egui::Grid::new("shortcuts_grid")
                        .num_columns(2)
                        .spacing([18.0, 4.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for (k, desc) in shortcuts {
                                ui.label(egui::RichText::new(k).monospace().strong());
                                ui.label(desc);
                                ui.end_row();
                            }
                        });
                });
            if !open {
                self.show_shortcuts_modal = false;
            }
        }

        if self.show_settings_modal {
            let mut open = true;
            let mut changed = false;
            let mut theme_changed = false;
            egui::Window::new("App Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(340.0)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.label(egui::RichText::new("Window & Opening").strong());
                    ui.separator();
                    if ui
                        .checkbox(
                            &mut self.open_in_new_window,
                            "Open images from Finder in a new window",
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    ui.label(
                        egui::RichText::new(
                            "When disabled, opening an image from Finder replaces the current window.",
                        )
                        .small()
                        .weak(),
                    );

                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Appearance & Viewer").strong());
                    ui.separator();
                    if ui.checkbox(&mut self.dark_theme, "Dark Theme").changed() {
                        changed = true;
                        theme_changed = true;
                    }
                    if ui
                        .checkbox(&mut self.auto_orient, "Auto EXIF Orientation")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut self.show_filmstrip, "Show Bottom Dock")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut self.dock_auto_hide, "Auto-Hide Bottom Dock")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut self.dock_item_size, 32.0..=112.0)
                                .text("Dock Item Size")
                                .suffix("px")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .add(
                            egui::Slider::new(&mut self.gallery_item_size, 80.0..=320.0)
                                .text("Gallery Size")
                                .suffix("px")
                                .max_decimals(0),
                        )
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut self.show_pixel_grid, "Show Pixel Grid at >=800%")
                        .changed()
                    {
                        changed = true;
                    }
                    if ui
                        .checkbox(&mut self.show_minimap, "Show Navigator Minimap")
                        .changed()
                    {
                        changed = true;
                    }

                    #[cfg(target_os = "macos")]
                    {
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new("macOS Integration").strong());
                        ui.separator();
                        if ui.button("Set Imagine as Default Image App").clicked() {
                            self.set_default_image_viewer();
                        }
                    }

                    ui.add_space(10.0);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Done").clicked() {
                            self.show_settings_modal = false;
                        }
                    });
                });
            if theme_changed {
                self.apply_theme(ctx);
            }
            if changed {
                self.save_settings();
            }
            if !open {
                self.show_settings_modal = false;
            }
        }
    }

    fn update_window_title(&mut self, ctx: &egui::Context) {
        let desired = if let Some(doc) = &self.doc {
            let dirty_star =
                if doc.dirty || !self.adjustments.is_identity() || !self.annotations.is_empty() {
                    " *"
                } else {
                    ""
                };
            format!("{}{} — Imagine", doc.metadata.file_name, dirty_star)
        } else {
            "Imagine — Rust Image Viewer & Studio".to_string()
        };
        if desired != self.last_window_title {
            self.last_window_title = desired.clone();
            ctx.send_viewport_cmd(ViewportCommand::Title(desired));
        }
    }
}

impl eframe::App for ImagineApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some((_, ts)) = &self.status_message {
            if ts.elapsed() > Duration::from_secs(4) {
                self.status_message = None;
            }
        }

        #[cfg(target_os = "macos")]
        for path in crate::macos::take_pending_open_files() {
            if path.is_dir() || is_supported_image(&path) {
                let already_in_this_window = self.loading_path.as_ref() == Some(&path)
                    || self.doc.as_ref().map(|d| &d.metadata.file_path) == Some(&path);
                if already_in_this_window {
                    continue;
                }
                let window_busy = self.doc.is_some() || self.loading_path.is_some();
                if self.open_in_new_window && window_busy {
                    if let Err(e) = crate::macos::open_path_in_new_window(&path) {
                        self.error_message = Some(e);
                    }
                } else {
                    self.load_path(path, true);
                }
            }
        }

        self.drain_loaded_images(ctx);
        self.drain_thumbnails(ctx);
        self.handle_dropped_files(ctx);
        self.tick_animation(ctx);
        self.tick_slideshow(ctx);
        self.handle_shortcuts(ctx);
        self.refresh_textures(ctx);
        self.update_window_title(ctx);

        if self.show_gallery {
            ui::gallery::draw_gallery(self, ctx);
        } else {
            // Side panels & tools only appear if explicitly activated by user
            ui::left_tools::draw_left_tools(self, ctx);
            ui::right_panel::draw_right_panel(self, ctx);
            ui::canvas::draw_canvas(self, ctx);
            ui::filmstrip::draw_filmstrip(self, ctx);
        }

        self.draw_modals(ctx);
    }
}
