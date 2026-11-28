use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Shape, Stroke, TextureHandle,
    Vec2,
};

use crate::app::ImagineApp;
use crate::state::{
    Annotation, AnnotationKind, BgMode, CropAspect, CropHandle, PixelSample, ToolMode,
};
use crate::ui::context_menu;

pub fn draw_canvas(app: &mut ImagineApp, ctx: &egui::Context) {
    let frame = egui::Frame::none().fill(if app.dark_theme {
        Color32::from_rgb(18, 20, 24)
    } else {
        Color32::from_rgb(225, 227, 232)
    });

    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        app.last_viewport_size = ui.available_size();
        app.last_viewport_rect = ui.available_rect_before_wrap();

        if app.doc.is_none() {
            draw_empty_state(app, ui, ctx);
            return;
        }

        let viewport_rect = app.last_viewport_rect;
        let (img_w, img_h) = app
            .doc
            .as_ref()
            .map(|d| d.base_rgba.dimensions())
            .unwrap_or((1, 1));

        if app.fit_mode {
            app.zoom = compute_fit_zoom(viewport_rect.size(), img_w, img_h);
            app.pan = Vec2::ZERO;
        }

        let display_size = Vec2::new(img_w as f32, img_h as f32) * app.zoom;
        let img_rect = Rect::from_center_size(viewport_rect.center() + app.pan, display_size);

        let response = ui.allocate_rect(viewport_rect, Sense::click_and_drag());
        let painter = ui.painter_at(viewport_rect);

        // Background behind image (single-quad checkerboard or solid fill)
        draw_image_background(
            &painter,
            img_rect.intersect(viewport_rect),
            app.bg_mode,
            app.checker_texture.as_ref(),
        );

        // Render image (or Before/After split)
        let uv_full = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0));
        if app.split_compare {
            app.ensure_original_texture(ctx);
            if let (Some(orig_tex), Some(disp_tex)) = (&app.original_texture, &app.display_texture) {
                let split_x = egui::lerp(img_rect.left()..=img_rect.right(), app.split_pos);
                let left_clip = Rect::from_min_max(img_rect.min, Pos2::new(split_x, img_rect.max.y))
                    .intersect(viewport_rect);
                let right_clip =
                    Rect::from_min_max(Pos2::new(split_x, img_rect.min.y), img_rect.max)
                        .intersect(viewport_rect);

                painter
                    .with_clip_rect(left_clip)
                    .image(orig_tex.id(), img_rect, uv_full, Color32::WHITE);
                painter
                    .with_clip_rect(right_clip)
                    .image(disp_tex.id(), img_rect, uv_full, Color32::WHITE);

                let line_top = img_rect.top().max(viewport_rect.top());
                let line_bot = img_rect.bottom().min(viewport_rect.bottom());
                painter.line_segment(
                    [Pos2::new(split_x, line_top), Pos2::new(split_x, line_bot)],
                    Stroke::new(2.0_f32, Color32::WHITE),
                );
                let handle_center = Pos2::new(split_x, (line_top + line_bot) * 0.5);
                painter.circle_filled(handle_center, 12.0, Color32::from_black_alpha(180));
                painter.circle_stroke(handle_center, 12.0, Stroke::new(1.5_f32, Color32::WHITE));
                painter.text(
                    handle_center,
                    Align2::CENTER_CENTER,
                    "<>",
                    FontId::proportional(11.0),
                    Color32::WHITE,
                );

                if img_rect.width() > 140.0 {
                    painter.text(
                        Pos2::new(
                            img_rect.left().max(viewport_rect.left()) + 8.0,
                            line_top + 8.0,
                        ),
                        Align2::LEFT_TOP,
                        "BEFORE",
                        FontId::proportional(11.0),
                        Color32::from_white_alpha(200),
                    );
                    painter.text(
                        Pos2::new(
                            img_rect.right().min(viewport_rect.right()) - 8.0,
                            line_top + 8.0,
                        ),
                        Align2::RIGHT_TOP,
                        "AFTER",
                        FontId::proportional(11.0),
                        Color32::from_white_alpha(200),
                    );
                }
            }
        } else if let Some(tex) = &app.display_texture {
            painter.image(tex.id(), img_rect, uv_full, Color32::WHITE);
        }

        // Subtle border around image
        painter.rect_stroke(
            img_rect,
            0.0,
            Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(128, 128, 128, 50)),
        );

        // Pixel grid at >= 800% zoom
        if app.show_pixel_grid && app.zoom >= 8.0 {
            draw_pixel_grid(&painter, img_rect, viewport_rect, img_w, img_h, app.zoom);
        }

        // Render vector annotations on top
        let img_to_screen = |p: [f32; 2]| -> Pos2 {
            Pos2::new(
                img_rect.min.x + p[0] * app.zoom,
                img_rect.min.y + p[1] * app.zoom,
            )
        };
        for ann in &app.annotations {
            paint_annotation(&painter, ann, &img_to_screen, app.zoom);
        }
        if let Some(ann) = &app.active_annotation {
            paint_annotation(&painter, ann, &img_to_screen, app.zoom);
        }

        // Right-click context menu on canvas (contains all tools & options)
        if response.secondary_clicked() || response.context_menu_opened() {
            app.badge_last_interact = Instant::now();
        }
        response.context_menu(|ui| {
            context_menu::draw_context_menu(app, ui, ctx);
        });

        // Interactions: Zoom, Pan, Split handle, Crop, Eyedropper, Annotate
        let space_held = ctx.input(|i| i.key_down(egui::Key::Space));
        handle_zoom_and_scroll(app, ctx, &response, viewport_rect, img_rect);

        // If user clicks or drags on the image outside the dock, focus leaves the dock
        if !app.dock_hovered && (response.clicked() || response.drag_started()) {
            app.dock_last_interact = Instant::now() - Duration::from_secs(10);
        }

        // Split compare handle drag
        let mut consumed_by_split = false;
        if app.split_compare {
            let split_x = egui::lerp(img_rect.left()..=img_rect.right(), app.split_pos);
            if let Some(pointer_pos) = ctx.pointer_latest_pos() {
                if (pointer_pos.x - split_x).abs() < 12.0
                    && img_rect.y_range().contains(pointer_pos.y)
                {
                    ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                    if response.dragged_by(egui::PointerButton::Primary) {
                        consumed_by_split = true;
                    }
                }
            }
            if app.dragging_split {
                if ctx.input(|i| i.pointer.primary_down()) {
                    if let Some(pos) = ctx.pointer_latest_pos() {
                        app.split_pos = ((pos.x - img_rect.left()) / img_rect.width().max(1.0))
                            .clamp(0.02, 0.98);
                    }
                    consumed_by_split = true;
                } else {
                    app.dragging_split = false;
                }
            } else if consumed_by_split {
                app.dragging_split = true;
            }
        }

        // Minimap check before canvas tools (only shown when zoomed in beyond window)
        let mut consumed_by_minimap = false;
        if app.show_minimap && !app.zen_mode && !app.fit_mode {
            consumed_by_minimap = draw_and_handle_minimap(
                app,
                ctx,
                &painter,
                viewport_rect,
                img_rect,
                img_w,
                img_h,
            );
        }

        if !consumed_by_split && !consumed_by_minimap {
            if space_held || response.dragged_by(egui::PointerButton::Middle) {
                if response.dragged() {
                    app.fit_mode = false;
                    app.pan += response.drag_delta();
                }
                ctx.set_cursor_icon(CursorIcon::Grabbing);
            } else {
                match app.tool {
                    ToolMode::Pan => {
                        if response.dragged_by(egui::PointerButton::Primary) {
                            app.fit_mode = false;
                            app.pan += response.drag_delta();
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        } else if response.hovered() && !app.fit_mode {
                            ctx.set_cursor_icon(CursorIcon::Grab);
                        }
                        if response.double_clicked() {
                            if app.fit_mode {
                                app.set_zoom_actual();
                            } else {
                                app.fit_to_window();
                            }
                        }
                    }
                    ToolMode::Eyedropper => {
                        handle_eyedropper(app, ctx, &painter, &response, img_rect, img_w, img_h);
                    }
                    ToolMode::Crop => {
                        handle_crop_overlay(
                            app,
                            ctx,
                            &painter,
                            viewport_rect,
                            img_rect,
                            img_w,
                            img_h,
                        );
                    }
                    ToolMode::Annotate(kind) => {
                        handle_annotation_tool(app, ctx, &response, img_rect, img_w, img_h, kind);
                    }
                }
            }
        }

        // Floating tool bar ONLY when user has explicitly activated a non-Pan tool
        if !app.zen_mode && app.tool != ToolMode::Pan && !app.show_left_tools {
            draw_active_tool_floating_bar(app, ui, ctx, viewport_rect);
        }

        // Loading indicator when decoding in background
        if let Some(lp) = &app.loading_path {
            let fname = lp
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("image");
            let pill_rect = Rect::from_min_size(
                Pos2::new(viewport_rect.center().x - 95.0, viewport_rect.top() + 12.0),
                Vec2::new(190.0, 26.0),
            );
            painter.rect_filled(pill_rect, 13.0, Color32::from_black_alpha(185));
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                format!("Loading {fname}..."),
                FontId::proportional(11.5),
                Color32::WHITE,
            );
        } else if app.zen_mode {
            let pill_rect = Rect::from_min_size(
                Pos2::new(viewport_rect.right() - 160.0, viewport_rect.top() + 12.0),
                Vec2::new(148.0, 28.0),
            );
            painter.rect_filled(pill_rect, 14.0, Color32::from_black_alpha(170));
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                "Zen Mode (Tab to exit)",
                FontId::proportional(11.5),
                Color32::WHITE,
            );
        } else if app.slideshow.active {
            let pill_rect = Rect::from_min_size(
                Pos2::new(viewport_rect.center().x - 95.0, viewport_rect.top() + 10.0),
                Vec2::new(190.0, 26.0),
            );
            painter.rect_filled(pill_rect, 13.0, Color32::from_black_alpha(170));
            painter.text(
                pill_rect.center(),
                Align2::CENTER_CENTER,
                "Slideshow Active (F5 to stop)",
                FontId::proportional(11.5),
                Color32::from_rgb(140, 230, 160),
            );
        }
    });
}

