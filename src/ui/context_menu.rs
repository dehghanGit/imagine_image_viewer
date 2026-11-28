use std::path::Path;

use egui::{Button, RichText, Slider, Ui, ViewportCommand};

use crate::app::ImagineApp;
use crate::state::{AnnotationKind, BgMode, ChannelView, InspectorTab, SortOrder, ToolMode};

pub fn draw_context_menu(app: &mut ImagineApp, ui: &mut Ui, ctx: &egui::Context) {
    ui.set_min_width(210.0);

    if let Some(doc) = &app.doc {
        let dirty_mark =
            if doc.dirty || !app.adjustments.is_identity() || !app.annotations.is_empty() {
                " *"
            } else {
                ""
            };
        ui.label(
            RichText::new(format!(
                "{}{} ({}x{})",
                doc.metadata.file_name, dirty_mark, doc.metadata.width, doc.metadata.height
            ))
            .small()
            .strong(),
        );
        ui.separator();
    }

    if ui.button("Open Image... (Cmd/Ctrl+O)").clicked() {
        app.open_file_dialog();
        ui.close_menu();
    }
    if ui.button("Open Folder...").clicked() {
        app.open_folder_dialog();
        ui.close_menu();
    }
    ui.menu_button("Recent Files", |ui| {
        if app.recent_files.is_empty() {
            ui.label("No recent files");
        } else {
            let recent = app.recent_files.clone();
            for path in recent {
                let label = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("File")
                    .to_string();
                if ui
                    .button(label)
                    .on_hover_text(path.display().to_string())
                    .clicked()
                {
                    app.load_path(path, true);
                    ui.close_menu();
                }
            }
        }
    });

    let has_doc = app.doc.is_some();
    let can_nav = app.folder_items.len() > 1;

    if can_nav {
        ui.separator();
        if ui.button("Next Image (Right)").clicked() {
            app.next_image();
            ui.close_menu();
        }
        if ui.button("Previous Image (Left)").clicked() {
            app.prev_image();
            ui.close_menu();
        }
        let slide_lbl = if app.slideshow.active {
            "Stop Slideshow (F5)"
        } else {
            "Start Slideshow (F5)"
        };
        if ui.button(slide_lbl).clicked() {
            app.toggle_slideshow();
            ui.close_menu();
        }
        if ui.button("Gallery View (Shift+G)").clicked() {
            app.show_gallery = !app.show_gallery;
            ui.close_menu();
        }
    }

    ui.separator();

    ui.menu_button("View", |ui| {
        if ui
            .add_enabled(has_doc, Button::new("Fit to Window (F / 0)"))
            .clicked()
        {
            app.fit_to_window();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Actual Pixels 100% (1)"))
            .clicked()
        {
            app.set_zoom_actual();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Zoom In (+)"))
            .clicked()
        {
            app.zoom_by(1.25);
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Zoom Out (-)"))
            .clicked()
        {
            app.zoom_by(0.8);
            ui.close_menu();
        }
        ui.separator();

        ui.menu_button("Channel", |ui| {
            let prev = app.channel_view;
            for ch in ChannelView::ALL {
                if ui
                    .selectable_label(app.channel_view == ch, ch.label())
                    .clicked()
                {
                    app.channel_view = ch;
                    ui.close_menu();
                }
            }
            if app.channel_view != prev {
                app.textures_dirty = true;
            }
        });

        ui.menu_button("Background", |ui| {
            for bg in BgMode::ALL {
                if ui
                    .selectable_label(app.bg_mode == bg, bg.label())
                    .clicked()
                {
                    app.bg_mode = bg;
                    ui.close_menu();
                }
            }
        });

        ui.separator();
        let mut settings_changed = false;
        settings_changed |= ui.checkbox(&mut app.show_filmstrip, "Filmstrip Bar (B)").changed();
        ui.checkbox(&mut app.show_left_tools, "Tools Sidebar");
        ui.checkbox(&mut app.show_right_panel, "Inspector Panel (I)");
        ui.checkbox(&mut app.split_compare, "Before/After Split (\\)");
        settings_changed |= ui.checkbox(&mut app.show_pixel_grid, "Pixel Grid at >=800% (G)").changed();
        settings_changed |= ui.checkbox(&mut app.show_minimap, "Navigator Minimap (M)").changed();
        ui.checkbox(&mut app.zen_mode, "Zen Mode (Tab)");
        ui.separator();
        if ui.checkbox(&mut app.dark_theme, "Dark Theme").changed() {
            app.apply_theme(ctx);
            settings_changed = true;
        }
        settings_changed |= ui.checkbox(&mut app.auto_orient, "Auto EXIF Orientation").changed();
        if settings_changed {
            app.save_settings();
        }
        if ui.button("Toggle Fullscreen (F11)").clicked() {
            let is_fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(!is_fs));
            ui.close_menu();
        }
    });

    ui.menu_button("Tools", |ui| {
        let tools = [
            ("Pan / Hand (Esc)", ToolMode::Pan),
            ("Eyedropper / Pixel Inspector (E)", ToolMode::Eyedropper),
            ("Crop (C)", ToolMode::Crop),
            ("Pen Draw (P)", ToolMode::Annotate(AnnotationKind::Pen)),
            ("Line (L)", ToolMode::Annotate(AnnotationKind::Line)),
            ("Arrow (A)", ToolMode::Annotate(AnnotationKind::Arrow)),
            ("Rectangle (U)", ToolMode::Annotate(AnnotationKind::Rect)),
            ("Ellipse (O)", ToolMode::Annotate(AnnotationKind::Ellipse)),
            ("Pixelate / Redact (X)", ToolMode::Annotate(AnnotationKind::Pixelate)),
        ];
        for (label, mode) in tools {
            if ui
                .add_enabled(has_doc, Button::new(label).selected(app.tool == mode))
                .clicked()
            {
                if mode == ToolMode::Crop {
                    app.enter_crop_mode();
                } else {
                    if app.tool == ToolMode::Crop {
                        app.crop_state = None;
                    }
                    app.tool = mode;
                }
                ui.close_menu();
            }
        }
        ui.separator();
        if ui
            .checkbox(&mut app.show_left_tools, "Show Tools Sidebar")
            .changed()
        {
            ui.close_menu();
        }
    });

    ui.menu_button("Image & Edit", |ui| {
        if ui
            .add_enabled(app.can_undo(), Button::new("Undo (Cmd/Ctrl+Z)"))
            .clicked()
        {
            app.undo();
            ui.close_menu();
        }
        if ui
            .add_enabled(app.can_redo(), Button::new("Redo (Cmd/Ctrl+Shift+Z)"))
            .clicked()
        {
            app.redo();
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(has_doc, Button::new("Rotate 90° CW (R)"))
            .clicked()
        {
            app.rotate_90_cw();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Rotate 90° CCW (Shift+R)"))
            .clicked()
        {
            app.rotate_90_ccw();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Rotate 180°"))
            .clicked()
        {
            app.rotate_180();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Flip Horizontal (H)"))
            .clicked()
        {
            app.flip_horizontal();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Flip Vertical (V)"))
            .clicked()
        {
            app.flip_vertical();
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(has_doc, Button::new("Crop (C)"))
            .clicked()
        {
            app.enter_crop_mode();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Resize Image..."))
            .clicked()
        {
            app.open_resize_dialog();
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(has_doc, Button::new("Adjust Tone & Color..."))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Adjust;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Filters & Presets..."))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Filters;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Auto Levels"))
            .clicked()
        {
            app.adjustments.auto_levels = !app.adjustments.auto_levels;
            app.mark_adjustments_dirty();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc && !app.adjustments.is_identity(), Button::new("Commit Adjustments"))
            .clicked()
        {
            app.commit_adjustments_to_base();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc && !app.adjustments.is_identity(), Button::new("Reset Adjustments"))
            .clicked()
        {
            app.reset_adjustments();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc && !app.annotations.is_empty(), Button::new("Flatten Annotations"))
            .clicked()
        {
            app.flatten_annotations();
            ui.close_menu();
        }
        if ui
            .add_enabled(!app.annotations.is_empty(), Button::new("Clear Annotations"))
            .clicked()
        {
            app.clear_annotations();
            ui.close_menu();
        }
    });

    ui.menu_button("Inspector & Info", |ui| {
        if ui
            .add_enabled(has_doc, Button::new("Info, Histogram & EXIF (I)"))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Info;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Color Adjustments"))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Adjust;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Filters & Presets"))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Filters;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Export / Convert (Cmd/Ctrl+Shift+S)"))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Export;
            app.show_right_panel = true;
            ui.close_menu();
        }
        if app.show_right_panel && ui.button("Hide Inspector Panel").clicked() {
            app.show_right_panel = false;
            ui.close_menu();
        }
    });

    if can_nav {
        ui.menu_button("Slideshow Interval", |ui| {
            ui.add(
                Slider::new(&mut app.slideshow.interval_secs, 1.0..=15.0)
                    .suffix("s")
                    .max_decimals(1),
            );
        });
    }

    ui.separator();
    ui.menu_button("File Actions", |ui| {
        if ui
            .add_enabled(has_doc, Button::new("Save (Cmd/Ctrl+S)"))
            .clicked()
        {
            app.save_overwrite();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Export As... (Cmd/Ctrl+Shift+S)"))
            .clicked()
        {
            app.inspector_tab = InspectorTab::Export;
            app.show_right_panel = true;
            ui.close_menu();
        }
        ui.separator();
        if ui
            .add_enabled(has_doc, Button::new("Copy Image (Cmd/Ctrl+C)"))
            .clicked()
        {
            app.copy_image_to_clipboard();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Copy File Path"))
            .clicked()
        {
            app.copy_path_to_clipboard(ctx);
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Reveal in Finder"))
            .clicked()
        {
            app.reveal_in_finder();
            ui.close_menu();
        }
        if let Some(cur_path) = app.doc.as_ref().map(|d| d.metadata.file_path.clone()) {
            #[cfg(target_os = "macos")]
            draw_open_with_submenu(app, ui, &cur_path);

            if ui.button("Get Info").clicked() {
                app.open_get_info_for_path(&cur_path);
                ui.close_menu();
            }
            if ui.button("Rename...").clicked() {
                app.open_rename_dialog(&cur_path);
                ui.close_menu();
            }
            if ui.button("Duplicate").clicked() {
                app.duplicate_path(&cur_path);
                ui.close_menu();
            }
        }
        ui.separator();
        #[cfg(target_os = "macos")]
        if ui.button("Set as Default Image App").clicked() {
            app.set_default_image_viewer();
            ui.close_menu();
        }
        if ui
            .add_enabled(has_doc, Button::new("Move to Trash (Del)"))
            .clicked()
        {
            app.request_trash_current();
            ui.close_menu();
        }
    });

    if ui.button("App Settings... (Cmd/Ctrl+,)").clicked() {
        app.show_settings_modal = true;
        ui.close_menu();
    }
    if ui.button("Keyboard Shortcuts (?)").clicked() {
        app.show_shortcuts_modal = true;
        ui.close_menu();
    }
}

#[cfg(target_os = "macos")]
fn draw_open_with_submenu(app: &mut ImagineApp, ui: &mut Ui, target: &Path) {
    ui.menu_button("Open With", |ui| {
        let apps = app.get_open_with_apps(target);
        if apps.is_empty() {
            ui.label(RichText::new("No apps found").small().weak());
        } else {
            for (name, app_path) in apps {
                if ui.button(&name).clicked() {
                    if let Err(e) = crate::macos::open_with_app(target, &app_path) {
                        app.error_message = Some(e);
                    }
                    ui.close_menu();
                }
            }
        }
        ui.separator();
        if ui.button("Other...").clicked() {
            if let Err(e) = crate::macos::open_with_other_dialog(target) {
                app.error_message = Some(e);
            }
            ui.close_menu();
        }
    });
}

pub fn draw_item_context_menu(
    app: &mut ImagineApp,
    ui: &mut Ui,
    ctx: &egui::Context,
    target_path: Option<&Path>,
    is_dock: bool,
) {
    ui.set_min_width(210.0);
    if is_dock {
        app.dock_menu_open = true;
    }

    if let Some(p) = target_path {
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Image");
        ui.label(RichText::new(name).small().strong());
        ui.separator();

        let is_current = app
            .doc
            .as_ref()
            .map(|d| d.metadata.file_path.as_path() == p)
            .unwrap_or(false);
        if (!is_current || app.show_gallery) && ui.button("Open Image").clicked() {
            app.load_path(p.to_path_buf(), false);
            app.show_gallery = false;
            ui.close_menu();
        }
    }

    ui.menu_button("Sort By", |ui| {
        let prev = app.sort_order;
        for s in SortOrder::ALL {
            if ui
                .selectable_label(app.sort_order == s, s.label())
                .clicked()
            {
                app.sort_order = s;
                ui.close_menu();
            }
        }
        if app.sort_order != prev {
            app.resort_folder();
        }
    });

    if is_dock {
        ui.menu_button("Dock Options", |ui| {
            let mut changed = false;
            ui.label(RichText::new("Item Size").small().weak());
            if ui
                .add(
                    Slider::new(&mut app.dock_item_size, 32.0..=112.0)
                        .suffix(" px")
                        .max_decimals(0),
                )
                .changed()
            {
                changed = true;
            }
            ui.horizontal(|ui| {
                for (lbl, sz) in [("S", 42.0), ("M", 56.0), ("L", 76.0), ("XL", 96.0)] {
                    if ui
                        .selectable_label((app.dock_item_size - sz).abs() < 2.0, lbl)
                        .clicked()
                    {
                        app.dock_item_size = sz;
                        changed = true;
                    }
                }
            });
            ui.separator();
            if ui
                .checkbox(&mut app.dock_auto_hide, "Auto-Hide Dock")
                .changed()
            {
                changed = true;
            }
            if changed {
                app.save_settings();
            }
        });
    }

    if ui.button("Gallery View (All Images)").clicked() {
        app.show_gallery = !app.show_gallery;
        ui.close_menu();
    }

    if let Some(p) = target_path {
        ui.separator();
        if ui.button("Copy Image").clicked() {
            app.copy_image_file_to_clipboard(p);
            ui.close_menu();
        }
        if ui.button("Copy Path").clicked() {
            app.copy_specific_path_to_clipboard(ctx, p);
            ui.close_menu();
        }
        if ui.button("Reveal in Finder").clicked() {
            app.reveal_specific_in_finder(p);
            ui.close_menu();
        }
        #[cfg(target_os = "macos")]
        draw_open_with_submenu(app, ui, p);

        ui.separator();
        if ui.button("Get Info").clicked() {
            app.open_get_info_for_path(p);
            ui.close_menu();
        }
        if ui.button("Rename...").clicked() {
            app.open_rename_dialog(p);
            ui.close_menu();
        }
        if ui.button("Duplicate").clicked() {
            app.duplicate_path(p);
            ui.close_menu();
        }
        ui.separator();
        if ui.button("Move to Trash").clicked() {
            app.request_trash_path(p);
            ui.close_menu();
        }
    }
}
