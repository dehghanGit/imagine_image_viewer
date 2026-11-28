use egui::{Button, Color32, RichText, Slider};

use crate::app::ImagineApp;
use crate::state::{AnnotationKind, CropAspect, ToolMode};

pub fn draw_left_tools(app: &mut ImagineApp, ctx: &egui::Context) {
    if app.zen_mode || !app.show_left_tools {
        return;
    }

    egui::SidePanel::left("left_tools_panel")
        .resizable(false)
        .default_width(148.0)
        .min_width(140.0)
        .max_width(175.0)
        .show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("TOOLS").strong().small().weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Hide Tools Sidebar").clicked() {
                        app.show_left_tools = false;
                    }
                });
            });
            ui.separator();

            let tools: [(&str, &str, ToolMode); 9] = [
                ("Pan / Hand", "Drag to pan, scroll to zoom (Esc / Space+Drag)", ToolMode::Pan),
                (
                    "Eyedropper",
                    "Inspect pixel RGBA & Hex; click to copy (E)",
                    ToolMode::Eyedropper,
                ),
                ("Crop", "Interactive crop with aspect presets (C)", ToolMode::Crop),
                (
                    "Pen Draw",
                    "Freehand brush annotation (P)",
                    ToolMode::Annotate(AnnotationKind::Pen),
                ),
                (
                    "Line",
                    "Straight line annotation (L)",
                    ToolMode::Annotate(AnnotationKind::Line),
                ),
                (
                    "Arrow",
                    "Arrow pointer annotation (A)",
                    ToolMode::Annotate(AnnotationKind::Arrow),
                ),
                (
                    "Rectangle",
                    "Rectangle outline annotation (U)",
                    ToolMode::Annotate(AnnotationKind::Rect),
                ),
                (
                    "Ellipse",
                    "Ellipse / circle annotation (O)",
                    ToolMode::Annotate(AnnotationKind::Ellipse),
                ),
                (
                    "Pixelate",
                    "Mosaic redact sensitive region (X)",
                    ToolMode::Annotate(AnnotationKind::Pixelate),
                ),
            ];

            for (label, tip, mode) in tools {
                let selected = app.tool == mode;
                let resp = ui
                    .add_sized([ui.available_width(), 24.0], Button::new(label).selected(selected))
                    .on_hover_text(tip);
                if resp.clicked() {
                    if mode == ToolMode::Crop {
                        app.enter_crop_mode();
                    } else {
                        if app.tool == ToolMode::Crop {
                            app.crop_state = None;
                        }
                        app.tool = mode;
                    }
                }
            }

            ui.add_space(6.0);
            ui.separator();

            // Contextual Tool Options
            match app.tool {
                ToolMode::Pan => {
                    ui.label(RichText::new("Navigation").strong().small());
                    ui.label(RichText::new("• Drag: Pan\n• Wheel: Zoom\n• Double-click: Fit/100%").small().weak());
                }
                ToolMode::Eyedropper => {
                    ui.label(RichText::new("Pixel Inspector").strong().small());
                    if let Some(sample) = app.eyedropper_sample {
                        let c = sample.color32();
                        let (rect, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 24.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().rect_filled(rect, 4.0, c);
                        ui.painter().rect_stroke(
                            rect,
                            4.0,
                            egui::Stroke::new(1.0_f32, Color32::GRAY),
                        );
                        ui.label(RichText::new(format!("XY: {}, {}", sample.x, sample.y)).monospace().small());
                        ui.label(
                            RichText::new(format!(
                                "RGBA: {}, {}, {}, {}",
                                sample.rgba[0], sample.rgba[1], sample.rgba[2], sample.rgba[3]
                            ))
                            .monospace()
                            .small(),
                        );
                        let hex = sample.hex();
                        ui.label(RichText::new(format!("Hex: {hex}")).monospace().small());
                        if ui.button("Copy Hex").clicked() {
                            ctx.copy_text(hex.clone());
                            app.set_status(format!("Copied {hex}"));
                        }
                    } else {
                        ui.label(RichText::new("Hover or click image to sample pixel.").small().weak());
                    }
                }
                ToolMode::Crop => {
                    ui.label(RichText::new("Crop Options").strong().small());
                    if let Some(mut crop) = app.crop_state {
                        ui.label(RichText::new("Aspect Ratio").small().weak());
                        let mut changed_aspect = false;
                        egui::ComboBox::from_id_salt("crop_aspect_combo")
                            .width(ui.available_width())
                            .selected_text(crop.aspect.label())
                            .show_ui(ui, |ui| {
                                for asp in CropAspect::ALL {
                                    if ui
                                        .selectable_value(&mut crop.aspect, asp, asp.label())
                                        .changed()
                                    {
                                        changed_aspect = true;
                                    }
                                }
                            });
                        if changed_aspect {
                            if let Some(doc) = &app.doc {
                                let (iw, ih) = doc.base_rgba.dimensions();
                                if let Some(ratio) = crop.aspect.ratio(iw, ih) {
                                    let new_h = (crop.w / ratio).min(ih as f32 - crop.y).max(4.0);
                                    crop.h = new_h;
                                    crop.w = (new_h * ratio).min(iw as f32 - crop.x).max(4.0);
                                }
                            }
                        }
                        ui.label(
                            RichText::new(format!(
                                "Size: {} x {} px",
                                crop.w.round() as u32,
                                crop.h.round() as u32
                            ))
                            .monospace()
                            .small(),
                        );
                        app.crop_state = Some(crop);

                        ui.add_space(4.0);
                        if ui
                            .add_sized([ui.available_width(), 26.0], Button::new("Apply Crop (Enter)"))
                            .clicked()
                        {
                            app.apply_crop();
                        }
                        if ui
                            .add_sized([ui.available_width(), 24.0], Button::new("Cancel (Esc)"))
                            .clicked()
                        {
                            app.crop_state = None;
                            app.tool = ToolMode::Pan;
                        }
                    }
                }
                ToolMode::Annotate(kind) => {
                    let title = if kind == AnnotationKind::Pixelate {
                        "Redact Options"
                    } else {
                        "Stroke Options"
                    };
                    ui.label(RichText::new(title).strong().small());

                    if kind != AnnotationKind::Pixelate {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Color:").small());
                            let mut c = Color32::from_rgba_unmultiplied(
                                app.annot_color[0],
                                app.annot_color[1],
                                app.annot_color[2],
                                app.annot_color[3],
                            );
                            if ui.color_edit_button_srgba(&mut c).changed() {
                                app.annot_color = [c.r(), c.g(), c.b(), c.a()];
                            }
                        });
                        // Quick preset swatches
                        ui.horizontal(|ui| {
                            let presets = [
                                [255, 65, 65, 255],
                                [255, 200, 40, 255],
                                [60, 210, 110, 255],
                                [65, 165, 255, 255],
                                [255, 255, 255, 255],
                                [20, 20, 20, 255],
                            ];
                            for p in presets {
                                let col = Color32::from_rgba_unmultiplied(p[0], p[1], p[2], p[3]);
                                let (rect, resp) = ui.allocate_exact_size(
                                    egui::vec2(16.0, 16.0),
                                    egui::Sense::click(),
                                );
                                ui.painter().rect_filled(rect, 3.0, col);
                                if app.annot_color == p {
                                    ui.painter().rect_stroke(
                                        rect,
                                        3.0,
                                        egui::Stroke::new(1.5_f32, Color32::WHITE),
                                    );
                                }
                                if resp.clicked() {
                                    app.annot_color = p;
                                }
                            }
                        });
                    }

                    let width_label = if kind == AnnotationKind::Pixelate {
                        "Block:"
                    } else {
                        "Width:"
                    };
                    ui.label(RichText::new(width_label).small());
                    ui.add(Slider::new(&mut app.annot_width, 1.0..=32.0).suffix(" px"));

                    if !app.annotations.is_empty() {
                        ui.add_space(4.0);
                        if ui
                            .add_sized([ui.available_width(), 24.0], Button::new("Flatten to Image"))
                            .clicked()
                        {
                            app.flatten_annotations();
                        }
                        if ui
                            .add_sized([ui.available_width(), 24.0], Button::new("Clear Markup"))
                            .clicked()
                        {
                            app.clear_annotations();
                        }
                    }
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.add_space(4.0);
                ui.checkbox(&mut app.show_minimap, "Minimap (M)");
                ui.checkbox(&mut app.show_pixel_grid, "Pixel Grid (G)");
                ui.separator();
            });
        });
}