fn draw_active_tool_floating_bar(
    app: &mut ImagineApp,
    ui: &mut egui::Ui,
    ctx: &egui::Context,
    viewport_rect: Rect,
) {
    let area_pos = viewport_rect.min + Vec2::new(12.0, 12.0);
    egui::Area::new(egui::Id::new("floating_active_tool_bar"))
        .fixed_pos(area_pos)
        .show(ctx, |ui_area| {
            egui::Frame::popup(ui.style())
                .fill(Color32::from_rgba_unmultiplied(28, 30, 36, 235))
                .stroke(Stroke::new(1.0_f32, Color32::from_gray(75)))
                .rounding(8.0)
                .inner_margin(egui::Margin::symmetric(10.0, 6.0))
                .show(ui_area, |ui| {
                    ui.horizontal(|ui| {
                        match app.tool {
                            ToolMode::Crop => {
                                ui.label(RichText::new("Crop").strong().color(Color32::WHITE));
                                if let Some(mut crop) = app.crop_state {
                                    let mut changed_aspect = false;
                                    egui::ComboBox::from_id_salt("float_crop_aspect")
                                        .width(80.0)
                                        .selected_text(crop.aspect.label())
                                        .show_ui(ui, |ui| {
                                            for asp in CropAspect::ALL {
                                                if ui
                                                    .selectable_value(
                                                        &mut crop.aspect,
                                                        asp,
                                                        asp.label(),
                                                    )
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
                                                let new_h =
                                                    (crop.w / ratio).min(ih as f32 - crop.y).max(4.0);
                                                crop.h = new_h;
                                                crop.w =
                                                    (new_h * ratio).min(iw as f32 - crop.x).max(4.0);
                                            }
                                        }
                                    }
                                    app.crop_state = Some(crop);
                                    if ui.button("Apply").clicked() {
                                        app.apply_crop();
                                    }
                                    if ui.button("Cancel").clicked() {
                                        app.crop_state = None;
                                        app.tool = ToolMode::Pan;
                                    }
                                }
                            }
                            ToolMode::Eyedropper => {
                                ui.label(
                                    RichText::new("Eyedropper").strong().color(Color32::WHITE),
                                );
                                if let Some(s) = app.eyedropper_sample {
                                    ui.label(
                                        RichText::new(format!(
                                            "{} ({},{})",
                                            s.hex(),
                                            s.x,
                                            s.y
                                        ))
                                        .monospace()
                                        .color(Color32::LIGHT_GRAY),
                                    );
                                }
                                if ui.button("Done").clicked() {
                                    app.tool = ToolMode::Pan;
                                }
                            }
                            ToolMode::Annotate(kind) => {
                                let label = match kind {
                                    AnnotationKind::Pen => "Pen",
                                    AnnotationKind::Line => "Line",
                                    AnnotationKind::Arrow => "Arrow",
                                    AnnotationKind::Rect => "Rectangle",
                                    AnnotationKind::Ellipse => "Ellipse",
                                    AnnotationKind::Pixelate => "Pixelate",
                                };
                                ui.label(RichText::new(label).strong().color(Color32::WHITE));
                                if kind != AnnotationKind::Pixelate {
                                    let mut c = Color32::from_rgba_unmultiplied(
                                        app.annot_color[0],
                                        app.annot_color[1],
                                        app.annot_color[2],
                                        app.annot_color[3],
                                    );
                                    if ui.color_edit_button_srgba(&mut c).changed() {
                                        app.annot_color = [c.r(), c.g(), c.b(), c.a()];
                                    }
                                }
                                ui.add(
                                    egui::Slider::new(&mut app.annot_width, 1.0..=32.0)
                                        .suffix("px"),
                                );
                                if !app.annotations.is_empty() {
                                    if ui.button("Flatten").clicked() {
                                        app.flatten_annotations();
                                    }
                                    if ui.button("Clear").clicked() {
                                        app.clear_annotations();
                                    }
                                }
                                if ui.button("Done").clicked() {
                                    app.tool = ToolMode::Pan;
                                }
                            }
                            ToolMode::Pan => {}
                        }
                    });
                });
        });
}

