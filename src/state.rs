use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::Color32;
use image::imageops::FilterType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationKind {
    Pen,
    Line,
    Arrow,
    Rect,
    Ellipse,
    Pixelate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    Pan,
    Eyedropper,
    Crop,
    Annotate(AnnotationKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelView {
    Rgba,
    Red,
    Green,
    Blue,
    Alpha,
    Luminance,
}

impl ChannelView {
    pub fn label(self) -> &'static str {
        match self {
            Self::Rgba => "RGB",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Alpha => "Alpha",
            Self::Luminance => "Luma",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Rgba,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Alpha,
        Self::Luminance,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BgMode {
    Checkerboard,
    Dark,
    Light,
    Neutral,
}

impl BgMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Checkerboard => "Checker",
            Self::Dark => "Dark",
            Self::Light => "Light",
            Self::Neutral => "Gray",
        }
    }

    pub const ALL: [Self; 4] = [Self::Checkerboard, Self::Dark, Self::Light, Self::Neutral];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    NameAsc,
    NameDesc,
    ModifiedDesc,
    ModifiedAsc,
    SizeDesc,
    SizeAsc,
}

impl SortOrder {
    pub fn label(self) -> &'static str {
        match self {
            Self::NameAsc => "Name (A-Z)",
            Self::NameDesc => "Name (Z-A)",
            Self::ModifiedDesc => "Newest First",
            Self::ModifiedAsc => "Oldest First",
            Self::SizeDesc => "Largest First",
            Self::SizeAsc => "Smallest First",
        }
    }

    pub const ALL: [Self; 6] = [
        Self::NameAsc,
        Self::NameDesc,
        Self::ModifiedDesc,
        Self::ModifiedAsc,
        Self::SizeDesc,
        Self::SizeAsc,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InspectorTab {
    Info,
    Adjust,
    Filters,
    Export,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Adjustments {
    pub exposure: f32,    // -2.0 .. 2.0
    pub contrast: f32,    // -1.0 .. 1.0
    pub saturation: f32,  // -1.0 .. 1.0
    pub hue: f32,         // -180.0 .. 180.0
    pub gamma: f32,       // 0.2 .. 3.0
    pub temperature: f32, // -1.0 .. 1.0
    pub sharpness: f32,   // 0.0 .. 2.0
    pub blur: f32,        // 0.0 .. 8.0
    pub vignette: f32,    // 0.0 .. 1.0
    pub grayscale: bool,
    pub sepia: bool,
    pub invert: bool,
    pub auto_levels: bool,
}

impl Default for Adjustments {
    fn default() -> Self {
        Self {
            exposure: 0.0,
            contrast: 0.0,
            saturation: 0.0,
            hue: 0.0,
            gamma: 1.0,
            temperature: 0.0,
            sharpness: 0.0,
            blur: 0.0,
            vignette: 0.0,
            grayscale: false,
            sepia: false,
            invert: false,
            auto_levels: false,
        }
    }
}

impl Adjustments {
    pub fn is_identity(&self) -> bool {
        self.exposure.abs() < 1e-3
            && self.contrast.abs() < 1e-3
            && self.saturation.abs() < 1e-3
            && self.hue.abs() < 1e-2
            && (self.gamma - 1.0).abs() < 1e-3
            && self.temperature.abs() < 1e-3
            && self.sharpness < 1e-3
            && self.blur < 1e-3
            && self.vignette < 1e-3
            && !self.grayscale
            && !self.sepia
            && !self.invert
            && !self.auto_levels
    }
}

#[derive(Debug, Clone)]
pub struct Annotation {
    pub kind: AnnotationKind,
    /// Image-space pixel coordinates.
    /// For Pen: polyline points.
    /// For Line/Arrow/Rect/Ellipse/Pixelate: [start, end].
    pub points: Vec<[f32; 2]>,
    pub color: [u8; 4],
    pub stroke_width: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropAspect {
    Free,
    Original,
    Square,
    Ratio4x3,
    Ratio3x2,
    Ratio16x9,
    Ratio9x16,
}

impl CropAspect {
    pub fn label(self) -> &'static str {
        match self {
            Self::Free => "Free",
            Self::Original => "Original",
            Self::Square => "1:1",
            Self::Ratio4x3 => "4:3",
            Self::Ratio3x2 => "3:2",
            Self::Ratio16x9 => "16:9",
            Self::Ratio9x16 => "9:16",
        }
    }

    pub fn ratio(self, orig_w: u32, orig_h: u32) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Original => Some(orig_w.max(1) as f32 / orig_h.max(1) as f32),
            Self::Square => Some(1.0),
            Self::Ratio4x3 => Some(4.0 / 3.0),
            Self::Ratio3x2 => Some(3.0 / 2.0),
            Self::Ratio16x9 => Some(16.0 / 9.0),
            Self::Ratio9x16 => Some(9.0 / 16.0),
        }
    }

    pub const ALL: [Self; 7] = [
        Self::Free,
        Self::Original,
        Self::Square,
        Self::Ratio4x3,
        Self::Ratio3x2,
        Self::Ratio16x9,
        Self::Ratio9x16,
    ];
}

#[derive(Debug, Clone, Copy)]
pub struct CropState {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub aspect: CropAspect,
    pub dragging_handle: Option<CropHandle>,
    pub drag_start_img: [f32; 2],
    pub orig_rect: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CropHandle {
    Move,
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Png,
    Jpeg,
    WebP,
    Bmp,
    Tiff,
    Gif,
    Qoi,
    Ico,
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Bmp => "BMP",
            Self::Tiff => "TIFF",
            Self::Gif => "GIF",
            Self::Qoi => "QOI",
            Self::Ico => "ICO",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
            Self::Bmp => "bmp",
            Self::Tiff => "tiff",
            Self::Gif => "gif",
            Self::Qoi => "qoi",
            Self::Ico => "ico",
        }
    }

    pub const ALL: [Self; 8] = [
        Self::Png,
        Self::Jpeg,
        Self::WebP,
        Self::Bmp,
        Self::Tiff,
        Self::Gif,
        Self::Qoi,
        Self::Ico,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeQuality {
    Nearest,
    Bilinear,
    Bicubic,
    Lanczos3,
}

impl ResizeQuality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest (Pixelated)",
            Self::Bilinear => "Bilinear (Fast)",
            Self::Bicubic => "Bicubic (Smooth)",
            Self::Lanczos3 => "Lanczos3 (Sharp)",
        }
    }

    pub fn to_filter(self) -> FilterType {
        match self {
            Self::Nearest => FilterType::Nearest,
            Self::Bilinear => FilterType::Triangle,
            Self::Bicubic => FilterType::CatmullRom,
            Self::Lanczos3 => FilterType::Lanczos3,
        }
    }

    pub const ALL: [Self; 4] = [
        Self::Nearest,
        Self::Bilinear,
        Self::Bicubic,
        Self::Lanczos3,
    ];
}

