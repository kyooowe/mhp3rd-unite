use super::*;
use crate::{
    config::{AspectRatio, FpsTarget},
    mods, platform, saves,
};
use egui::{RichText, Slider};

fn editor_id() -> egui::Id {
    egui::Id::new("control-editor")
}

pub(super) fn editing_layout(app: &mut LauncherApp, ui: &mut Ui) -> bool {
    let id = editor_id();
    let Some(mut editor) = ui.data_mut(|data| data.get_temp::<crate::touch::editor::Editor>(id))
        .filter(|editor| editor.tab == 1) else { return false };
    let previous = app.config.touch;
    editor.arrange(ui, &mut app.config.touch);
    save_controls(app, ui, editor, previous);
    true
}

fn save_controls(app: &mut LauncherApp, ui: &Ui, mut editor: crate::touch::editor::Editor, previous: crate::touch::Settings) {
    editor.dirty |= app.config.touch != previous;
    if editor.dirty && !ui.input(|i| i.pointer.any_down()) {
        if let Err(e) = app.config.save() {
            app.error_msg = Some(e);
        }
        editor.dirty = false;
    }
    ui.data_mut(|data| data.insert_temp(editor_id(), editor));
}

pub(super) fn show(app: &mut LauncherApp, ui: &mut Ui, body: Rect) {
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(body.shrink2(vec2(24., 14.))),
        |ui| {
            let style = ui.style_mut();
            style.spacing.interact_size.y = 44.;
            style.spacing.button_padding = vec2(14., 8.);
            style.spacing.slider_width = 200.;
            style.spacing.item_spacing = vec2(10., 8.);
            style.visuals.override_text_color = Some(WHITE);
            style.visuals.widgets.inactive.weak_bg_fill = C::from_rgb(34, 62, 73);
            style.visuals.widgets.hovered.weak_bg_fill = C::from_rgb(43, 78, 86);
            style.visuals.selection.bg_fill = C::from_rgb(34, 90, 88);
            style.visuals.selection.stroke = Stroke::new(1.5, MINT);
            for w in [
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
            ] {
                w.corner_radius = 9.into();
            }
            style
                .text_styles
                .insert(egui::TextStyle::Body, FontId::proportional(16.));
            style
                .text_styles
                .insert(egui::TextStyle::Button, FontId::proportional(16.));
            let title = match app.tab {
                Tab::Files => "Game files",
                Tab::Graphics => "Graphics & audio",
                Tab::Controls => "Touch controls",
                Tab::Saves => "Save data",
                Tab::Mods => "Mods",
                Tab::Online => "Online",
                Tab::RecompLab => "Developer tools",
                Tab::Home => return,
            };
            let id = editor_id();
            let mut editor = ui.data_mut(|data| {
                data.get_temp::<crate::touch::editor::Editor>(id)
                    .unwrap_or_default()
            });
            ui.horizontal(|ui| {
                if app.tab == Tab::Controls {
                    editor.tabs(ui);
                } else {
                    ui.label(RichText::new(title).size(27.).color(WHITE));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Home").clicked() {
                        app.tab = Tab::Home;
                    }
                });
            });
            ui.push_id(app.tab as u8, |ui| match app.tab {
                Tab::Controls => {
                    let previous = app.config.touch;
                    match editor.tab {
                        1 => ui.ctx().request_repaint(),
                        _ => controls(app, ui, &mut editor),
                    }
                    save_controls(app, ui, editor, previous);
                }
                Tab::Online => app.ui_online(ui),
                Tab::RecompLab => app.ui_recomp_lab(ui),
                _ => {
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| match app.tab {
                            Tab::Files => files(app, ui),

                            Tab::Saves => save_data(app, ui),
                            Tab::Mods => mod_list(app, ui),
                            Tab::Graphics => graphics(app, ui),
                            _ => {}
                        });
                }
            });
        },
    );
}

fn card(ui: &mut Ui, title: &str, contents: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(CARD)
        .inner_margin(15.)
        .corner_radius(14.)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(18.).color(GOLD));
            contents(ui);
        });
}

fn files(app: &mut LauncherApp, ui: &mut Ui) {
    let Some(disc) = &app.disc else { return };
    let cache = disc.data_bin_size;
    let mut change = false;
    card(ui, "Selected game", |ui| {
        ui.horizontal(|ui| {
            if let Some(tex) = &app.icon_tex {
                ui.add(egui::Image::new((tex.id(), vec2(120., 66.))).corner_radius(8.));
            }
            ui.vertical(|ui| {
                ui.label(&disc.title);
                ui.colored_label(
                    MUTED,
                    format!(
                        "{}   /   {}   /   v{}",
                        disc.disc_id,
                        if disc.is_cso { "CSO" } else { "ISO" },
                        disc.disc_version
                    ),
                );
            });
        });
        change = ui.button("Change game").clicked();
    });
    if change {
        app.pick_iso(ui.ctx());
    }
    card(ui, "Local storage", |ui| {
        app.patch_button(ui, ui.available_width());
        ui.label("Extract system files after changing games.");
        ui.horizontal_wrapped(|ui| {
            if ui.button("Extract system").clicked() {
                app.extract_files(false);
                app.tab = Tab::Home;
            }
            if let Some(bytes) = cache {
                if ui
                    .button(format!("Cache DATA.BIN  ({} MB)", bytes / 1_048_576))
                    .clicked()
                {
                    app.extract_files(true);
                    app.tab = Tab::Home;
                }
            }
        });
    });
}