fn draw_empty_state(app: &mut ImagineApp, ui: &mut egui::Ui, ctx: &egui::Context) {
    let available = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(available, Sense::click());
    resp.context_menu(|ui| {
        context_menu::draw_context_menu(app, ui, ctx);
    });

    ui.allocate_new_ui(egui::UiBuilder::new().max_rect(available), |ui| {
        ui.centered_and_justified(|ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(available.height() * 0.32);
                ui.heading(RichText::new("Imagine").size(32.0).strong());
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Fast Rust Image Viewer & Studio")
                        .size(15.0)
                        .weak(),
                );
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 250.0).max(0.0) * 0.5);
                    if ui
                        .add_sized([120.0, 34.0], egui::Button::new("Open Image"))
                        .clicked()
                    {
                        app.open_file_dialog();
                    }
                    ui.add_space(10.0);
                    if ui
                        .add_sized([120.0, 34.0], egui::Button::new("Open Folder"))
                        .clicked()
                    {
                        app.open_folder_dialog();
                    }
                });
                ui.add_space(14.0);
                ui.label(
                    RichText::new("Drag & drop an image/folder, or right-click anywhere for tools")
                        .small()
                        .weak(),
                );
            });
        });
    });
}

pub fn compute_fit_zoom(viewport_size: Vec2, img_w: u32, img_h: u32) -> f32 {
    let avail = viewport_size.max(Vec2::new(32.0, 32.0));
    let zx = avail.x / img_w.max(1) as f32;
    let zy = avail.y / img_h.max(1) as f32;
    zx.min(zy).clamp(0.02, 16.0)
}

