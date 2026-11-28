# Imagine — Rust Image Viewer & Studio

A fast, full-featured cross-platform image viewer, inspector, and editor built in Rust with `eframe`/`egui` and `image`.

![Imagine Screenshot](assets/screenshot.png)

## UI & Workflow

- **Full-Window Viewer**: Images open edge-to-edge filling the full window with a modern auto-hiding macOS-style floating Dock and transient dimensions/zoom badge.
- **Gallery View**: Browse the entire folder in a customizable grid via the fixed Gallery button on the Dock (`Shift+G`).
- **Right-Click Context Menu**: All file, navigation, view, editing, annotation, Dock, and inspector tools live in the right-click menu on the canvas and Dock items.
- **On-Demand Tools**: Sidebars (`Tools` / `Inspector`) and floating tool controls stay hidden until you activate them from the right-click menu or keyboard shortcuts.

## Features

- **Broad Format Support**: PNG, JPEG, GIF (including animated playback), WebP (static & animated), TIFF, BMP, TGA, QOI, PNM, DDS, HDR, OpenEXR, ICO.
- **Navigation & Browser**:
  - Open image, open folder, drag-and-drop files/folders, CLI path argument (`imagine <path>`), recent files list.
  - Lazy-loaded background filmstrip thumbnail bar with sorting (Name, Modified Date, File Size).
  - Slideshow mode (`F5`) with configurable interval.
  - Safe Move to Trash (`Delete`/`Backspace`), Reveal in Finder, Copy Image & Path to Clipboard.
- **Viewing & Inspection**:
  - Cursor-centered smooth zoom, trackpad pinch, pan (`Space+Drag` or hand tool), Fit to Window (`F`), Actual Pixels 100% (`1`).
  - Navigator Minimap (`M`), Pixel Grid at ≥800% zoom (`G`), Zen Mode (`Tab`), Fullscreen (`F11`).
  - Channel isolation (`RGB`, `Red`, `Green`, `Blue`, `Alpha`, `Luma`).
  - Canvas background modes (`Checkerboard`, `Dark`, `Light`, `Gray`).
  - Eyedropper / Pixel Inspector (`E`) with live RGBA/Hex readout and click-to-copy.
  - Live RGB + Luminance Histogram, File Properties, and EXIF Metadata viewer (`I`).
  - Auto EXIF Orientation on load.
  - Split-screen Before/After comparison slider (`\`).
- **Editing & Markup Tools**:
  - 25-step Undo / Redo history (`Cmd/Ctrl+Z`, `Cmd/Ctrl+Shift+Z`).
  - Rotate 90° CW/CCW (`R` / `Shift+R`), Rotate 180°, arbitrary straighten angle rotation, Flip H/V (`H` / `V`).
  - Interactive Crop (`C`) with Rule-of-Thirds overlay and aspect ratio presets (`Free`, `Original`, `1:1`, `4:3`, `3:2`, `16:9`, `9:16`).
  - Image Resizing with Nearest, Bilinear, Bicubic, and Lanczos3 resampling.
  - Real-time Tone & Color adjustments: Exposure, Contrast, Saturation, Temperature, Gamma, Hue Shift, Sharpen, Blur, Vignette, Auto Levels, Grayscale, Sepia, Invert, plus one-click presets.
  - Annotation / Markup tools: Pen (`P`), Line (`L`), Arrow (`A`), Rectangle (`U`), Ellipse (`O`), Pixelate/Redact (`X`).
- **Export & Conversion**:
  - Convert and save as PNG, JPEG (with quality slider), WebP, BMP, TIFF, GIF, QOI, or ICO with optional resize on export.

## Build & Run

```bash
cargo run --release
# Or open a specific image or folder directly:
cargo run --release -- /path/to/image_or_folder
```
# imagine_image_viewer