fn save_data(app: &mut LauncherApp, ui: &mut Ui) {
    ui.add_enabled_ui(!platform::busy(), |ui| {
        ui.horizontal_wrapped(|ui| {
            if ui.button("Import save").clicked() {
                platform::request(platform::IMPORT, ui.ctx());
            }
            if ui.button("Back up all").clicked() {
                match saves::backup_all_saves() {
                    Ok(dest) => {
                        app.status_msg = Some(format!("Backup saved to {}", dest.display()))
                    }
                    Err(e) => app.error_msg = Some(e.to_string()),
                }
            }
            if ui.button("Refresh").clicked() {
                app.save_slots = saves::scan_saves();
            }
        });
        if app.save_slots.is_empty() {
            card(ui, "No saves yet", |ui| {
                ui.label(
                    "Import a single PSP or PPSSPP save folder, or save in game to create a slot.",
                );
            });
        }
        for slot in &app.save_slots {
            card(ui, &slot.folder_name, |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{} KB", slot.size_bytes / 1024));
                    if ui.button("Export").clicked() {
                        platform::export(&slot.folder_name, ui.ctx());
                    }
                });
            });
        }
    });
}

fn mod_list(app: &mut LauncherApp, ui: &mut Ui) {
    if ui.button("Refresh mods").clicked() {
        app.mods_list = mods::scan_mods();
    }
    if app.mods_list.is_empty() {
        card(ui, "No mods installed", |ui| {
            ui.label("Mod folders in the app’s mods directory appear here.");
        });
    }
    for m in &app.mods_list {
        card(ui, &m.name, |ui| {
            ui.colored_label(
                MUTED,
                format!(
                    "v{}   /   {}   /   {} files",
                    m.version, m.author, m.file_count
                ),
            );
            if !m.description.is_empty() {
                ui.label(&m.description);
            }
            let mut enabled = app.config.enabled_mods.contains(&m.id);
            if ui.checkbox(&mut enabled, "Enabled").changed() {
                if enabled {
                    app.config.enabled_mods.push(m.id.clone());
                } else {
                    app.config.enabled_mods.retain(|id| id != &m.id);
                }
                if let Err(e) = app.config.save() {
                    app.error_msg = Some(e);
                }
            }
        });
    }
}