fn draw_image_background(
    painter: &egui::Painter,
    rect: Rect,
    mode: BgMode,
    checker_tex: Option<&TextureHandle>,
) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    match mode {
        BgMode::Dark => {
            painter.rect_filled(rect, 0.0, Color32::from_rgb(20, 22, 26));
        }
        BgMode::Light => {
            painter.rect_filled(rect, 0.0, Color32::from_rgb(245, 245, 247));
        }
        BgMode::Neutral => {
            painter.rect_filled(rect, 0.0, Color32::from_rgb(128, 128, 128));
        }
        BgMode::Checkerboard => {
            if let Some(tex) = checker_tex {
                let tile_pair_px = 24.0;
                let uv = Rect::from_min_max(
                    Pos2::ZERO,
                    Pos2::new(rect.width() / tile_pair_px, rect.height() / tile_pair_px),
                );
                painter.image(tex.id(), rect, uv, Color32::WHITE);
            } else {
                painter.rect_filled(rect, 0.0, Color32::from_gray(165));
            }
        }
    }
}

fn draw_pixel_grid(
    painter: &egui::Painter,
    img_rect: Rect,
    viewport_rect: Rect,
    img_w: u32,
    img_h: u32,
    zoom: f32,
) {
    let vis = img_rect.intersect(viewport_rect);
    if vis.width() <= 0.0 || vis.height() <= 0.0 {
        return;
    }
    let stroke = Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(180, 180, 180, 75));
    let x_start = ((vis.left() - img_rect.left()) / zoom).floor().max(0.0) as u32;
    let x_end = ((vis.right() - img_rect.left()) / zoom).ceil().min(img_w as f32) as u32;
    let y_start = ((vis.top() - img_rect.top()) / zoom).floor().max(0.0) as u32;
    let y_end = ((vis.bottom() - img_rect.top()) / zoom).ceil().min(img_h as f32) as u32;

    for x in x_start..=x_end {
        let sx = img_rect.left() + x as f32 * zoom;
        painter.line_segment([Pos2::new(sx, vis.top()), Pos2::new(sx, vis.bottom())], stroke);
    }
    for y in y_start..=y_end {
        let sy = img_rect.top() + y as f32 * zoom;
        painter.line_segment([Pos2::new(vis.left(), sy), Pos2::new(vis.right(), sy)], stroke);
    }
}

fn handle_zoom_and_scroll(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    response: &egui::Response,
    viewport_rect: Rect,
    img_rect: Rect,
) {
    let pointer_in_dock = app.dock_hovered
        || ctx
            .pointer_latest_pos()
            .map(|p| app.dock_visibility > 0.05 && app.last_dock_rect.expand(8.0).contains(p))
            .unwrap_or(false);
    if !response.hovered() || pointer_in_dock {
        return;
    }

    let (scroll_y, pinch_zoom) = ctx.input(|i| (i.smooth_scroll_delta.y, i.zoom_delta()));
    let mut factor = 1.0_f32;
    if (pinch_zoom - 1.0).abs() > 0.001 {
        factor *= pinch_zoom;
    } else if scroll_y.abs() > 0.1 {
        factor *= (1.0 + scroll_y * 0.0022).clamp(0.75, 1.35);
    }

    if (factor - 1.0).abs() > 0.001 {
        let old_zoom = app.zoom;
        let new_zoom = (old_zoom * factor).clamp(0.02, 64.0);
        if (new_zoom - old_zoom).abs() > 1e-5 {
            if let Some(cursor) = ctx.pointer_latest_pos() {
                let img_pt = (cursor - img_rect.min) / old_zoom;
                let new_img_min = cursor - img_pt * new_zoom;
                let new_size = (img_rect.size() / old_zoom) * new_zoom;
                let new_center = new_img_min + new_size * 0.5;
                app.pan = new_center - viewport_rect.center();
            }
            app.zoom = new_zoom;
            app.fit_mode = false;
            app.active_zoom_until = Some(Instant::now() + Duration::from_millis(420));
            app.badge_last_interact = Instant::now();
        }
    }
}

