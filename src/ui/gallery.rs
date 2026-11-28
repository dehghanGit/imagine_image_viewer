use egui::{
    Align2, Color32, ComboBox, FontId, Pos2, Rect, RichText, ScrollArea, Sense, Slider, Stroke,
    Vec2,
};

use crate::app::ImagineApp;
use crate::state::SortOrder;
use crate::ui::{context_menu, filmstrip};

pub fn draw_gallery(app: &mut ImagineApp, ctx: &egui::Context) {
    let frame = egui::Frame::none()
        .fill(if app.dark_theme {
            Color32::from_rgb(18, 20, 24)
        } else {
            Color32::from_rgb(232, 234, 238)
        })
        .inner_margin(egui::Margin::same(14.0));

    egui::CentralPanel::default().frame(frame).show(ctx, |ui| {
        // Header Bar
        ui.horizontal_wrapped(|ui| {
            if ui.button("<- Back to Viewer (Esc)").clicked() {
                app.show_gallery = false;
            }
            ui.separator();

            let dir_name = app
                .current_dir
                .as_ref()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Gallery");
            ui.label(
                RichText::new(format!("{dir_name}  ({} images)", app.folder_items.len()))
                    .strong()
                    .size(15.0),
            );

            ui.separator();
            ui.label(RichText::new("Search:").small().weak());
            ui.add(
                egui::TextEdit::singleline(&mut app.gallery_filter)
                    .desired_width(150.0)
                    .hint_text("Filter filename..."),
            );
            if !app.gallery_filter.is_empty() && ui.small_button("×").clicked() {
                app.gallery_filter.clear();
            }

            ui.separator();
            let prev_sort = app.sort_order;
            ComboBox::from_id_salt("gallery_sort_combo")
                .width(120.0)
                .selected_text(app.sort_order.label())
                .show_ui(ui, |ui| {
                    for s in SortOrder::ALL {
                        ui.selectable_value(&mut app.sort_order, s, s.label());
                    }
                });
            if app.sort_order != prev_sort {
                app.resort_folder();
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        Slider::new(&mut app.gallery_item_size, 80.0..=320.0)
                            .text("Size")
                            .suffix("px")
                            .max_decimals(0),
                    )
                    .changed()
                {
                    app.save_settings();
                }
            });
        });

        ui.add_space(6.0);
        ui.separator();
        ui.add_space(6.0);

        if app.folder_items.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("No images in this folder.").weak());
                    ui.add_space(8.0);
                    if ui.button("Open Folder...").clicked() {
                        app.open_folder_dialog();
                    }
                });
            });
            return;
        }

        let needle = app.gallery_filter.trim().to_lowercase();
        let filtered: Vec<_> = app
            .folder_items
            .iter()
            .filter(|it| needle.is_empty() || it.name.to_lowercase().contains(&needle))
            .cloned()
            .collect();

        if filtered.is_empty() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("No matching images.").weak());
            });
            return;
        }

        // Allow trackpad pinch or Cmd/Ctrl+scroll to zoom gallery thumbnail size smoothly
        let (pinch, scroll_y, cmd_or_ctrl) = ctx.input(|i| {
            (
                i.zoom_delta(),
                i.smooth_scroll_delta.y,
                i.modifiers.command || i.modifiers.ctrl,
            )
        });
        let mut size_changed = false;
        if (pinch - 1.0).abs() > 0.002 {
            app.gallery_item_size = (app.gallery_item_size * pinch).clamp(80.0, 320.0);
            size_changed = true;
        } else if cmd_or_ctrl && scroll_y.abs() > 0.2 {
            app.gallery_item_size =
                (app.gallery_item_size + scroll_y * 0.35).clamp(80.0, 320.0);
            size_changed = true;
        }
        if size_changed {
            app.save_settings();
        }

        let tile_w = app.gallery_item_size.clamp(80.0, 320.0);
        let desired_thumb_px =
            ((tile_w * ctx.pixels_per_point()).ceil() as u32).clamp(160, 640);
        let caption_h = 22.0;
        let spacing = 12.0;
        let avail_w = ui.available_width().max(tile_w);
        let cols = ((avail_w + spacing) / (tile_w + spacing)).floor().max(1.0) as usize;

        let active_path = app.doc.as_ref().map(|d| d.metadata.file_path.clone());

        ScrollArea::vertical()
            .id_salt("gallery_grid_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for row in filtered.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = spacing;
                        for item in row {
                            let is_active = active_path.as_ref() == Some(&item.path);
                            let card_size = Vec2::new(tile_w, tile_w + caption_h);
                            let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click());

                            if ui.is_rect_visible(rect) {
                                app.request_thumbnail_sized(&item.path, desired_thumb_px);
                            }

                            let card_bg = if is_active {
                                if app.dark_theme {
                                    Color32::from_rgb(38, 62, 96)
                                } else {
                                    Color32::from_rgb(205, 224, 248)
                                }
                            } else if resp.hovered() {
                                if app.dark_theme {
                                    Color32::from_rgb(38, 41, 49)
                                } else {
                                    Color32::from_rgb(218, 222, 229)
                                }
                            } else if app.dark_theme {
                                Color32::from_rgb(28, 30, 36)
                            } else {
                                Color32::from_rgb(244, 245, 248)
                            };

                            ui.painter().rect_filled(rect, 10.0, card_bg);

                            let border_col = if is_active {
                                Color32::from_rgb(90, 175, 255)
                            } else if resp.hovered() {
                                if app.dark_theme {
                                    Color32::from_gray(110)
                                } else {
                                    Color32::from_gray(140)
                                }
                            } else if app.dark_theme {
                                Color32::from_gray(52)
                            } else {
                                Color32::from_gray(195)
                            };
                            if resp.context_menu_opened() {
                                let dot_col = if app.dark_theme {
                                    Color32::from_rgb(255, 215, 90)
                                } else {
                                    Color32::from_rgb(25, 105, 230)
                                };
                                filmstrip::draw_dotted_rect_border(
                                    ui.painter(),
                                    rect.expand(1.5),
                                    dot_col,
                                );
                            } else {
                                ui.painter().rect_stroke(
                                    rect,
                                    10.0,
                                    Stroke::new(
                                        if is_active { 2.0_f32 } else { 1.0_f32 },
                                        border_col,
                                    ),
                                );
                            }

                            let thumb_area = Rect::from_min_size(
                                rect.min + Vec2::splat(6.0),
                                Vec2::splat((tile_w - 12.0).max(20.0)),
                            );
                            if let Some((tex, _)) = app.thumb_cache.get(&item.path) {
                                let tsize = tex.size_vec2();
                                let scale = (thumb_area.width() / tsize.x.max(1.0))
                                    .min(thumb_area.height() / tsize.y.max(1.0));
                                let draw_sz = tsize * scale;
                                let draw_rect =
                                    Rect::from_center_size(thumb_area.center(), draw_sz);
                                ui.painter().image(
                                    tex.id(),
                                    draw_rect,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().text(
                                    thumb_area.center(),
                                    Align2::CENTER_CENTER,
                                    "...",
                                    FontId::proportional(13.0),
                                    Color32::GRAY,
                                );
                            }

                            let text_col = if app.dark_theme {
                                Color32::from_gray(225)
                            } else {
                                Color32::from_gray(35)
                            };
                            let label_rect = Rect::from_min_max(
                                Pos2::new(rect.left() + 6.0, rect.bottom() - caption_h),
                                Pos2::new(rect.right() - 6.0, rect.bottom() - 2.0),
                            );
                            let clipped = ui.painter().with_clip_rect(label_rect);
                            clipped.text(
                                label_rect.center(),
                                Align2::CENTER_CENTER,
                                &item.name,
                                FontId::proportional(11.5),
                                text_col,
                            );

                            if resp.clicked() {
                                app.load_path(item.path.clone(), false);
                                app.show_gallery = false;
                            }
                            resp.context_menu(|ui| {
                                context_menu::draw_item_context_menu(
                                    app,
                                    ui,
                                    ctx,
                                    Some(&item.path),
                                    false,
                                );
                            });
                            resp.on_hover_text(&item.name);
                        }
                    });
                    ui.add_space(spacing);
                }
            });
    });
}
