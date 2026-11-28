use egui::{
    epaint::{PathShape, Shape},
    Button, Color32, ComboBox, Grid, Pos2, RichText, ScrollArea, Slider, Stroke, Ui,
};

use crate::app::ImagineApp;
use crate::image_ops::format_bytes;
use crate::state::{Adjustments, ExportFormat, HistogramData, InspectorTab, ResizeQuality};

pub fn draw_right_panel(app: &mut ImagineApp, ctx: &egui::Context) {
    if app.zen_mode || !app.show_right_panel {
        return;
    }

    egui::SidePanel::right("right_inspector_panel")
        .resizable(true)
        .default_width(290.0)
        .min_width(250.0)
        .max_width(420.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.selectable_value(&mut app.inspector_tab, InspectorTab::Info, "Info");
                ui.selectable_value(&mut app.inspector_tab, InspectorTab::Adjust, "Adjust");
                ui.selectable_value(&mut app.inspector_tab, InspectorTab::Filters, "Filters");
                ui.selectable_value(&mut app.inspector_tab, InspectorTab::Export, "Export");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Close Inspector (I)").clicked() {
                        app.show_right_panel = false;
                    }
                });
            });
            ui.separator();

            if app.doc.is_none() {
                ui.centered_and_justified(|ui| {
                    ui.label(RichText::new("Open an image to inspect or edit.").weak());
                });
                return;
            }

            ScrollArea::vertical().show(ui, |ui| match app.inspector_tab {
                InspectorTab::Info => draw_info_tab(app, ui),
                InspectorTab::Adjust => draw_adjust_tab(app, ui),
                InspectorTab::Filters => draw_filters_tab(app, ui),
                InspectorTab::Export => draw_export_tab(app, ui),
            });
        });
}

fn draw_info_tab(app: &ImagineApp, ui: &mut Ui) {
    ui.label(RichText::new("Histogram").strong());
    if let Some(hist) = &app.histogram {
        draw_histogram_widget(ui, hist);
    } else {
        ui.label(RichText::new("Computing histogram...").small().weak());
    }
    ui.add_space(8.0);

    let Some(doc) = &app.doc else { return };
    let meta = &doc.metadata;

    ui.label(RichText::new("File Properties").strong());
    ui.separator();

    let (w, h) = doc.base_rgba.dimensions();
    let mp = (w as f64 * h as f64) / 1_000_000.0;
    let gcd_val = gcd(w, h).max(1);
    let ratio_str = format!("{}:{}", w / gcd_val, h / gcd_val);

    Grid::new("file_props_grid")
        .num_columns(2)
        .spacing([10.0, 4.0])
        .striped(true)
        .show(ui, |ui| {
            ui.label(RichText::new("Name").weak());
            ui.label(&meta.file_name);
            ui.end_row();

            ui.label(RichText::new("Format").weak());
            ui.label(&meta.format_name);
            ui.end_row();

            ui.label(RichText::new("Dimensions").weak());
            ui.label(format!("{w} x {h} px ({mp:.2} MP)"));
            ui.end_row();

            ui.label(RichText::new("Aspect").weak());
            ui.label(format!("{ratio_str} ({:.2})", w as f32 / h.max(1) as f32));
            ui.end_row();

            ui.label(RichText::new("Color").weak());
            ui.label(&meta.color_type);
            ui.end_row();

            ui.label(RichText::new("File Size").weak());
            ui.label(format_bytes(meta.file_size_bytes));
            ui.end_row();

            ui.label(RichText::new("Modified").weak());
            ui.label(&meta.modified_str);
            ui.end_row();

            if meta.frame_count > 1 {
                ui.label(RichText::new("Frames").weak());
                ui.label(format!("{} frames", meta.frame_count));
                ui.end_row();
            }
        });

    ui.add_space(10.0);
    ui.label(RichText::new("EXIF Metadata").strong());
    ui.separator();

    if meta.exif_entries.is_empty() {
        ui.label(RichText::new("No EXIF metadata embedded.").small().weak());
    } else {
        Grid::new("exif_grid")
            .num_columns(2)
            .spacing([10.0, 4.0])
            .striped(true)
            .show(ui, |ui| {
                for entry in &meta.exif_entries {
                    ui.label(RichText::new(&entry.tag).small().weak());
                    ui.label(RichText::new(&entry.value).small());
                    ui.end_row();
                }
            });
    }
}