fn handle_eyedropper(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    response: &egui::Response,
    img_rect: Rect,
    img_w: u32,
    img_h: u32,
) {
    ctx.set_cursor_icon(CursorIcon::Crosshair);
    if !response.hovered() {
        return;
    }
    let Some(pos) = ctx.pointer_latest_pos() else {
        return;
    };
    if !img_rect.contains(pos) {
        return;
    }

    let ix =
        (((pos.x - img_rect.left()) / app.zoom).floor() as i32).clamp(0, img_w as i32 - 1) as u32;
    let iy =
        (((pos.y - img_rect.top()) / app.zoom).floor() as i32).clamp(0, img_h as i32 - 1) as u32;

    if let Some(rgba) = app.sample_display_pixel(ix, iy) {
        let sample = PixelSample { x: ix, y: iy, rgba };
        app.eyedropper_sample = Some(sample);

        let badge_pos = pos + Vec2::new(16.0, 16.0);
        let badge_rect = Rect::from_min_size(badge_pos, Vec2::new(136.0, 40.0));
        painter.rect_filled(badge_rect, 6.0, Color32::from_black_alpha(205));
        painter.rect_stroke(badge_rect, 6.0, Stroke::new(1.0_f32, Color32::from_gray(90)));
        let swatch = Rect::from_min_size(badge_rect.min + Vec2::new(6.0, 6.0), Vec2::splat(28.0));
        painter.rect_filled(swatch, 4.0, sample.color32());
        painter.rect_stroke(swatch, 4.0, Stroke::new(1.0_f32, Color32::WHITE));

        painter.text(
            swatch.right_top() + Vec2::new(8.0, 0.0),
            Align2::LEFT_TOP,
            sample.hex(),
            FontId::monospace(12.0),
            Color32::WHITE,
        );
        painter.text(
            swatch.right_top() + Vec2::new(8.0, 15.0),
            Align2::LEFT_TOP,
            format!("{ix}, {iy}"),
            FontId::monospace(10.5),
            Color32::LIGHT_GRAY,
        );

        if response.clicked() {
            let hex = sample.hex();
            ctx.copy_text(hex.clone());
            app.set_status(format!("Copied pixel color {hex}"));
        }
    }
}

