use std::time::{Duration, Instant};

use egui::{
    Align2, Color32, FontId, Pos2, Rect, RichText, Rounding, ScrollArea, Sense, Slider, Stroke,
    Vec2,
};

use crate::app::ImagineApp;
use crate::ui::context_menu;

pub fn draw_filmstrip(app: &mut ImagineApp, ctx: &egui::Context) {
    let vp = app.last_viewport_rect;
    if vp.width() <= 1.0 || vp.height() <= 1.0 {
        return;
    }

    // Track whether dock context menu was open last frame; reset for this frame
    let menu_was_open = app.dock_menu_open;
    app.dock_menu_open = false;
    app.dock_hovered = false;

    if ctx.input(|i| i.pointer.secondary_pressed()) {
        app.badge_last_interact = Instant::now();
    }

    // Floating Dimensions & Zoom Badge at bottom-end of window (auto-hides after 3s)
    if !app.zen_mode && !app.show_gallery {
        if let Some((w, h)) = app.doc.as_ref().map(|d| (d.metadata.width, d.metadata.height)) {
            draw_bottom_end_badge(app, ctx, vp, w, h, menu_was_open);
        }
    }

    let item_sz = app.dock_item_size.clamp(32.0, 112.0);
    let is_actively_zooming = app
        .active_zoom_until
        .map(|until| Instant::now() < until)
        .unwrap_or(false);
    let window_focused = ctx.input(|i| i.focused);

    let pointer_pos = ctx.pointer_latest_pos();
    let bottom_trigger_zone = Rect::from_min_max(
        Pos2::new(vp.left() + 40.0, vp.bottom() - 42.0),
        Pos2::new(vp.right() - 40.0, vp.bottom()),
    );
    let trigger_hovered = pointer_pos
        .map(|p| bottom_trigger_zone.contains(p))
        .unwrap_or(false);
    let over_last_dock = pointer_pos
        .map(|p| app.last_dock_rect.expand(14.0).contains(p))
        .unwrap_or(false);

    if !is_actively_zooming && (trigger_hovered || (app.dock_visibility > 0.05 && over_last_dock))
    {
        app.dock_hovered = app.dock_visibility > 0.05 && over_last_dock;
        app.dock_last_interact = Instant::now();
    }

    let enabled = !app.zen_mode && !app.show_gallery && (app.show_filmstrip || app.has_animation());
    let want_visible = enabled
        && window_focused
        && !is_actively_zooming
        && (!app.dock_auto_hide
            || app.dock_hovered
            || menu_was_open
            || trigger_hovered
            || app.dock_last_interact.elapsed() < Duration::from_secs_f32(2.6));

    // Request repaint while timer is counting down so auto-hide triggers smoothly
    if want_visible && app.dock_auto_hide && !app.dock_hovered && !menu_was_open {
        ctx.request_repaint_after(Duration::from_millis(120));
    }
    if is_actively_zooming {
        ctx.request_repaint_after(Duration::from_millis(80));
    }

    app.dock_visibility =
        ctx.animate_bool_with_time(egui::Id::new("imagine_dock_vis"), want_visible, 0.16);

    if app.dock_visibility <= 0.01 {
        app.last_dock_rect = Rect::NOTHING;
        return;
    }

    let slide_y = (1.0 - app.dock_visibility) * (item_sz + 76.0);
    let alpha_mul = app.dock_visibility.clamp(0.0, 1.0);

    let dock_bg = if app.dark_theme {
        Color32::from_rgba_unmultiplied(24, 26, 33, (220.0 * alpha_mul) as u8)
    } else {
        Color32::from_rgba_unmultiplied(246, 247, 251, (228.0 * alpha_mul) as u8)
    };
    let dock_border = if app.dark_theme {
        Color32::from_rgba_unmultiplied(255, 255, 255, (44.0 * alpha_mul) as u8)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, (42.0 * alpha_mul) as u8)
    };

    let dock_anchor = Pos2::new(vp.center().x, vp.bottom() - 14.0 + slide_y);
    let max_scroll_w = (vp.width() - 280.0).clamp(200.0, 920.0);

    let area_resp = egui::Area::new(egui::Id::new("floating_mac_dock"))
        .order(egui::Order::Foreground)
        .anchor(Align2::CENTER_BOTTOM, Vec2::new(dock_anchor.x - ctx.screen_rect().center().x, dock_anchor.y - ctx.screen_rect().bottom()))
        .show(ctx, |ui| {
            let frame = egui::Frame::none()
                .fill(dock_bg)
                .stroke(Stroke::new(1.0_f32, dock_border))
                .rounding(Rounding::same(18.0))
                .shadow(egui::epaint::Shadow {
                    offset: Vec2::new(0.0, 8.0),
                    blur: 22.0,
                    spread: 0.0,
                    color: Color32::from_black_alpha((110.0 * alpha_mul) as u8),
                })
                .inner_margin(egui::Margin::symmetric(10.0, 8.0));

            let cur_path = app.doc.as_ref().map(|d| d.metadata.file_path.clone());
            frame
                .show(ui, |ui| {
                    // Animation transport bar (when viewing animated GIF/WebP)
                    if let Some(doc) = &mut app.doc {
                        if doc.frames.len() > 1 {
                            let total = doc.frames.len();
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("Anim:").small().strong());
                                let play_lbl = if doc.anim_playing { "Pause" } else { "Play" };
                                if ui.small_button(play_lbl).clicked() {
                                    doc.anim_playing = !doc.anim_playing;
                                }
                                if ui.small_button("<|").clicked() {
                                    doc.anim_playing = false;
                                    doc.anim_frame_idx = (doc.anim_frame_idx + total - 1) % total;
                                    doc.base_rgba = doc.frames[doc.anim_frame_idx].rgba.clone();
                                    doc.fit_rgba = None;
                                    app.textures_dirty = true;
                                }
                                if ui.small_button("|>").clicked() {
                                    doc.anim_playing = false;
                                    doc.anim_frame_idx = (doc.anim_frame_idx + 1) % total;
                                    doc.base_rgba = doc.frames[doc.anim_frame_idx].rgba.clone();
                                    doc.fit_rgba = None;
                                    app.textures_dirty = true;
                                }
                                let mut frame_1 = doc.anim_frame_idx + 1;
                                if ui
                                    .add(
                                        Slider::new(&mut frame_1, 1..=total)
                                            .text(format!("/ {total}")),
                                    )
                                    .changed()
                                {
                                    doc.anim_playing = false;
                                    doc.anim_frame_idx = (frame_1 - 1).min(total - 1);
                                    doc.base_rgba = doc.frames[doc.anim_frame_idx].rgba.clone();
                                    doc.fit_rgba = None;
                                    app.textures_dirty = true;
                                }
                                ui.add(
                                    Slider::new(&mut doc.anim_speed, 0.25..=2.5)
                                        .suffix("x"),
                                );
                            });
                            if app.show_filmstrip {
                                ui.add_space(4.0);
                            }
                        }
                    }

                    if !app.show_filmstrip {
                        return;
                    }

                    let items = app.folder_items.clone();
                    let cur_idx = app.current_index;

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;

                        if items.is_empty() {
                            let empty_resp = ui.add(
                                egui::Label::new(
                                    RichText::new("No folder images — Right-click for options")
                                        .small()
                                        .weak(),
                                )
                                .sense(Sense::click()),
                            );
                            empty_resp.context_menu(|ui| {
                                context_menu::draw_item_context_menu(
                                    app,
                                    ui,
                                    ctx,
                                    cur_path.as_deref(),
                                    true,
                                );
                            });
                        } else {
                            ScrollArea::horizontal()
                                .id_salt("floating_dock_scroll")
                                .max_width(max_scroll_w)
                                .max_height(item_sz + 8.0)
                                .scroll_bar_visibility(
                                    egui::scroll_area::ScrollBarVisibility::VisibleWhenNeeded,
                                )
                                .show(ui, |ui| {
                                    // Scroll dock horizontally with mouse wheel when hovering dock
                                    if app.dock_hovered {
                                        let delta = ctx.input(|i| i.smooth_scroll_delta);
                                        let scroll_dx = if delta.x.abs() > delta.y.abs() {
                                            delta.x
                                        } else {
                                            delta.y
                                        };
                                        if scroll_dx.abs() > 0.1 {
                                            ui.scroll_with_delta(Vec2::new(scroll_dx * 1.45, 0.0));
                                        }
                                    }

                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        for (idx, item) in items.iter().enumerate() {
                                            let is_current = cur_idx == Some(idx);
                                            let tile_size = Vec2::splat(item_sz);
                                            let (rect, resp) =
                                                ui.allocate_exact_size(tile_size, Sense::click());

                                            if ui.is_rect_visible(rect) {
                                                let dock_thumb_px =
                                                    ((item_sz * ctx.pixels_per_point()).ceil() as u32)
                                                        .clamp(128, 384);
                                                app.request_thumbnail_sized(
                                                    &item.path,
                                                    dock_thumb_px,
                                                );
                                            }

                                            let tile_bg = if is_current {
                                                Color32::from_rgba_unmultiplied(
                                                    55,
                                                    95,
                                                    145,
                                                    (230.0 * alpha_mul) as u8,
                                                )
                                            } else if resp.hovered() {
                                                if app.dark_theme {
                                                    Color32::from_rgba_unmultiplied(
                                                        60,
                                                        64,
                                                        76,
                                                        (220.0 * alpha_mul) as u8,
                                                    )
                                                } else {
                                                    Color32::from_rgba_unmultiplied(
                                                        212,
                                                        218,
                                                        228,
                                                        (230.0 * alpha_mul) as u8,
                                                    )
                                                }
                                            } else if app.dark_theme {
                                                Color32::from_rgba_unmultiplied(
                                                    36,
                                                    38,
                                                    45,
                                                    (210.0 * alpha_mul) as u8,
                                                )
                                            } else {
                                                Color32::from_rgba_unmultiplied(
                                                    228,
                                                    231,
                                                    237,
                                                    (220.0 * alpha_mul) as u8,
                                                )
                                            };

                                            let draw_rect = if resp.hovered() && !is_current {
                                                rect.expand(1.5)
                                            } else {
                                                rect
                                            };

                                            ui.painter().rect_filled(draw_rect, 10.0, tile_bg);

                                            if let Some((tex, _)) = app.thumb_cache.get(&item.path) {
                                                let tsize = tex.size_vec2();
                                                let inner = draw_rect.shrink(3.5);
                                                let scale = (inner.width() / tsize.x.max(1.0))
                                                    .min(inner.height() / tsize.y.max(1.0));
                                                let img_sz = tsize * scale;
                                                let img_rect =
                                                    Rect::from_center_size(inner.center(), img_sz);
                                                ui.painter().image(
                                                    tex.id(),
                                                    img_rect,
                                                    Rect::from_min_max(
                                                        Pos2::ZERO,
                                                        Pos2::new(1.0, 1.0),
                                                    ),
                                                    Color32::from_white_alpha(
                                                        (255.0 * alpha_mul) as u8,
                                                    ),
                                                );
                                            } else {
                                                ui.painter().text(
                                                    draw_rect.center(),
                                                    Align2::CENTER_CENTER,
                                                    "...",
                                                    FontId::proportional(11.0),
                                                    Color32::GRAY,
                                                );
                                            }

                                            let is_ctx_target = resp.context_menu_opened();
                                            if is_ctx_target {
                                                let dot_col = if app.dark_theme {
                                                    Color32::from_rgba_unmultiplied(
                                                        255,
                                                        215,
                                                        90,
                                                        (250.0 * alpha_mul) as u8,
                                                    )
                                                } else {
                                                    Color32::from_rgba_unmultiplied(
                                                        25,
                                                        105,
                                                        230,
                                                        (250.0 * alpha_mul) as u8,
                                                    )
                                                };
                                                draw_dotted_rect_border(
                                                    ui.painter(),
                                                    draw_rect.expand(1.5),
                                                    dot_col,
                                                );
                                            } else if is_current {
                                                ui.painter().rect_stroke(
                                                    draw_rect,
                                                    10.0,
                                                    Stroke::new(
                                                        2.0_f32,
                                                        Color32::from_rgba_unmultiplied(
                                                            95,
                                                            178,
                                                            255,
                                                            (255.0 * alpha_mul) as u8,
                                                        ),
                                                    ),
                                                );
                                            } else if resp.hovered() {
                                                ui.painter().rect_stroke(
                                                    draw_rect,
                                                    10.0,
                                                    Stroke::new(1.5_f32, dock_border),
                                                );
                                            }

                                            if resp.clicked() {
                                                app.load_path(item.path.clone(), false);
                                                app.dock_last_interact = Instant::now();
                                            }
                                            resp.context_menu(|ui| {
                                                context_menu::draw_item_context_menu(
                                                    app,
                                                    ui,
                                                    ctx,
                                                    Some(&item.path),
                                                    true,
                                                );
                                            });
                                            resp.on_hover_text(&item.name);
                                        }
                                    });
                                });
                        }

                        // macOS Dock separator (fixed, non-scrolling)
                        let (sep_rect, sep_resp) = ui.allocate_exact_size(
                            Vec2::new(6.0, item_sz * 0.72),
                            Sense::click(),
                        );
                        ui.painter().line_segment(
                            [
                                Pos2::new(sep_rect.center().x, sep_rect.top()),
                                Pos2::new(sep_rect.center().x, sep_rect.bottom()),
                            ],
                            Stroke::new(1.0_f32, dock_border),
                        );
                        sep_resp.context_menu(|ui| {
                            context_menu::draw_item_context_menu(
                                app,
                                ui,
                                ctx,
                                cur_path.as_deref(),
                                true,
                            );
                        });

                        // Fixed Gallery View button at end of Dock (same size as dock items)
                        let (gal_rect, gal_resp) =
                            ui.allocate_exact_size(Vec2::splat(item_sz), Sense::click());
                        let gal_bg = if gal_resp.hovered() {
                            if app.dark_theme {
                                Color32::from_rgba_unmultiplied(
                                    65,
                                    72,
                                    88,
                                    (230.0 * alpha_mul) as u8,
                                )
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    205,
                                    212,
                                    226,
                                    (235.0 * alpha_mul) as u8,
                                )
                            }
                        } else if app.dark_theme {
                            Color32::from_rgba_unmultiplied(
                                42,
                                46,
                                56,
                                (215.0 * alpha_mul) as u8,
                            )
                        } else {
                            Color32::from_rgba_unmultiplied(
                                224,
                                228,
                                236,
                                (225.0 * alpha_mul) as u8,
                            )
                        };
                        ui.painter().rect_filled(gal_rect, 10.0, gal_bg);
                        ui.painter()
                            .rect_stroke(gal_rect, 10.0, Stroke::new(1.0_f32, dock_border));
                        draw_gallery_icon(
                            ui.painter(),
                            gal_rect,
                            if app.dark_theme {
                                Color32::from_rgba_unmultiplied(
                                    225,
                                    230,
                                    242,
                                    (225.0 * alpha_mul) as u8,
                                )
                            } else {
                                Color32::from_rgba_unmultiplied(
                                    35,
                                    40,
                                    52,
                                    (225.0 * alpha_mul) as u8,
                                )
                            },
                        );

                        if gal_resp.clicked() {
                            app.show_gallery = true;
                        }
                        gal_resp.context_menu(|ui| {
                            context_menu::draw_item_context_menu(
                                app,
                                ui,
                                ctx,
                                cur_path.as_deref(),
                                true,
                            );
                        });
                        gal_resp.on_hover_text("Gallery View (All Images in Folder)");
                    });
                });
        });

    let dock_rect = area_resp.response.rect;
    app.last_dock_rect = dock_rect;

    // Update dock_hovered accurately after drawing
    if let Some(p) = pointer_pos {
        if dock_rect.expand(8.0).contains(p) && !is_actively_zooming {
            app.dock_hovered = true;
            app.dock_last_interact = Instant::now();
        }
    }

    // Floating Folder Title pill at top-start of Dock
    if app.show_filmstrip {
        draw_dock_folder_title_pill(app, ctx, dock_rect, alpha_mul);
    }
}