fn graphics(app: &mut LauncherApp, ui: &mut Ui) {
    use AspectRatio::*;
    use FpsTarget::*;
    let c = &mut app.config;
    let mut changed = false;
    card(ui, "Display", |ui| {
        #[cfg(target_os = "android")]
        ui.horizontal_wrapped(|ui| {
            if ui.button("Use device preset").clicked() {
                crate::mobile_policy::apply_preset(c);
                changed = true;
            }
            let hz = crate::platform::ACTIVE_HZ.load(std::sync::atomic::Ordering::Relaxed);
            ui.label(format!("Display {hz} Hz"));
        });
        ui.horizontal(|ui| {
            changed |= ui
                .add(
                    Slider::new(&mut c.resolution_scale, 1..=8)
                        .suffix("x")
                        .text("Resolution"),
                )
                .changed();
            ui.colored_label(
                MUTED,
                format!(
                    "{} × {}",
                    480 * c.resolution_scale,
                    272 * c.resolution_scale
                ),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for fps in [Fps30, Fps60, Fps90, Fps120] {
                changed |= ui
                    .selectable_value(&mut c.fps_target, fps, fps.label())
                    .changed();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (ratio, name) in [
                (Native16x9, "16:9"),
                (Ultrawide21x9, "21:9"),
                (Stretch, "Stretch"),
            ] {
                changed |= ui
                    .selectable_value(&mut c.aspect_ratio, ratio, name)
                    .changed();
            }
        });
        ui.horizontal_wrapped(|ui| {
            changed |= ui
                .checkbox(&mut c.adaptive_resolution, "Adaptive resolution")
                .changed();
            changed |= ui.checkbox(&mut c.vulkan, "Vulkan").changed();
            changed |= ui.checkbox(&mut c.performance_overlay, "Performance overlay").changed();
        });
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut c.lightweight_interpolation, "Half-resolution interpolation").changed();
            changed |= ui.checkbox(&mut c.thermal_scaling, "Thermal scaling").changed();
        });
        ui.add_enabled_ui(c.vulkan, |ui| {
            changed |= ui.checkbox(&mut c.direct_vulkan, "Direct Vulkan display (restart app)").changed();
        });
        ui.collapsing(
            if c.fps_target.frame_interval_us() < 8333 {
                "Fast-forward enabled"
            } else {
                "Fast-forward"
            },
            |ui| {
                ui.horizontal_wrapped(|ui| {
                    for fps in [Fps144, Fps165, Fps180, Uncapped] {
                        changed |= ui
                            .selectable_value(&mut c.fps_target, fps, fps.label())
                            .changed();
                    }
                });
            },
        );
    });
    card(ui, "Audio", |ui| {
        for (name, v) in [
            ("Master", &mut c.master_volume),
            ("Music", &mut c.bgm_volume),
            ("Effects", &mut c.sfx_volume),
        ] {
            ui.horizontal(|ui| {
                changed |= crate::volume_slider(ui, v);
                ui.label(name);
            });
        }
    });
    card(ui, "HUD size", |ui| {
        for (name, minimum, v) in [
            ("Items", 75, &mut c.item_hud_percent),
            ("Health and stamina", 50, &mut c.status_hud_percent),
            ("Buffs", 50, &mut c.buff_hud_percent),
            ("Map", 50, &mut c.map_hud_percent),
            ("Selection box", 50, &mut c.select_box_hud_percent),
        ] {
            changed |= ui
                .add(Slider::new(v, minimum..=100).suffix("%").text(name))
                .changed();
        }
    });
    card(ui, "Weapon status", |ui| {
        changed |= ui
            .checkbox(&mut c.weapon_hud, "Show weapon status")
            .changed();
        ui.add_enabled_ui(c.weapon_hud, |ui| {
            ui.horizontal_wrapped(|ui| {
                changed |= ui.checkbox(&mut c.weapon_gauges, "Gauges").changed();
                changed |= ui.checkbox(&mut c.weapon_ammo, "Ammo").changed();
            });
            changed |= ui
                .add(
                    Slider::new(&mut c.weapon_hud_percent, 60..=150)
                        .suffix("%")
                        .text("Size"),
                )
                .changed();
            changed |= ui
                .add(
                    Slider::new(&mut c.weapon_hud_opacity, 20..=100)
                        .suffix("%")
                        .text("Opacity"),
                )
                .changed();
        });
    });
    if changed {
        if let Err(e) = c.save() {
            app.error_msg = Some(e);
        }
    }
}

fn controls(app: &mut LauncherApp, ui: &mut Ui, editor: &mut crate::touch::editor::Editor) {
    use crate::touch::{Overlay, Settings};

    let settings = &mut app.config.touch;
    let width = ui.available_width();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            vec2(width * 0.41, 0.),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                card(ui, "Button size", |ui| {
                    ui.spacing_mut().slider_width = (ui.available_width() - 82.).max(100.);
                    ui.add(Slider::new(&mut settings.size, Settings::SIZE).suffix("%"));
                    ui.label(RichText::new("Opacity").size(18.).color(GOLD));
                    ui.add(Slider::new(&mut settings.opacity, Settings::OPACITY).suffix("%"));
                    ui.label(RichText::new("Weapon").size(18.).color(GOLD));
                    let weapons = psp_hle::weapon::Weapon::ALL;
                    let selected = weapons[editor.weapon.min(weapons.len() - 1)];
                    egui::ComboBox::from_id_salt("mobile-controls-weapon")
                        .width(ui.available_width())
                        .selected_text(selected.name())
                        .show_ui(ui, |ui| {
                            for (i, w) in weapons.iter().enumerate() {
                                ui.selectable_value(&mut editor.weapon, i, w.name());
                            }
                        });
                    ui.add_space(6.);
                    if ui.button("Reset to defaults").clicked() {
                        settings.size = Settings::default().size;
                        settings.opacity = Settings::default().opacity;
                    }
                });
            },
        );
        ui.vertical(|ui| {
            editor.dirty |= ui.checkbox(&mut app.config.target_camera_lock, "Target camera").changed();
            editor.dirty |= ui.add_enabled(
                app.config.target_camera_lock,
                egui::Checkbox::new(&mut app.config.target_camera_follow, "Follow selected monster"),
            ).changed();
            card(ui, "Tap to move & resize", |ui| {
                let w = ui.available_width();
                let (area, response) = ui.allocate_exact_size(
                    vec2(w, w / ui.ctx().screen_rect().aspect_ratio()),
                    Sense::click(),
                );
                if response.clicked() {
                    editor.tab = 1;
                }
                ui.painter().rect_filled(area, 10., C::from_rgb(44, 69, 77));
                let weapons = psp_hle::weapon::Weapon::ALL;
                let selected = weapons[editor.weapon.min(weapons.len() - 1)];
                Overlay::preview_weapon(ui.painter_at(area), area, *settings, selected);
            });
            ui.colored_label(
                MUTED,
                "Drag a button to move it. Tap it to adjust its size. Changes save on release.",
            );
        });
    });
}