fn handle_crop_overlay(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    viewport_rect: Rect,
    img_rect: Rect,
    img_w: u32,
    img_h: u32,
) {
    let Some(mut crop) = app.crop_state else {
        return;
    };

    let to_screen = |ix: f32, iy: f32| -> Pos2 {
        Pos2::new(
            img_rect.left() + ix * app.zoom,
            img_rect.top() + iy * app.zoom,
        )
    };

    let crop_rect = Rect::from_min_max(
        to_screen(crop.x, crop.y),
        to_screen(crop.x + crop.w, crop.y + crop.h),
    );

    let dim = Color32::from_black_alpha(150);
    let bound = img_rect.intersect(viewport_rect);
    if crop_rect.top() > bound.top() {
        painter.rect_filled(
            Rect::from_min_max(bound.min, Pos2::new(bound.max.x, crop_rect.top())),
            0.0,
            dim,
        );
    }
    if crop_rect.bottom() < bound.bottom() {
        painter.rect_filled(
            Rect::from_min_max(Pos2::new(bound.min.x, crop_rect.bottom()), bound.max),
            0.0,
            dim,
        );
    }
    if crop_rect.left() > bound.left() {
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(bound.min.x, crop_rect.top().max(bound.top())),
                Pos2::new(crop_rect.left(), crop_rect.bottom().min(bound.bottom())),
            ),
            0.0,
            dim,
        );
    }
    if crop_rect.right() < bound.right() {
        painter.rect_filled(
            Rect::from_min_max(
                Pos2::new(crop_rect.right(), crop_rect.top().max(bound.top())),
                Pos2::new(bound.max.x, crop_rect.bottom().min(bound.bottom())),
            ),
            0.0,
            dim,
        );
    }

    let third_stroke = Stroke::new(1.0_f32, Color32::from_white_alpha(110));
    for i in 1..=2 {
        let f = i as f32 / 3.0;
        let x = egui::lerp(crop_rect.left()..=crop_rect.right(), f);
        let y = egui::lerp(crop_rect.top()..=crop_rect.bottom(), f);
        painter.line_segment(
            [Pos2::new(x, crop_rect.top()), Pos2::new(x, crop_rect.bottom())],
            third_stroke,
        );
        painter.line_segment(
            [Pos2::new(crop_rect.left(), y), Pos2::new(crop_rect.right(), y)],
            third_stroke,
        );
    }

    painter.rect_stroke(crop_rect, 0.0, Stroke::new(2.0_f32, Color32::WHITE));
    painter.text(
        crop_rect.left_top() + Vec2::new(6.0, 6.0),
        Align2::LEFT_TOP,
        format!("{} x {} px", crop.w.round() as u32, crop.h.round() as u32),
        FontId::monospace(11.5),
        Color32::WHITE,
    );

    let handles = [
        (CropHandle::TopLeft, crop_rect.left_top(), CursorIcon::ResizeNwSe),
        (
            CropHandle::Top,
            Pos2::new(crop_rect.center().x, crop_rect.top()),
            CursorIcon::ResizeVertical,
        ),
        (
            CropHandle::TopRight,
            crop_rect.right_top(),
            CursorIcon::ResizeNeSw,
        ),
        (
            CropHandle::Right,
            Pos2::new(crop_rect.right(), crop_rect.center().y),
            CursorIcon::ResizeHorizontal,
        ),
        (
            CropHandle::BottomRight,
            crop_rect.right_bottom(),
            CursorIcon::ResizeNwSe,
        ),
        (
            CropHandle::Bottom,
            Pos2::new(crop_rect.center().x, crop_rect.bottom()),
            CursorIcon::ResizeVertical,
        ),
        (
            CropHandle::BottomLeft,
            crop_rect.left_bottom(),
            CursorIcon::ResizeNeSw,
        ),
        (
            CropHandle::Left,
            Pos2::new(crop_rect.left(), crop_rect.center().y),
            CursorIcon::ResizeHorizontal,
        ),
    ];

    for (_, hpos, _) in &handles {
        let hrect = Rect::from_center_size(*hpos, Vec2::splat(10.0));
        painter.rect_filled(hrect, 2.0, Color32::WHITE);
        painter.rect_stroke(hrect, 2.0, Stroke::new(1.0_f32, Color32::BLACK));
    }

    let pointer_pos = ctx.pointer_latest_pos();
    let primary_pressed = ctx.input(|i| i.pointer.primary_pressed());
    let primary_down = ctx.input(|i| i.pointer.primary_down());

    if crop.dragging_handle.is_none() {
        if let Some(p) = pointer_pos {
            let mut hovered_handle = None;
            for (hkind, hpos, icon) in &handles {
                if p.distance(*hpos) <= 10.0 {
                    hovered_handle = Some((*hkind, *icon));
                    break;
                }
            }
            if hovered_handle.is_none() && crop_rect.contains(p) {
                hovered_handle = Some((CropHandle::Move, CursorIcon::Move));
            }

            if let Some((hkind, icon)) = hovered_handle {
                ctx.set_cursor_icon(icon);
                if primary_pressed {
                    crop.dragging_handle = Some(hkind);
                    crop.drag_start_img = [
                        (p.x - img_rect.left()) / app.zoom,
                        (p.y - img_rect.top()) / app.zoom,
                    ];
                    crop.orig_rect = [crop.x, crop.y, crop.w, crop.h];
                }
            }
        }
    } else if primary_down {
        if let (Some(hkind), Some(p)) = (crop.dragging_handle, pointer_pos) {
            let cur_ix = (p.x - img_rect.left()) / app.zoom;
            let cur_iy = (p.y - img_rect.top()) / app.zoom;
            let dx = cur_ix - crop.drag_start_img[0];
            let dy = cur_iy - crop.drag_start_img[1];
            let [ox, oy, ow, oh] = crop.orig_rect;
            let max_w = img_w as f32;
            let max_h = img_h as f32;
            let min_sz = 8.0_f32;

            match hkind {
                CropHandle::Move => {
                    crop.x = (ox + dx).clamp(0.0, (max_w - ow).max(0.0));
                    crop.y = (oy + dy).clamp(0.0, (max_h - oh).max(0.0));
                }
                CropHandle::Left => {
                    let nx = (ox + dx).clamp(0.0, ox + ow - min_sz);
                    crop.w = ow - (nx - ox);
                    crop.x = nx;
                }
                CropHandle::Right => {
                    crop.w = (ow + dx).clamp(min_sz, max_w - ox);
                }
                CropHandle::Top => {
                    let ny = (oy + dy).clamp(0.0, oy + oh - min_sz);
                    crop.h = oh - (ny - oy);
                    crop.y = ny;
                }
                CropHandle::Bottom => {
                    crop.h = (oh + dy).clamp(min_sz, max_h - oy);
                }
                CropHandle::TopLeft => {
                    let nx = (ox + dx).clamp(0.0, ox + ow - min_sz);
                    let ny = (oy + dy).clamp(0.0, oy + oh - min_sz);
                    crop.w = ow - (nx - ox);
                    crop.h = oh - (ny - oy);
                    crop.x = nx;
                    crop.y = ny;
                }
                CropHandle::TopRight => {
                    crop.w = (ow + dx).clamp(min_sz, max_w - ox);
                    let ny = (oy + dy).clamp(0.0, oy + oh - min_sz);
                    crop.h = oh - (ny - oy);
                    crop.y = ny;
                }
                CropHandle::BottomLeft => {
                    let nx = (ox + dx).clamp(0.0, ox + ow - min_sz);
                    crop.w = ow - (nx - ox);
                    crop.x = nx;
                    crop.h = (oh + dy).clamp(min_sz, max_h - oy);
                }
                CropHandle::BottomRight => {
                    crop.w = (ow + dx).clamp(min_sz, max_w - ox);
                    crop.h = (oh + dy).clamp(min_sz, max_h - oy);
                }
            }

            if hkind != CropHandle::Move {
                if let Some(ratio) = crop.aspect.ratio(img_w, img_h) {
                    let adj_h = (crop.w / ratio).clamp(min_sz, max_h - crop.y);
                    crop.h = adj_h;
                    crop.w = (adj_h * ratio).clamp(min_sz, max_w - crop.x);
                }
            }
        }
    } else {
        crop.dragging_handle = None;
    }

    app.crop_state = Some(crop);
}

