use std::f32::consts::PI;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Local};
use egui::ColorImage;
use image::codecs::gif::GifDecoder;
use image::codecs::jpeg::JpegEncoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageFormat, ImageReader, Rgba, RgbaImage};
use rayon::prelude::*;

use crate::state::{
    Adjustments, AnimationFrame, Annotation, AnnotationKind, ChannelView, ExifEntry, ExportFormat,
    ExportSettings, FolderItem, HistogramData, ImageMetadata, SortOrder,
};

pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "tif", "tiff", "tga", "ico", "pnm", "pbm", "pgm",
    "ppm", "qoi", "hdr", "exr", "dds",
];

pub fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

pub struct LoadedImage {
    pub base_rgba: RgbaImage,
    pub frames: Vec<AnimationFrame>,
    pub metadata: ImageMetadata,
}

pub fn load_image_from_path(path: &Path, auto_orient: bool) -> Result<LoadedImage, String> {
    let fs_meta = std::fs::metadata(path).map_err(|e| format!("Failed to read metadata: {e}"))?;
    let file_size_bytes = fs_meta.len();
    let modified_str = fs_meta
        .modified()
        .ok()
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_else(|| "Unknown".into());

    let (orientation, exif_entries) = read_exif(path);

    let reader = ImageReader::open(path)
        .map_err(|e| format!("Failed to open file: {e}"))?
        .with_guessed_format()
        .map_err(|e| format!("Failed to detect format: {e}"))?;

    let format = reader.format();
    let format_name = format
        .map(|f| format!("{f:?}").to_uppercase())
        .unwrap_or_else(|| {
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("IMAGE")
                .to_ascii_uppercase()
        });

    // Try animated decode for GIF / WebP first
    let mut frames: Vec<AnimationFrame> = Vec::new();
    if matches!(format, Some(ImageFormat::Gif)) {
        if let Ok(file) = File::open(path) {
            if let Ok(decoder) = GifDecoder::new(BufReader::new(file)) {
                if let Ok(decoded_frames) = decoder.into_frames().collect_frames() {
                    if decoded_frames.len() > 1 {
                        for f in decoded_frames {
                            let (numer, denom) = f.delay().numer_denom_ms();
                            let ms = if denom == 0 { 100 } else { (numer / denom).max(16) };
                            let mut rgba = f.into_buffer();
                            if auto_orient {
                                rgba = apply_exif_orientation(rgba, orientation);
                            }
                            frames.push(AnimationFrame {
                                rgba,
                                delay: Duration::from_millis(ms as u64),
                            });
                        }
                    }
                }
            }
        }
    } else if matches!(format, Some(ImageFormat::WebP)) {
        if let Ok(file) = File::open(path) {
            if let Ok(decoder) = WebPDecoder::new(BufReader::new(file)) {
                if decoder.has_animation() {
                    if let Ok(decoded_frames) = decoder.into_frames().collect_frames() {
                        if decoded_frames.len() > 1 {
                            for f in decoded_frames {
                                let (numer, denom) = f.delay().numer_denom_ms();
                                let ms = if denom == 0 { 100 } else { (numer / denom).max(16) };
                                let mut rgba = f.into_buffer();
                                if auto_orient {
                                    rgba = apply_exif_orientation(rgba, orientation);
                                }
                                frames.push(AnimationFrame {
                                    rgba,
                                    delay: Duration::from_millis(ms as u64),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    let (base_rgba, color_type) = if !frames.is_empty() {
        let first = frames[0].rgba.clone();
        (first, "RGBA8 (Animated)".to_string())
    } else {
        let dyn_img = reader
            .decode()
            .map_err(|e| format!("Failed to decode image: {e}"))?;
        let color_type = format!("{:?}", dyn_img.color());
        let mut rgba = dyn_img.to_rgba8();
        if auto_orient {
            rgba = apply_exif_orientation(rgba, orientation);
        }
        (rgba, color_type)
    };

    let (width, height) = base_rgba.dimensions();
    let frame_count = frames.len().max(1);

    let metadata = ImageMetadata {
        file_name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_string(),
        file_path: path.to_path_buf(),
        format_name,
        width,
        height,
        color_type,
        file_size_bytes,
        modified_str,
        exif_entries,
        frame_count,
    };

    Ok(LoadedImage {
        base_rgba,
        frames,
        metadata,
    })
}

pub fn inspect_image_metadata(path: &Path) -> Result<ImageMetadata, String> {
    let fs_meta = std::fs::metadata(path).map_err(|e| format!("Failed to read metadata: {e}"))?;
    let file_size_bytes = fs_meta.len();
    let modified_str = fs_meta
        .modified()
        .ok()
        .map(|t| {
            let dt: DateTime<Local> = t.into();
            dt.format("%Y-%m-%d %H:%M:%S").to_string()
        })
        .unwrap_or_else(|| "Unknown".into());

    let (_, exif_entries) = read_exif(path);
    let (width, height, format_name) = match ImageReader::open(path)
        .ok()
        .and_then(|r| r.with_guessed_format().ok())
    {
        Some(reader) => {
            let fmt = reader
                .format()
                .map(|f| format!("{f:?}").to_uppercase())
                .unwrap_or_else(|| {
                    path.extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("IMAGE")
                        .to_ascii_uppercase()
                });
            let (w, h) = reader.into_dimensions().unwrap_or((0, 0));
            (w, h, fmt)
        }
        None => (
            0,
            0,
            path.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("IMAGE")
                .to_ascii_uppercase(),
        ),
    };

    Ok(ImageMetadata {
        file_name: path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Untitled")
            .to_string(),
        file_path: path.to_path_buf(),
        format_name,
        width,
        height,
        color_type: "Image File".into(),
        file_size_bytes,
        modified_str,
        exif_entries,
        frame_count: 1,
    })
}

fn read_exif(path: &Path) -> (u32, Vec<ExifEntry>) {
    let Ok(file) = File::open(path) else {
        return (1, Vec::new());
    };
    let mut reader = BufReader::new(file);
    let Ok(exif_data) = exif::Reader::new().read_from_container(&mut reader) else {
        return (1, Vec::new());
    };

    let orientation = exif_data
        .get_field(exif::Tag::Orientation, exif::In::PRIMARY)
        .and_then(|f| f.value.get_uint(0))
        .unwrap_or(1);

    let mut entries = Vec::new();
    for field in exif_data.fields() {
        if field.ifd_num != exif::In::PRIMARY && field.ifd_num != exif::In::THUMBNAIL {
            continue;
        }
        let val = field.display_value().with_unit(&exif_data).to_string();
        let trimmed = val.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Skip very long binary/maker note dumps
        if trimmed.len() > 140 {
            continue;
        }
        entries.push(ExifEntry {
            tag: field.tag.to_string(),
            value: trimmed.to_string(),
        });
    }
    entries.sort_by(|a, b| a.tag.cmp(&b.tag));
    entries.dedup_by(|a, b| a.tag == b.tag && a.value == b.value);

    (orientation, entries)
}

fn apply_exif_orientation(img: RgbaImage, orientation: u32) -> RgbaImage {
    match orientation {
        2 => image::imageops::flip_horizontal(&img),
        3 => image::imageops::rotate180(&img),
        4 => image::imageops::flip_vertical(&img),
        5 => image::imageops::flip_horizontal(&image::imageops::rotate90(&img)),
        6 => image::imageops::rotate90(&img),
        7 => image::imageops::flip_horizontal(&image::imageops::rotate270(&img)),
        8 => image::imageops::rotate270(&img),
        _ => img,
    }
}

pub fn scan_folder(dir: &Path, sort: SortOrder) -> Vec<FolderItem> {
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items: Vec<FolderItem> = read_dir
        .filter_map(|e| e.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() || !is_supported_image(&path) {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().to_string();
            let meta = entry.metadata().ok()?;
            let size = meta.len();
            let modified_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            Some(FolderItem {
                path,
                name,
                size,
                modified_secs,
            })
        })
        .collect();

    sort_folder_items(&mut items, sort);
    items
}

pub fn sort_folder_items(items: &mut [FolderItem], sort: SortOrder) {
    match sort {
        SortOrder::NameAsc => items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase())),
        SortOrder::NameDesc => items.sort_by(|a, b| b.name.to_lowercase().cmp(&a.name.to_lowercase())),
        SortOrder::ModifiedDesc => items.sort_by(|a, b| b.modified_secs.cmp(&a.modified_secs)),
        SortOrder::ModifiedAsc => items.sort_by(|a, b| a.modified_secs.cmp(&b.modified_secs)),
        SortOrder::SizeDesc => items.sort_by(|a, b| b.size.cmp(&a.size)),
        SortOrder::SizeAsc => items.sort_by(|a, b| a.size.cmp(&b.size)),
    }
}

pub fn load_thumbnail_color_image(path: &Path, max_dim: u32) -> Option<ColorImage> {
    let reader = ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let dyn_img = reader.decode().ok()?;
    let (w, h) = (dyn_img.width(), dyn_img.height());
    let thumb = if w <= max_dim && h <= max_dim {
        dyn_img.to_rgba8()
    } else {
        // Fast thumbnailing: nearest-step down if huge, then smooth thumbnail
        let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
        let nw = ((w as f32 * scale).round() as u32).max(1);
        let nh = ((h as f32 * scale).round() as u32).max(1);
        let rgba = dyn_img.to_rgba8();
        image::imageops::resize(&rgba, nw, nh, image::imageops::FilterType::Triangle)
    };
    Some(rgba_to_color_image(&thumb))
}

pub fn rgba_to_color_image(img: &RgbaImage) -> ColorImage {
    let size = [img.width() as usize, img.height() as usize];
    ColorImage::from_rgba_unmultiplied(size, img.as_raw())
}

pub fn downscale_if_needed(src: &RgbaImage, max_dim: u32) -> Option<RgbaImage> {
    let (w, h) = src.dimensions();
    if w <= max_dim && h <= max_dim {
        return None;
    }
    let scale = (max_dim as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(1);
    let nh = ((h as f32 * scale).round() as u32).max(1);
    Some(image::imageops::resize(
        src,
        nw,
        nh,
        image::imageops::FilterType::Triangle,
    ))
}

pub fn make_preview_image(src: &RgbaImage, max_dim: u32) -> RgbaImage {
    downscale_if_needed(src, max_dim).unwrap_or_else(|| src.clone())
}

pub fn compute_histogram(img: &RgbaImage) -> HistogramData {
    let mut data = HistogramData::default();
    let raw = img.as_raw();
    // Stride if huge image so histogram stays instant
    let pixel_count = raw.len() / 4;
    let step = (pixel_count / 300_000).max(1);

    for i in (0..pixel_count).step_by(step) {
        let idx = i * 4;
        let r = raw[idx];
        let g = raw[idx + 1];
        let b = raw[idx + 2];
        let luma = (0.2126 * r as f32 + 0.7152 * g as f32 + 0.0722 * b as f32).round() as usize;
        data.r[r as usize] += 1;
        data.g[g as usize] += 1;
        data.b[b as usize] += 1;
        data.luma[luma.min(255)] += 1;
    }

    let mut max_c = 1u32;
    for i in 1..255 {
        max_c = max_c
            .max(data.r[i])
            .max(data.g[i])
            .max(data.b[i])
            .max(data.luma[i]);
    }
    // Also consider endpoints capped reasonably
    let edge_max = data.r[0]
        .max(data.r[255])
        .max(data.g[0])
        .max(data.g[255])
        .max(data.b[0])
        .max(data.b[255]);
    if max_c < 10 {
        max_c = max_c.max(edge_max);
    }
    data.max_count = max_c.max(1);
    data
}

pub fn apply_adjustments(src: &RgbaImage, adj: &Adjustments) -> RgbaImage {
    if adj.is_identity() {
        return src.clone();
    }

    let mut work = if adj.blur > 0.05 {
        image::imageops::blur(src, adj.blur)
    } else {
        src.clone()
    };

    if adj.sharpness > 0.01 {
        work = unsharp_mask(&work, adj.sharpness);
    }

    let (min_v, max_v) = if adj.auto_levels {
        compute_auto_levels_bounds(&work)
    } else {
        (0.0_f32, 255.0_f32)
    };
    let level_span = (max_v - min_v).max(1.0);

    let exposure_mul = 2.0_f32.powf(adj.exposure);
    let contrast_factor = if adj.contrast >= 0.0 {
        1.0 + adj.contrast * 2.0
    } else {
        (1.0 + adj.contrast).max(0.05)
    };
    let sat_factor = 1.0 + adj.saturation;
    let inv_gamma = 1.0 / adj.gamma.clamp(0.1, 5.0);
    let hue_shift = adj.hue;
    let temp = adj.temperature;
    let vignette = adj.vignette;

    let (w, h) = work.dimensions();
    let cx = w as f32 * 0.5;
    let cy = h as f32 * 0.5;
    let max_dist_sq = (cx * cx + cy * cy).max(1.0);

    work.as_mut()
        .par_chunks_mut(4 * w as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let dy = y as f32 - cy;
            for x in 0..w as usize {
                let idx = x * 4;
                let mut r = row[idx] as f32;
                let mut g = row[idx + 1] as f32;
                let mut b = row[idx + 2] as f32;
                let a = row[idx + 3];

                if adj.auto_levels {
                    r = ((r - min_v) / level_span * 255.0).clamp(0.0, 255.0);
                    g = ((g - min_v) / level_span * 255.0).clamp(0.0, 255.0);
                    b = ((b - min_v) / level_span * 255.0).clamp(0.0, 255.0);
                }

                // Normalize 0..1
                r /= 255.0;
                g /= 255.0;
                b /= 255.0;

                // Exposure
                if adj.exposure.abs() > 1e-3 {
                    r *= exposure_mul;
                    g *= exposure_mul;
                    b *= exposure_mul;
                }

                // Temperature (warm / cool)
                if temp.abs() > 1e-3 {
                    r += temp * 0.14;
                    g += temp * 0.02;
                    b -= temp * 0.14;
                }

                // Gamma
                if (adj.gamma - 1.0).abs() > 1e-3 {
                    r = r.max(0.0).powf(inv_gamma);
                    g = g.max(0.0).powf(inv_gamma);
                    b = b.max(0.0).powf(inv_gamma);
                }

                // Contrast around 0.5
                if adj.contrast.abs() > 1e-3 {
                    r = (r - 0.5) * contrast_factor + 0.5;
                    g = (g - 0.5) * contrast_factor + 0.5;
                    b = (b - 0.5) * contrast_factor + 0.5;
                }

                // Saturation
                if adj.saturation.abs() > 1e-3 {
                    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    r = luma + (r - luma) * sat_factor;
                    g = luma + (g - luma) * sat_factor;
                    b = luma + (b - luma) * sat_factor;
                }

                // Hue rotation
                if hue_shift.abs() > 0.1 {
                    let (nr, ng, nb) = rotate_hue(r, g, b, hue_shift);
                    r = nr;
                    g = ng;
                    b = nb;
                }

                // Grayscale
                if adj.grayscale {
                    let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    r = luma;
                    g = luma;
                    b = luma;
                }

                // Sepia
                if adj.sepia {
                    let sr = 0.393 * r + 0.769 * g + 0.189 * b;
                    let sg = 0.349 * r + 0.686 * g + 0.168 * b;
                    let sb = 0.272 * r + 0.534 * g + 0.131 * b;
                    r = sr;
                    g = sg;
                    b = sb;
                }

                // Invert
                if adj.invert {
                    r = 1.0 - r;
                    g = 1.0 - g;
                    b = 1.0 - b;
                }

                // Vignette
                if vignette > 1e-3 {
                    let dx = x as f32 - cx;
                    let dist_norm = (dx * dx + dy * dy) / max_dist_sq;
                    let factor = (1.0 - vignette * 0.85 * dist_norm).clamp(0.0, 1.0);
                    r *= factor;
                    g *= factor;
                    b *= factor;
                }

                row[idx] = (r.clamp(0.0, 1.0) * 255.0).round() as u8;
                row[idx + 1] = (g.clamp(0.0, 1.0) * 255.0).round() as u8;
                row[idx + 2] = (b.clamp(0.0, 1.0) * 255.0).round() as u8;
                row[idx + 3] = a;
            }
        });

    work
}

fn compute_auto_levels_bounds(img: &RgbaImage) -> (f32, f32) {
    let mut hist = [0u32; 256];
    let raw = img.as_raw();
    let total = raw.len() / 4;
    let step = (total / 100_000).max(1);
    let mut sampled = 0u32;
    for i in (0..total).step_by(step) {
        let idx = i * 4;
        let luma = (0.2126 * raw[idx] as f32
            + 0.7152 * raw[idx + 1] as f32
            + 0.0722 * raw[idx + 2] as f32)
            .round()
            .clamp(0.0, 255.0) as usize;
        hist[luma] += 1;
        sampled += 1;
    }
    let clip = (sampled as f32 * 0.005) as u32;
    let mut acc = 0u32;
    let mut low = 0u8;
    for (i, &c) in hist.iter().enumerate() {
        acc += c;
        if acc >= clip {
            low = i as u8;
            break;
        }
    }
    acc = 0;
    let mut high = 255u8;
    for (i, &c) in hist.iter().enumerate().rev() {
        acc += c;
        if acc >= clip {
            high = i as u8;
            break;
        }
    }
    if high <= low {
        (0.0, 255.0)
    } else {
        (low as f32, high as f32)
    }
}

fn rotate_hue(r: f32, g: f32, b: f32, degrees: f32) -> (f32, f32, f32) {
    let rad = degrees * PI / 180.0;
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let k: f32 = 1.0 / 3.0;
    let sqrt_k = k.sqrt();

    let m00 = cos_a + (1.0 - cos_a) * k;
    let m01 = k * (1.0 - cos_a) - sqrt_k * sin_a;
    let m02 = k * (1.0 - cos_a) + sqrt_k * sin_a;
    let m10 = k * (1.0 - cos_a) + sqrt_k * sin_a;
    let m11 = cos_a + k * (1.0 - cos_a);
    let m12 = k * (1.0 - cos_a) - sqrt_k * sin_a;
    let m20 = k * (1.0 - cos_a) - sqrt_k * sin_a;
    let m21 = k * (1.0 - cos_a) + sqrt_k * sin_a;
    let m22 = cos_a + k * (1.0 - cos_a);

    (
        r * m00 + g * m01 + b * m02,
        r * m10 + g * m11 + b * m12,
        r * m20 + g * m21 + b * m22,
    )
}

fn unsharp_mask(src: &RgbaImage, amount: f32) -> RgbaImage {
    let blurred = image::imageops::blur(src, 1.2);
    let mut out = src.clone();
    let src_raw = src.as_raw();
    let blur_raw = blurred.as_raw();
    let out_raw = out.as_mut();

    out_raw
        .par_chunks_mut(4)
        .enumerate()
        .for_each(|(i, px)| {
            let idx = i * 4;
            for c in 0..3 {
                let s = src_raw[idx + c] as f32;
                let b = blur_raw[idx + c] as f32;
                let v = s + (s - b) * amount;
                px[c] = v.clamp(0.0, 255.0).round() as u8;
            }
            px[3] = src_raw[idx + 3];
        });
    out
}

pub fn apply_channel_view(src: &RgbaImage, channel: ChannelView) -> RgbaImage {
    if channel == ChannelView::Rgba {
        return src.clone();
    }
    let mut out = src.clone();
    out.as_mut().par_chunks_mut(4).for_each(|px| match channel {
        ChannelView::Rgba => {}
        ChannelView::Red => {
            px[1] = 0;
            px[2] = 0;
            px[3] = 255;
        }
        ChannelView::Green => {
            px[0] = 0;
            px[2] = 0;
            px[3] = 255;
        }
        ChannelView::Blue => {
            px[0] = 0;
            px[1] = 0;
            px[3] = 255;
        }
        ChannelView::Alpha => {
            let a = px[3];
            px[0] = a;
            px[1] = a;
            px[2] = a;
            px[3] = 255;
        }
        ChannelView::Luminance => {
            let y = (0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32)
                .round() as u8;
            px[0] = y;
            px[1] = y;
            px[2] = y;
            px[3] = 255;
        }
    });
    out
}

pub fn rotate_arbitrary(src: &RgbaImage, degrees: f32) -> RgbaImage {
    if degrees.abs() < 0.01 {
        return src.clone();
    }
    let rad = degrees * PI / 180.0;
    let cos_a = rad.cos();
    let sin_a = rad.sin();
    let (sw, sh) = src.dimensions();
    let dw = ((sw as f32 * cos_a.abs()) + (sh as f32 * sin_a.abs())).ceil() as u32;
    let dh = ((sw as f32 * sin_a.abs()) + (sh as f32 * cos_a.abs())).ceil() as u32;
    let dw = dw.max(1);
    let dh = dh.max(1);

    let scx = (sw as f32 - 1.0) * 0.5;
    let scy = (sh as f32 - 1.0) * 0.5;
    let dcx = (dw as f32 - 1.0) * 0.5;
    let dcy = (dh as f32 - 1.0) * 0.5;

    let mut dst = RgbaImage::new(dw, dh);
    let src_raw = src.as_raw();

    dst.as_mut()
        .par_chunks_mut(4 * dw as usize)
        .enumerate()
        .for_each(|(y, row)| {
            let dy = y as f32 - dcy;
            for x in 0..dw as usize {
                let dx = x as f32 - dcx;
                let sx = dx * cos_a + dy * sin_a + scx;
                let sy = -dx * sin_a + dy * cos_a + scy;
                let rgba = sample_bilinear(src_raw, sw, sh, sx, sy);
                let idx = x * 4;
                row[idx..idx + 4].copy_from_slice(&rgba);
            }
        });

    dst
}

fn sample_bilinear(raw: &[u8], w: u32, h: u32, x: f32, y: f32) -> [u8; 4] {
    if x < -0.5 || y < -0.5 || x > w as f32 - 0.5 || y > h as f32 - 0.5 {
        return [0, 0, 0, 0];
    }
    let x0 = x.floor() as i32;
    let y0 = y.floor() as i32;
    let fx = x - x0 as f32;
    let fy = y - y0 as f32;

    let get = |px: i32, py: i32| -> [f32; 4] {
        if px < 0 || py < 0 || px >= w as i32 || py >= h as i32 {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            let idx = ((py as u32 * w + px as u32) * 4) as usize;
            [
                raw[idx] as f32,
                raw[idx + 1] as f32,
                raw[idx + 2] as f32,
                raw[idx + 3] as f32,
            ]
        }
    };

    let c00 = get(x0, y0);
    let c10 = get(x0 + 1, y0);
    let c01 = get(x0, y0 + 1);
    let c11 = get(x0 + 1, y0 + 1);

    let mut out = [0u8; 4];
    for c in 0..4 {
        let top = c00[c] * (1.0 - fx) + c10[c] * fx;
        let bot = c01[c] * (1.0 - fx) + c11[c] * fx;
        out[c] = (top * (1.0 - fy) + bot * fy).clamp(0.0, 255.0).round() as u8;
    }
    out
}

pub fn render_annotations_onto_image(img: &mut RgbaImage, annotations: &[Annotation]) {
    for ann in annotations {
        if ann.points.is_empty() {
            continue;
        }
        match ann.kind {
            AnnotationKind::Pen => {
                for win in ann.points.windows(2) {
                    draw_thick_line(img, win[0], win[1], ann.stroke_width, ann.color);
                }
                if ann.points.len() == 1 {
                    draw_filled_circle(
                        img,
                        ann.points[0][0],
                        ann.points[0][1],
                        ann.stroke_width * 0.5,
                        ann.color,
                    );
                }
            }
            AnnotationKind::Line if ann.points.len() >= 2 => {
                draw_thick_line(img, ann.points[0], ann.points[1], ann.stroke_width, ann.color);
            }
            AnnotationKind::Arrow if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let p1 = ann.points[1];
                draw_thick_line(img, p0, p1, ann.stroke_width, ann.color);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let len = (dx * dx + dy * dy).sqrt();
                if len > 1.0 {
                    let head_len = (ann.stroke_width * 4.0).max(14.0).min(len * 0.5);
                    let angle = dy.atan2(dx);
                    let a1 = angle + 2.55;
                    let a2 = angle - 2.55;
                    let w1 = [p1[0] + head_len * a1.cos(), p1[1] + head_len * a1.sin()];
                    let w2 = [p1[0] + head_len * a2.cos(), p1[1] + head_len * a2.sin()];
                    draw_thick_line(img, p1, w1, ann.stroke_width, ann.color);
                    draw_thick_line(img, p1, w2, ann.stroke_width, ann.color);
                }
            }
            AnnotationKind::Rect if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let p1 = ann.points[1];
                let x0 = p0[0].min(p1[0]);
                let x1 = p0[0].max(p1[0]);
                let y0 = p0[1].min(p1[1]);
                let y1 = p0[1].max(p1[1]);
                draw_thick_line(img, [x0, y0], [x1, y0], ann.stroke_width, ann.color);
                draw_thick_line(img, [x1, y0], [x1, y1], ann.stroke_width, ann.color);
                draw_thick_line(img, [x1, y1], [x0, y1], ann.stroke_width, ann.color);
                draw_thick_line(img, [x0, y1], [x0, y0], ann.stroke_width, ann.color);
            }
            AnnotationKind::Ellipse if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let p1 = ann.points[1];
                let cx = (p0[0] + p1[0]) * 0.5;
                let cy = (p0[1] + p1[1]) * 0.5;
                let rx = ((p1[0] - p0[0]) * 0.5).abs().max(1.0);
                let ry = ((p1[1] - p0[1]) * 0.5).abs().max(1.0);
                let steps = ((rx + ry) * 0.8).clamp(32.0, 360.0) as usize;
                let mut prev = [cx + rx, cy];
                for i in 1..=steps {
                    let t = (i as f32 / steps as f32) * 2.0 * PI;
                    let cur = [cx + rx * t.cos(), cy + ry * t.sin()];
                    draw_thick_line(img, prev, cur, ann.stroke_width, ann.color);
                    prev = cur;
                }
            }
            AnnotationKind::Pixelate if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let p1 = ann.points[1];
                let (w, h) = img.dimensions();
                let x0 = (p0[0].min(p1[0]).floor() as i32).clamp(0, w as i32) as u32;
                let x1 = (p0[0].max(p1[0]).ceil() as i32).clamp(0, w as i32) as u32;
                let y0 = (p0[1].min(p1[1]).floor() as i32).clamp(0, h as i32) as u32;
                let y1 = (p0[1].max(p1[1]).ceil() as i32).clamp(0, h as i32) as u32;
                let block = (ann.stroke_width as u32 * 3).clamp(8, 48);
                let mut by = y0;
                while by < y1 {
                    let mut bx = x0;
                    let bh = (by + block).min(y1) - by;
                    while bx < x1 {
                        let bw = (bx + block).min(x1) - bx;
                        let mut sum = [0u64; 4];
                        let count = (bw * bh) as u64;
                        if count > 0 {
                            for py in by..by + bh {
                                for px in bx..bx + bw {
                                    let p = img.get_pixel(px, py).0;
                                    sum[0] += p[0] as u64;
                                    sum[1] += p[1] as u64;
                                    sum[2] += p[2] as u64;
                                    sum[3] += p[3] as u64;
                                }
                            }
                            let avg = Rgba([
                                (sum[0] / count) as u8,
                                (sum[1] / count) as u8,
                                (sum[2] / count) as u8,
                                (sum[3] / count) as u8,
                            ]);
                            for py in by..by + bh {
                                for px in bx..bx + bw {
                                    img.put_pixel(px, py, avg);
                                }
                            }
                        }
                        bx += block;
                    }
                    by += block;
                }
            }
            _ => {}
        }
    }
}

fn draw_thick_line(img: &mut RgbaImage, p0: [f32; 2], p1: [f32; 2], width: f32, color: [u8; 4]) {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let dist = (dx * dx + dy * dy).sqrt();
    let steps = (dist * 1.5).ceil().max(1.0) as usize;
    let radius = (width * 0.5).max(0.75);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = p0[0] + dx * t;
        let y = p0[1] + dy * t;
        draw_filled_circle(img, x, y, radius, color);
    }
}

fn draw_filled_circle(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let (w, h) = img.dimensions();
    let r_ceil = radius.ceil() as i32;
    let x_min = (cx.floor() as i32 - r_ceil).max(0);
    let x_max = (cx.ceil() as i32 + r_ceil).min(w as i32 - 1);
    let y_min = (cy.floor() as i32 - r_ceil).max(0);
    let y_max = (cy.ceil() as i32 + r_ceil).min(h as i32 - 1);
    let r2 = radius * radius;
    let alpha = color[3] as f32 / 255.0;

    for y in y_min..=y_max {
        let dy = y as f32 - cy;
        for x in x_min..=x_max {
            let dx = x as f32 - cx;
            if dx * dx + dy * dy <= r2 {
                let dst = img.get_pixel_mut(x as u32, y as u32);
                if alpha >= 0.99 {
                    *dst = Rgba(color);
                } else {
                    let inv = 1.0 - alpha;
                    dst[0] = (color[0] as f32 * alpha + dst[0] as f32 * inv).round() as u8;
                    dst[1] = (color[1] as f32 * alpha + dst[1] as f32 * inv).round() as u8;
                    dst[2] = (color[2] as f32 * alpha + dst[2] as f32 * inv).round() as u8;
                    dst[3] = ((alpha + (dst[3] as f32 / 255.0) * inv) * 255.0)
                        .clamp(0.0, 255.0)
                        .round() as u8;
                }
            }
        }
    }
}

pub fn save_image(img: &RgbaImage, path: &Path, settings: &ExportSettings) -> Result<(), String> {
    let mut final_img = img.clone();
    if settings.resize_enabled && settings.target_width > 0 && settings.target_height > 0 {
        final_img = image::imageops::resize(
            &final_img,
            settings.target_width,
            settings.target_height,
            settings.filter.to_filter(),
        );
    }

    match settings.format {
        ExportFormat::Jpeg => {
            let rgb = DynamicImage::ImageRgba8(final_img).to_rgb8();
            let mut file = File::create(path).map_err(|e| format!("Failed to create file: {e}"))?;
            let mut encoder = JpegEncoder::new_with_quality(&mut file, settings.jpeg_quality);
            encoder
                .encode_image(&DynamicImage::ImageRgb8(rgb))
                .map_err(|e| format!("Failed to encode JPEG: {e}"))?;
        }
        ExportFormat::Ico => {
            let (w, h) = final_img.dimensions();
            if w > 256 || h > 256 {
                let scale = 256.0 / w.max(h) as f32;
                let nw = ((w as f32 * scale).round() as u32).clamp(1, 256);
                let nh = ((h as f32 * scale).round() as u32).clamp(1, 256);
                final_img = image::imageops::resize(
                    &final_img,
                    nw,
                    nh,
                    image::imageops::FilterType::Lanczos3,
                );
            }
            final_img
                .save_with_format(path, ImageFormat::Ico)
                .map_err(|e| format!("Failed to save ICO: {e}"))?;
        }
        ExportFormat::Png => final_img
            .save_with_format(path, ImageFormat::Png)
            .map_err(|e| format!("Failed to save PNG: {e}"))?,
        ExportFormat::WebP => final_img
            .save_with_format(path, ImageFormat::WebP)
            .map_err(|e| format!("Failed to save WebP: {e}"))?,
        ExportFormat::Bmp => final_img
            .save_with_format(path, ImageFormat::Bmp)
            .map_err(|e| format!("Failed to save BMP: {e}"))?,
        ExportFormat::Tiff => final_img
            .save_with_format(path, ImageFormat::Tiff)
            .map_err(|e| format!("Failed to save TIFF: {e}"))?,
        ExportFormat::Gif => final_img
            .save_with_format(path, ImageFormat::Gif)
            .map_err(|e| format!("Failed to save GIF: {e}"))?,
        ExportFormat::Qoi => final_img
            .save_with_format(path, ImageFormat::Qoi)
            .map_err(|e| format!("Failed to save QOI: {e}"))?,
    }
    Ok(())
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.2} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn guess_export_format(path: &Path) -> ExportFormat {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("jpg") | Some("jpeg") => ExportFormat::Jpeg,
        Some("webp") => ExportFormat::WebP,
        Some("bmp") => ExportFormat::Bmp,
        Some("tif") | Some("tiff") => ExportFormat::Tiff,
        Some("gif") => ExportFormat::Gif,
        Some("qoi") => ExportFormat::Qoi,
        Some("ico") => ExportFormat::Ico,
        _ => ExportFormat::Png,
    }
}

pub fn default_save_path(orig: &Path, fmt: ExportFormat) -> PathBuf {
    let stem = orig
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("image");
    let dir = orig.parent().unwrap_or_else(|| Path::new("."));
    dir.join(format!("{stem}_edited.{}", fmt.extension()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::ResizeQuality;

    fn sample_rgba() -> RgbaImage {
        let mut img = RgbaImage::new(16, 16);
        for y in 0..16 {
            for x in 0..16 {
                img.put_pixel(x, y, Rgba([(x * 16) as u8, (y * 16) as u8, 128, 200]));
            }
        }
        img
    }

    #[test]
    fn test_adjustments_identity_and_invert() {
        let img = sample_rgba();
        let id = apply_adjustments(&img, &Adjustments::default());
        assert_eq!(id.as_raw(), img.as_raw());

        let inv_adj = Adjustments {
            invert: true,
            ..Default::default()
        };
        let inv = apply_adjustments(&img, &inv_adj);
        let p_orig = img.get_pixel(0, 0).0;
        let p_inv = inv.get_pixel(0, 0).0;
        assert_eq!(p_inv[0], 255 - p_orig[0]);
        assert_eq!(p_inv[1], 255 - p_orig[1]);
        assert_eq!(p_inv[2], 255 - p_orig[2]);
        assert_eq!(p_inv[3], p_orig[3]); // Alpha preserved
    }

    #[test]
    fn test_channel_isolation_and_histogram() {
        let img = sample_rgba();
        let hist = compute_histogram(&img);
        let total_r: u32 = hist.r.iter().sum();
        assert_eq!(total_r, 256);

        let red = apply_channel_view(&img, ChannelView::Red);
        assert_eq!(red.get_pixel(2, 3).0, [32, 0, 0, 255]);

        let alpha = apply_channel_view(&img, ChannelView::Alpha);
        assert_eq!(alpha.get_pixel(2, 3).0, [200, 200, 200, 255]);
    }

    #[test]
    fn test_rotate_and_annotations() {
        let mut img = RgbaImage::from_pixel(20, 10, Rgba([10, 20, 30, 255]));
        let rotated = rotate_arbitrary(&img, 90.0);
        assert!(rotated.width() >= 10 && rotated.height() >= 20);

        let line = Annotation {
            kind: AnnotationKind::Line,
            points: vec![[0.0, 5.0], [19.0, 5.0]],
            color: [255, 0, 0, 255],
            stroke_width: 3.0,
        };
        render_annotations_onto_image(&mut img, &[line]);
        assert_eq!(img.get_pixel(10, 5).0, [255, 0, 0, 255]);
    }

    #[test]
    fn test_save_and_load_roundtrip() {
        let img = sample_rgba();
        let tmp_dir = std::env::temp_dir().join("imagine_test_roundtrip");
        let _ = std::fs::create_dir_all(&tmp_dir);

        let png_path = tmp_dir.join("test.png");
        let settings = ExportSettings {
            format: ExportFormat::Png,
            ..Default::default()
        };
        save_image(&img, &png_path, &settings).expect("save png");
        let loaded = load_image_from_path(&png_path, true).expect("load png");
        assert_eq!(loaded.metadata.width, 16);
        assert_eq!(loaded.metadata.height, 16);

        let jpg_path = tmp_dir.join("test.jpg");
        let jpg_settings = ExportSettings {
            format: ExportFormat::Jpeg,
            jpeg_quality: 90,
            resize_enabled: true,
            target_width: 8,
            target_height: 8,
            lock_aspect: true,
            filter: ResizeQuality::Lanczos3,
        };
        save_image(&img, &jpg_path, &jpg_settings).expect("save jpg");
        let loaded_jpg = load_image_from_path(&jpg_path, true).expect("load jpg");
        assert_eq!(loaded_jpg.metadata.width, 8);
        assert_eq!(loaded_jpg.metadata.height, 8);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_helpers() {
        assert!(is_supported_image(Path::new("photo.WEBP")));
        assert!(!is_supported_image(Path::new("notes.txt")));
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2.0 KB");
    }
}