pub fn draw_dotted_rect_border(painter: &egui::Painter, rect: Rect, color: Color32) {
    let step = 5.5_f32;
    let radius = 1.6_f32;
    let inset = 5.0_f32;

    let draw_span = |a: Pos2, b: Pos2| {
        let dist = a.distance(b);
        if dist < 1.0 {
            return;
        }
        let n = (dist / step).floor().max(1.0) as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            painter.circle_filled(a.lerp(b, t), radius, color);
        }
    };

    // Top, Bottom, Left, Right edges with corner rounding dots
    draw_span(
        Pos2::new(rect.left() + inset, rect.top()),
        Pos2::new(rect.right() - inset, rect.top()),
    );
    draw_span(
        Pos2::new(rect.left() + inset, rect.bottom()),
        Pos2::new(rect.right() - inset, rect.bottom()),
    );
    draw_span(
        Pos2::new(rect.left(), rect.top() + inset),
        Pos2::new(rect.left(), rect.bottom() - inset),
    );
    draw_span(
        Pos2::new(rect.right(), rect.top() + inset),
        Pos2::new(rect.right(), rect.bottom() - inset),
    );
}

fn draw_gallery_icon(painter: &egui::Painter, rect: Rect, color: Color32) {
    let icon_area = rect.shrink(rect.width() * 0.27);
    let gap = (icon_area.width() * 0.14).max(2.0);
    let cell_w = ((icon_area.width() - gap) * 0.5).max(3.0);
    let cell_h = ((icon_area.height() - gap) * 0.5).max(3.0);
    let r = (cell_w * 0.2).max(1.5);
    for row in 0..2 {
        for col in 0..2 {
            let x = icon_area.left() + col as f32 * (cell_w + gap);
            let y = icon_area.top() + row as f32 * (cell_h + gap);
            painter.rect_filled(
                Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell_w, cell_h)),
                r,
                color,
            );
        }
    }
}