fn handle_annotation_tool(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    response: &egui::Response,
    img_rect: Rect,
    img_w: u32,
    img_h: u32,
    kind: AnnotationKind,
) {
    ctx.set_cursor_icon(CursorIcon::Crosshair);

    let to_img = |p: Pos2| -> [f32; 2] {
        [
            ((p.x - img_rect.left()) / app.zoom).clamp(0.0, img_w as f32),
            ((p.y - img_rect.top()) / app.zoom).clamp(0.0, img_h as f32),
        ]
    };

    if response.drag_started_by(egui::PointerButton::Primary) {
        if let Some(p) = ctx.pointer_latest_pos() {
            if img_rect.contains(p) {
                let pt = to_img(p);
                let color = if kind == AnnotationKind::Pixelate {
                    [255, 165, 0, 200]
                } else {
                    app.annot_color
                };
                app.active_annotation = Some(Annotation {
                    kind,
                    points: if kind == AnnotationKind::Pen {
                        vec![pt]
                    } else {
                        vec![pt, pt]
                    },
                    color,
                    stroke_width: app.annot_width,
                });
            }
        }
    } else if response.dragged_by(egui::PointerButton::Primary) {
        if let (Some(ann), Some(p)) = (&mut app.active_annotation, ctx.pointer_latest_pos()) {
            let pt = to_img(p);
            if ann.kind == AnnotationKind::Pen {
                if let Some(last) = ann.points.last() {
                    let dx = pt[0] - last[0];
                    let dy = pt[1] - last[1];
                    if dx * dx + dy * dy >= 1.5 {
                        ann.points.push(pt);
                    }
                }
            } else if ann.points.len() >= 2 {
                ann.points[1] = pt;
            }
        }
    } else if response.drag_stopped_by(egui::PointerButton::Primary) {
        if let Some(ann) = app.active_annotation.take() {
            if ann.kind == AnnotationKind::Pixelate {
                app.apply_pixelate_annotation(&ann);
            } else {
                app.push_annotation(ann);
            }
        }
    }
}