#[derive(Debug, Clone)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub jpeg_quality: u8,
    pub resize_enabled: bool,
    pub target_width: u32,
    pub target_height: u32,
    pub lock_aspect: bool,
    pub filter: ResizeQuality,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::Png,
            jpeg_quality: 92,
            resize_enabled: false,
            target_width: 1920,
            target_height: 1080,
            lock_aspect: true,
            filter: ResizeQuality::Lanczos3,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExifEntry {
    pub tag: String,
    pub value: String,
}

#[derive(Debug, Clone)]
pub struct ImageMetadata {
    pub file_name: String,
    pub file_path: PathBuf,
    pub format_name: String,
    pub width: u32,
    pub height: u32,
    pub color_type: String,
    pub file_size_bytes: u64,
    pub modified_str: String,
    pub exif_entries: Vec<ExifEntry>,
    pub frame_count: usize,
}

#[derive(Debug, Clone)]
pub struct HistogramData {
    pub r: [u32; 256],
    pub g: [u32; 256],
    pub b: [u32; 256],
    pub luma: [u32; 256],
    pub max_count: u32,
}

impl Default for HistogramData {
    fn default() -> Self {
        Self {
            r: [0; 256],
            g: [0; 256],
            b: [0; 256],
            luma: [0; 256],
            max_count: 1,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PixelSample {
    pub x: u32,
    pub y: u32,
    pub rgba: [u8; 4],
}

impl PixelSample {
    pub fn hex(&self) -> String {
        if self.rgba[3] == 255 {
            format!("#{:02X}{:02X}{:02X}", self.rgba[0], self.rgba[1], self.rgba[2])
        } else {
            format!(
                "#{:02X}{:02X}{:02X}{:02X}",
                self.rgba[0], self.rgba[1], self.rgba[2], self.rgba[3]
            )
        }
    }

    pub fn color32(&self) -> Color32 {
        Color32::from_rgba_unmultiplied(self.rgba[0], self.rgba[1], self.rgba[2], self.rgba[3])
    }
}

#[derive(Debug, Clone)]
pub struct AnimationFrame {
    pub rgba: image::RgbaImage,
    pub delay: Duration,
}

#[derive(Debug, Clone)]
pub struct ResizeDialogState {
    pub open: bool,
    pub width_input: String,
    pub height_input: String,
    pub lock_aspect: bool,
    pub filter: ResizeQuality,
    pub orig_aspect: f32,
}

impl Default for ResizeDialogState {
    fn default() -> Self {
        Self {
            open: false,
            width_input: "1920".into(),
            height_input: "1080".into(),
            lock_aspect: true,
            filter: ResizeQuality::Lanczos3,
            orig_aspect: 16.0 / 9.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SlideshowState {
    pub active: bool,
    pub interval_secs: f32,
    pub last_advance: Instant,
}

impl Default for SlideshowState {
    fn default() -> Self {
        Self {
            active: false,
            interval_secs: 3.0,
            last_advance: Instant::now(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct FolderItem {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    pub modified_secs: u64,
}

#[derive(Debug, Clone)]
pub struct RenameDialogState {
    pub open: bool,
    pub target_path: PathBuf,
    pub new_name: String,
}

impl Default for RenameDialogState {
    fn default() -> Self {
        Self {
            open: false,
            target_path: PathBuf::new(),
            new_name: String::new(),
        }
    }
}