fn draw_dock_folder_title_pill(
    app: &ImagineApp,
    ctx: &egui::Context,
    dock_rect: Rect,
    alpha_mul: f32,
) {
    let dir_label = app
        .current_dir
        .as_ref()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("Folder");

    let count_str = if app.folder_items.is_empty() {
        "0 images".to_string()
    } else if let Some(idx) = app.current_index {
        format!("{} / {}", idx + 1, app.folder_items.len())
    } else {
        format!("{} images", app.folder_items.len())
    };

    let text = format!("{dir_label}  ({count_str})");
    let (bg, border, fg) = contrast_pill_colors(app.dark_theme, alpha_mul);

    egui::Area::new(egui::Id::new("dock_folder_title_pill"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .fixed_pos(Pos2::new(dock_rect.left() + 2.0, dock_rect.top() - 28.0))
        .show(ctx, |ui| {
            egui::Frame::none()
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .rounding(Rounding::same(8.0))
                .inner_margin(egui::Margin::symmetric(8.0, 3.0))
                .show(ui, |ui| {
                    ui.label(RichText::new(text).size(11.0).color(fg));
                });
        });
}

fn draw_bottom_end_badge(
    app: &mut ImagineApp,
    ctx: &egui::Context,
    vp: Rect,
    width: u32,
    height: u32,
    menu_open: bool,
) {
    let pointer_pos = ctx.pointer_latest_pos();
    let corner_trigger = Rect::from_min_max(
        Pos2::new((vp.right() - 170.0).max(vp.left()), (vp.bottom() - 46.0).max(vp.top())),
        vp.max,
    );
    let badge_hovered = pointer_pos
        .map(|p| {
            corner_trigger.contains(p)
                || (app.badge_visibility > 0.05 && app.last_badge_rect.expand(8.0).contains(p))
        })
        .unwrap_or(false);

    if badge_hovered || menu_open {
        app.badge_last_interact = Instant::now();
    }

    let is_actively_zooming = app
        .active_zoom_until
        .map(|until| Instant::now() < until)
        .unwrap_or(false);

    let want_visible = badge_hovered
        || menu_open
        || is_actively_zooming
        || app.status_message.is_some()
        || app.badge_last_interact.elapsed() < Duration::from_secs(3);

    if want_visible && !badge_hovered && !menu_open {
        ctx.request_repaint_after(Duration::from_millis(140));
    }

    app.badge_visibility =
        ctx.animate_bool_with_time(egui::Id::new("imagine_badge_vis"), want_visible, 0.20);

    if app.badge_visibility <= 0.01 {
        app.last_badge_rect = Rect::NOTHING;
        return;
    }

    let alpha_mul = app.badge_visibility.clamp(0.0, 1.0);
    let (bg, border, fg) = contrast_pill_colors(app.dark_theme, alpha_mul);
    let dim_zoom = format!("{} × {}  •  {:.0}%", width, height, app.zoom * 100.0);

    let screen_rect = ctx.screen_rect();
    let offset = Vec2::new(
        vp.right() - screen_rect.right() - 14.0,
        vp.bottom() - screen_rect.bottom() - 14.0,
    );

    let area_resp = egui::Area::new(egui::Id::new("bottom_end_dims_zoom_badge"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .anchor(Align2::RIGHT_BOTTOM, offset)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                if let Some((msg, _)) = &app.status_message {
                    egui::Frame::none()
                        .fill(bg)
                        .stroke(Stroke::new(1.0_f32, border))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(egui::Margin::symmetric(8.0, 4.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(msg)
                                    .size(11.0)
                                    .color(Color32::from_rgba_unmultiplied(
                                        130,
                                        215,
                                        155,
                                        (220.0 * alpha_mul) as u8,
                                    )),
                            );
                        });
                }
                egui::Frame::none()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, border))
                    .rounding(Rounding::same(8.0))
                    .inner_margin(egui::Margin::symmetric(9.0, 4.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new(dim_zoom).size(11.0).monospace().color(fg));
                    });
            });
        });
    app.last_badge_rect = area_resp.response.rect;
}

fn contrast_pill_colors(dark_theme: bool, alpha_mul: f32) -> (Color32, Color32, Color32) {
    if dark_theme {
        (
            Color32::from_rgba_unmultiplied(20, 22, 28, (175.0 * alpha_mul) as u8),
            Color32::from_rgba_unmultiplied(255, 255, 255, (42.0 * alpha_mul) as u8),
            Color32::from_rgba_unmultiplied(235, 238, 245, (190.0 * alpha_mul) as u8),
        )
    } else {
        (
            Color32::from_rgba_unmultiplied(248, 249, 252, (188.0 * alpha_mul) as u8),
            Color32::from_rgba_unmultiplied(0, 0, 0, (44.0 * alpha_mul) as u8),
            Color32::from_rgba_unmultiplied(26, 30, 38, (195.0 * alpha_mul) as u8),
        )
    }
}