fn draw_histogram_widget(ui: &mut Ui, hist: &HistogramData) {
    let height = 96.0;
    let width = ui.available_width().max(120.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 4.0, Color32::from_rgb(20, 22, 28));
    painter.rect_stroke(rect, 4.0, Stroke::new(1.0_f32, Color32::from_gray(55)));

    let max_c = hist.max_count.max(1) as f32;

    let draw_channel = |bins: &[u32; 256], fill: Color32, stroke_col: Color32| {
        let mut pts = Vec::with_capacity(258);
        pts.push(Pos2::new(rect.left(), rect.bottom()));
        for (i, &v) in bins.iter().enumerate() {
            let x = rect.left() + (i as f32 / 255.0) * rect.width();
            let norm = (v as f32 / max_c).clamp(0.0, 1.0).sqrt();
            let y = rect.bottom() - norm * (rect.height() - 6.0);
            pts.push(Pos2::new(x, y));
        }
        pts.push(Pos2::new(rect.right(), rect.bottom()));

        painter.add(Shape::Path(PathShape::convex_polygon(
            pts.clone(),
            fill,
            Stroke::NONE,
        )));
        // Top curve stroke
        painter.add(Shape::line(
            pts[1..pts.len() - 1].to_vec(),
            Stroke::new(1.0_f32, stroke_col),
        ));
    };

    draw_channel(
        &hist.r,
        Color32::from_rgba_unmultiplied(230, 65, 65, 55),
        Color32::from_rgba_unmultiplied(245, 90, 90, 180),
    );
    draw_channel(
        &hist.g,
        Color32::from_rgba_unmultiplied(65, 215, 95, 55),
        Color32::from_rgba_unmultiplied(80, 235, 110, 180),
    );
    draw_channel(
        &hist.b,
        Color32::from_rgba_unmultiplied(70, 140, 250, 55),
        Color32::from_rgba_unmultiplied(95, 165, 255, 180),
    );
    draw_channel(
        &hist.luma,
        Color32::from_rgba_unmultiplied(230, 230, 230, 25),
        Color32::from_rgba_unmultiplied(240, 240, 240, 140),
    );
}

fn adj_slider(
    ui: &mut Ui,
    label: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    def: f32,
    changed: &mut bool,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).small());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if (*val - def).abs() > 1e-3 && ui.small_button("Reset").clicked() {
                *val = def;
                *changed = true;
            }
        });
    });
    if ui.add(Slider::new(val, range)).changed() {
        *changed = true;
    }
}

fn draw_adjust_tab(app: &mut ImagineApp, ui: &mut Ui) {
    ui.label(RichText::new("Tone & Color (Real-Time)").strong());
    ui.separator();

    let mut changed = false;

    adj_slider(ui, "Exposure", &mut app.adjustments.exposure, -2.0..=2.0, 0.0, &mut changed);
    adj_slider(ui, "Contrast", &mut app.adjustments.contrast, -1.0..=1.0, 0.0, &mut changed);
    adj_slider(ui, "Saturation", &mut app.adjustments.saturation, -1.0..=1.0, 0.0, &mut changed);
    adj_slider(ui, "Temperature", &mut app.adjustments.temperature, -1.0..=1.0, 0.0, &mut changed);
    adj_slider(ui, "Gamma", &mut app.adjustments.gamma, 0.25..=3.0, 1.0, &mut changed);
    adj_slider(ui, "Hue Shift", &mut app.adjustments.hue, -180.0..=180.0, 0.0, &mut changed);

    ui.add_space(6.0);
    ui.label(RichText::new("Detail & Optics").strong());
    ui.separator();
    adj_slider(ui, "Sharpen", &mut app.adjustments.sharpness, 0.0..=2.0, 0.0, &mut changed);
    adj_slider(ui, "Blur", &mut app.adjustments.blur, 0.0..=8.0, 0.0, &mut changed);
    adj_slider(ui, "Vignette", &mut app.adjustments.vignette, 0.0..=1.0, 0.0, &mut changed);

    if changed {
        app.mark_adjustments_dirty();
    }

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let is_id = app.adjustments.is_identity();
        if ui
            .add_enabled(!is_id, Button::new("Reset All"))
            .clicked()
        {
            app.reset_adjustments();
        }
        if ui
            .add_enabled(!is_id, Button::new("Commit to Pixels"))
            .on_hover_text("Bake adjustments permanently into the image (undoable)")
            .clicked()
        {
            app.commit_adjustments_to_base();
        }
    });

    ui.add_space(10.0);
    ui.label(RichText::new("Straighten / Free Rotate").strong());
    ui.separator();
    ui.add(Slider::new(&mut app.free_rotate_deg, -45.0..=45.0).suffix("°"));
    ui.horizontal(|ui| {
        if ui
            .add_enabled(app.free_rotate_deg.abs() > 0.05, Button::new("Apply Angle"))
            .clicked()
        {
            app.apply_free_rotation();
        }
        if ui
            .add_enabled(app.free_rotate_deg.abs() > 0.05, Button::new("Reset Angle"))
            .clicked()
        {
            app.free_rotate_deg = 0.0;
        }
    });
}