fn paint_annotation(
    painter: &egui::Painter,
    ann: &Annotation,
    to_screen: &impl Fn([f32; 2]) -> Pos2,
    zoom: f32,
) {
    if ann.points.is_empty() {
        return;
    }
    let col = Color32::from_rgba_unmultiplied(
        ann.color[0],
        ann.color[1],
        ann.color[2],
        ann.color[3],
    );
    let sw = (ann.stroke_width * zoom).max(1.0);
    let stroke = Stroke::new(sw, col);

    match ann.kind {
        AnnotationKind::Pen => {
            if ann.points.len() == 1 {
                painter.circle_filled(to_screen(ann.points[0]), sw * 0.5, col);
            } else {
                let pts: Vec<Pos2> = ann.points.iter().map(|p| to_screen(*p)).collect();
                painter.add(Shape::line(pts, stroke));
            }
        }
        AnnotationKind::Line if ann.points.len() >= 2 => {
            painter.line_segment([to_screen(ann.points[0]), to_screen(ann.points[1])], stroke);
        }
        AnnotationKind::Arrow if ann.points.len() >= 2 => {
            let p0 = to_screen(ann.points[0]);
            let p1 = to_screen(ann.points[1]);
            painter.line_segment([p0, p1], stroke);
            let dir = p1 - p0;
            let len = dir.length();
            if len > 2.0 {
                let head_len = (sw * 4.0).max(12.0).min(len * 0.5);
                let angle = dir.y.atan2(dir.x);
                let a1 = angle + 2.55;
                let a2 = angle - 2.55;
                let w1 = Pos2::new(p1.x + head_len * a1.cos(), p1.y + head_len * a1.sin());
                let w2 = Pos2::new(p1.x + head_len * a2.cos(), p1.y + head_len * a2.sin());
                painter.line_segment([p1, w1], stroke);
                painter.line_segment([p1, w2], stroke);
            }
        }
        AnnotationKind::Rect if ann.points.len() >= 2 => {
            let r = Rect::from_two_pos(to_screen(ann.points[0]), to_screen(ann.points[1]));
            painter.rect_stroke(r, 0.0, stroke);
        }
        AnnotationKind::Ellipse if ann.points.len() >= 2 => {
            let r = Rect::from_two_pos(to_screen(ann.points[0]), to_screen(ann.points[1]));
            let cx = r.center().x;
            let cy = r.center().y;
            let rx = r.width() * 0.5;
            let ry = r.height() * 0.5;
            let steps = 48;
            let mut pts = Vec::with_capacity(steps + 1);
            for i in 0..=steps {
                let t = (i as f32 / steps as f32) * std::f32::consts::TAU;
                pts.push(Pos2::new(cx + rx * t.cos(), cy + ry * t.sin()));
            }
            painter.add(Shape::line(pts, stroke));
        }
        AnnotationKind::Pixelate if ann.points.len() >= 2 => {
            let r = Rect::from_two_pos(to_screen(ann.points[0]), to_screen(ann.points[1]));
            painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(255, 165, 0, 50));
            painter.rect_stroke(r, 0.0, Stroke::new(1.5_f32, Color32::from_rgb(255, 180, 40)));
        }
        _ => {}
    }
}

fn draw_and_handle_minimap(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    painter: &egui::Painter,
    viewport_rect: Rect,
    img_rect: Rect,
    img_w: u32,
    img_h: u32,
) -> bool {
    let Some(tex) = &app.display_texture else {
        return false;
    };
    let max_box = Vec2::new(140.0, 100.0);
    let scale = (max_box.x / img_w.max(1) as f32).min(max_box.y / img_h.max(1) as f32);
    let mini_size = Vec2::new(img_w as f32, img_h as f32) * scale;
    let margin = 14.0;
    let bottom_margin = 48.0;
    let mini_rect = Rect::from_min_size(
        Pos2::new(
            viewport_rect.right() - mini_size.x - margin,
            viewport_rect.bottom() - mini_size.y - bottom_margin,
        ),
        mini_size,
    );

    let bg_rect = mini_rect.expand(4.0);
    painter.rect_filled(bg_rect, 4.0, Color32::from_black_alpha(180));
    painter.rect_stroke(bg_rect, 4.0, Stroke::new(1.0_f32, Color32::from_gray(90)));
    painter.image(
        tex.id(),
        mini_rect,
        Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(1.0, 1.0)),
        Color32::WHITE,
    );

    let nx0 =
        ((viewport_rect.left() - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
    let ny0 =
        ((viewport_rect.top() - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);
    let nx1 =
        ((viewport_rect.right() - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
    let ny1 =
        ((viewport_rect.bottom() - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);

    let view_mini = Rect::from_min_max(
        Pos2::new(
            egui::lerp(mini_rect.left()..=mini_rect.right(), nx0),
            egui::lerp(mini_rect.top()..=mini_rect.bottom(), ny0),
        ),
        Pos2::new(
            egui::lerp(mini_rect.left()..=mini_rect.right(), nx1),
            egui::lerp(mini_rect.top()..=mini_rect.bottom(), ny1),
        ),
    );
    painter.rect_stroke(
        view_mini,
        0.0,
        Stroke::new(1.5_f32, Color32::from_rgb(90, 175, 255)),
    );

    let pointer = ctx.pointer_latest_pos();
    let down = ctx.input(|i| i.pointer.primary_down());
    if let Some(p) = pointer {
        if bg_rect.contains(p) && down {
            let fx = ((p.x - mini_rect.left()) / mini_rect.width().max(1.0)).clamp(0.0, 1.0);
            let fy = ((p.y - mini_rect.top()) / mini_rect.height().max(1.0)).clamp(0.0, 1.0);
            app.fit_mode = false;
            app.pan = Vec2::new(
                (0.5 - fx) * img_rect.width(),
                (0.5 - fy) * img_rect.height(),
            );
            return true;
        }
    }
    false
}