fn draw_filters_tab(app: &mut ImagineApp, ui: &mut Ui) {
    ui.label(RichText::new("Color Modes").strong());
    ui.separator();

    let mut changed = false;
    changed |= ui.checkbox(&mut app.adjustments.auto_levels, "Auto Levels (Histogram Stretch)").changed();
    changed |= ui.checkbox(&mut app.adjustments.grayscale, "Grayscale").changed();
    changed |= ui.checkbox(&mut app.adjustments.sepia, "Sepia Tone").changed();
    changed |= ui.checkbox(&mut app.adjustments.invert, "Invert Colors").changed();

    if changed {
        app.mark_adjustments_dirty();
    }

    ui.add_space(10.0);
    ui.label(RichText::new("One-Click Presets").strong());
    ui.separator();

    let presets: [(&str, Adjustments); 6] = [
        ("Reset / Original", Adjustments::default()),
        (
            "Vivid Pop",
            Adjustments {
                contrast: 0.18,
                saturation: 0.35,
                sharpness: 0.35,
                ..Default::default()
            },
        ),
        (
            "Warm Film",
            Adjustments {
                exposure: 0.08,
                contrast: 0.12,
                temperature: 0.35,
                saturation: -0.08,
                vignette: 0.32,
                ..Default::default()
            },
        ),
        (
            "Cool Crisp",
            Adjustments {
                contrast: 0.14,
                temperature: -0.35,
                sharpness: 0.4,
                ..Default::default()
            },
        ),
        (
            "Noir B&W",
            Adjustments {
                grayscale: true,
                contrast: 0.38,
                vignette: 0.4,
                ..Default::default()
            },
        ),
        (
            "Vintage Sepia",
            Adjustments {
                sepia: true,
                contrast: 0.1,
                vignette: 0.45,
                ..Default::default()
            },
        ),
    ];

    for (name, preset) in presets {
        if ui
            .add_sized([ui.available_width(), 26.0], Button::new(name))
            .clicked()
        {
            app.adjustments = preset;
            app.mark_adjustments_dirty();
        }
    }
}

fn draw_export_tab(app: &mut ImagineApp, ui: &mut Ui) {
    ui.label(RichText::new("Export / Convert Image").strong());
    ui.separator();

    ComboBox::from_label("Format")
        .selected_text(app.export_settings.format.label())
        .show_ui(ui, |ui| {
            for fmt in ExportFormat::ALL {
                ui.selectable_value(&mut app.export_settings.format, fmt, fmt.label());
            }
        });

    if app.export_settings.format == ExportFormat::Jpeg {
        ui.add(
            Slider::new(&mut app.export_settings.jpeg_quality, 10..=100)
                .text("JPEG Quality"),
        );
    }

    ui.add_space(8.0);
    ui.checkbox(&mut app.export_settings.resize_enabled, "Resize on Export");

    if app.export_settings.resize_enabled {
        let (orig_w, orig_h) = app
            .doc
            .as_ref()
            .map(|d| d.base_rgba.dimensions())
            .unwrap_or((1920, 1080));
        let aspect = orig_w.max(1) as f32 / orig_h.max(1) as f32;

        ui.checkbox(&mut app.export_settings.lock_aspect, "Lock Aspect Ratio");
        ui.horizontal(|ui| {
            ui.label("W:");
            let mut w = app.export_settings.target_width;
            if ui.add(egui::DragValue::new(&mut w).range(1..=16384)).changed() {
                app.export_settings.target_width = w;
                if app.export_settings.lock_aspect {
                    app.export_settings.target_height = ((w as f32 / aspect).round() as u32).max(1);
                }
            }
            ui.label("H:");
            let mut h = app.export_settings.target_height;
            if ui.add(egui::DragValue::new(&mut h).range(1..=16384)).changed() {
                app.export_settings.target_height = h;
                if app.export_settings.lock_aspect {
                    app.export_settings.target_width = ((h as f32 * aspect).round() as u32).max(1);
                }
            }
        });

        ComboBox::from_label("Filter")
            .selected_text(app.export_settings.filter.label())
            .show_ui(ui, |ui| {
                for f in ResizeQuality::ALL {
                    ui.selectable_value(&mut app.export_settings.filter, f, f.label());
                }
            });
    }

    ui.add_space(12.0);
    if ui
        .add_sized([ui.available_width(), 30.0], Button::new("Export Image As..."))
        .clicked()
    {
        app.export_save_as_dialog();
    }
    ui.add_space(4.0);
    ui.label(
        RichText::new("Exports include all active adjustments and annotations.")
            .small()
            .weak(),
    );
}

fn gcd(mut a: u32, mut b: u32) -> u32 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}
