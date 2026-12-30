mod banner;
#[cfg(target_os = "android")]
mod pages;

#[cfg(target_os = "android")]
use super::LauncherApp;
use super::Tab;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32 as C, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use std::path::Path;

const INK: C = C::BLACK;
#[cfg(target_os = "android")]
const CARD: C = C::from_rgb(21, 42, 52);
const GOLD: C = C::from_rgb(255, 201, 112);
const WHITE: C = C::from_rgb(245, 248, 245);
const MUTED: C = C::from_rgb(165, 188, 196);
const MINT: C = C::from_rgb(112, 225, 191);
const DIVIDER: C = C::from_rgb(41, 63, 72);

const NAV: [(Tab, &str); 7] = [
    (Tab::Home, "Home"),
    (Tab::Graphics, "Graphics"),
    (Tab::Controls, "Controls"),
    (Tab::Saves, "Saves"),
    (Tab::Mods, "Mods"),
    (Tab::Online, "Online"),
    (Tab::RecompLab, "Lab"),
];

fn title_family() -> egui::FontFamily {
    egui::FontFamily::Name("launcher-title".into())
}

pub(super) fn install_title_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "VTC Goblin Hand".into(),
        egui::FontData::from_static(include_bytes!(
            "../../../assets/fonts/vtc-goblin-hand/VTCGoblinHand.ttf"
        ))
        .into(),
    );
    fonts
        .families
        .insert(title_family(), vec!["VTC Goblin Hand".into()]);
    ctx.set_fonts(fonts);
}

fn text(p: &Painter, at: Pos2, align: Align2, s: &str, size: f32, color: C) {
    p.text(at, align, s, FontId::proportional(size), color);
}

fn icon(p: &Painter, c: Pos2, tab: Tab, col: C) {
    let stroke = Stroke::new(1.85_f32, col);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| c + vec2(x, y)).collect(),
            stroke,
        ));
    };
    match tab {
        Tab::Home => line(&[
            (-10., -1.),
            (0., -10.),
            (10., -1.),
            (8., -1.),
            (8., 9.),
            (2., 9.),
            (2., 3.),
            (-2., 3.),
            (-2., 9.),
            (-8., 9.),
            (-8., -1.),
            (-10., -1.),
        ]),
        Tab::Graphics => {
            p.rect_stroke(
                Rect::from_center_size(c - vec2(0., 2.), vec2(21., 14.)),
                3.,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(0., 5.), (0., 9.)]);
            line(&[(-5., 9.), (5., 9.)]);
        }
        Tab::Controls => {
            p.rect_stroke(
                Rect::from_center_size(c, vec2(24., 16.)),
                6.,
                stroke,
                StrokeKind::Middle,
            );
            line(&[(-9., 0.), (-3., 0.)]);
            line(&[(-6., -3.), (-6., 3.)]);
            p.circle_filled(c + vec2(4., 2.), 1.55, col);
            p.circle_filled(c + vec2(8., -2.), 1.55, col);
        }
        Tab::Saves => {
            line(&[
                (-8., -9.),
                (5., -9.),
                (9., -5.),
                (9., 9.),
                (-8., 9.),
                (-8., -9.),
            ]);
            line(&[(-4., -9.), (-4., -3.), (3., -3.), (3., -9.)]);
            line(&[(-4., 9.), (-4., 2.), (5., 2.), (5., 9.)]);
        }
        Tab::Mods => {
            line(&[(-10., -4.), (0., -10.), (10., -4.), (0., 1.), (-10., -4.)]);
            for y in [0., 5.] {
                line(&[(-10., y), (0., y + 5.), (10., y)]);
            }
        }
        Tab::Online => {
            p.circle_stroke(c, 10., stroke);
            line(&[(-10., 0.), (10., 0.)]);
            for x in [-4., 4.] {
                line(&[(0., -10.), (x, -5.), (x, 5.), (0., 10.)]);
            }
        }
        Tab::RecompLab => {
            line(&[(-4., -9.), (4., -9.)]);
            line(&[
                (-3., -9.),
                (-3., -2.),
                (-9., 8.),
                (9., 8.),
                (3., -2.),
                (3., -9.),
            ]);
            line(&[(-5., 2.), (5., 2.)]);
        }
        #[cfg(target_os = "android")]
        Tab::Files => {}
    }
}

fn rail(ui: &mut Ui, area: Rect, selected: Tab) -> Tab {
    let mut next = selected;
    let p = ui.painter();
    p.rect_filled(area, 0., INK);
    p.vline(area.right(), area.y_range(), Stroke::new(1_f32, DIVIDER));
    let height = ((area.height() - 16.) / NAV.len() as f32).min(80.);
    for (i, (tab, label)) in NAV.into_iter().enumerate() {
        let center = pos2(area.center().x, area.top() + 8. + (i as f32 + 0.5) * height);
        let hit = Rect::from_center_size(center, vec2(area.width() - 12., height - 3.));
        let response = ui.interact(hit, ui.id().with(("rail", label)), Sense::click());
        let col = if selected == tab || response.is_pointer_button_down_on() {
            p.rect_filled(hit, 12., C::from_gray(28));
            p.rect_filled(
                Rect::from_center_size(hit.left_center(), vec2(3., 24.)),
                2.,
                GOLD,
            );
            GOLD
        } else {
            MUTED
        };
        icon(p, center - vec2(0., 9.), tab, col);
        text(
            p,
            center + vec2(0., 12.),
            Align2::CENTER_CENTER,
            label,
            12.5,
            col,
        );
        if response.clicked() {
            next = tab;
        }
    }
    next
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Select,
    Extract,
    Play,
    Dev,
    GRank,
    Files,
    Graphics,
    Saves,
}
#[derive(Clone, Copy, PartialEq)]
enum Stage {
    Empty,
    Prepare,
    Ready,
}

fn stage(disc: Option<&str>) -> Stage {
    let Some(id) = disc else { return Stage::Empty };
    let dir = Path::new("extracted").join(id).join("PSP_GAME/SYSDIR");
    if dir.join("EBOOT_DEC.BIN").is_file() || dir.join("EBOOT.BIN").is_file() {
        Stage::Ready
    } else {
        Stage::Prepare
    }
}

struct Home<'a> {
    stage: Stage,
    disc_id: &'a str,
    time: u64,
    slots: usize,
    scale: u32,
    fps: &'a str,
    progress: Option<f32>,
    waiting: bool,
}

fn action(ui: &Ui, r: Rect, label: &str, primary: bool, play: bool) -> bool {
    let response = ui.interact(r, ui.id().with(label), Sense::click());
    let p = ui.painter();
    let fill = if primary {
        GOLD
    } else {
        C::from_black_alpha(225)
    };
    let color = if primary { INK } else { WHITE };
    p.rect_filled(
        r,
        13.,
        if response.is_pointer_button_down_on() {
            fill.gamma_multiply(0.75)
        } else {
            fill
        },
    );
    if !primary {
        p.rect_stroke(
            r,
            13.,
            Stroke::new(1_f32, C::from_white_alpha(72)),
            StrokeKind::Inside,
        );
    }
    if play {
        let at = r.center() - vec2(34., 0.);
        p.add(Shape::convex_polygon(
            vec![at + vec2(-5., -8.), at + vec2(8., 0.), at + vec2(-5., 8.)],
            color,
            Stroke::NONE,
        ));
    }
    let dev = matches!(label, "Dev Play" | "G3 Trial");
    if dev {
        text(
            p,
            r.center() + vec2(0., 11.),
            Align2::CENTER_CENTER,
            if label == "G3 Trial" { "Amatsu / 1 faint" } else { "Amatsu + Full Buffs" },
            12.,
            GOLD,
        );
    }
    text(
        p,
        r.center() + vec2(if play { 11. } else { 0. }, if dev { -9. } else { 0. }),
        Align2::CENTER_CENTER,
        label,
        if primary { 19. } else { 15. },
        color,
    );
    response.clicked()
}

fn home(ui: &mut Ui, area: Rect, data: Home<'_>) -> Option<Action> {
    let mut picked = None;
    let p = ui.painter();
    let stats = Rect::from_min_max(
        area.left_bottom() - vec2(0., (area.height() * 0.175).clamp(68., 92.)),
        area.max,
    );
    let hero = Rect::from_min_max(area.min, stats.right_top());
    banner::paint(p, hero);
    let h = hero.height();
    let pad = (hero.width() * 0.053).clamp(28., 66.);
    let left = hero.left() + pad;
    let at = |y: f32| pos2(left, hero.top() + h * y);
    let busy = data.waiting || data.progress.is_some();
    if data.stage != Stage::Empty
        && !busy
        && action(
            ui,
            Rect::from_center_size(pos2(hero.right() - 90., at(0.118).y), vec2(128., 48.)),
            "Game files",
            false,
            false,
        )
    {
        picked = Some(Action::Files);
    }
    // This font has unusual ascenders. Position the visible glyphs, not the line box.
    let max_width = hero.width() * 0.44;
    let font = FontId::new((h * 0.16).min(68.), title_family());
    let sample = p.layout_no_wrap("Monster Hunter".into(), font.clone(), WHITE);
    let scale = (max_width / sample.mesh_bounds.width()).min(1.);
    let font = FontId::new(font.size * scale, title_family());
    for (title, y, color) in [
        ("Monster Hunter", 0.34, WHITE),
        ("Portable 3rd", 0.475, GOLD),
    ] {
        let galley = p.layout_no_wrap(title.into(), font.clone(), color);
        let origin = at(y) - galley.mesh_bounds.left_center().to_vec2();
        p.galley(origin, galley, color);
    }
    let (label, main, subtitle) = match data.stage {
        Stage::Empty => (
            "Select game",
            Action::Select,
            "Choose your ISO or CSO to get started.".to_owned(),
        ),
        Stage::Prepare => (
            "Extract system",
            Action::Extract,
            format!("{}   /   Extract system files to play.", data.disc_id),
        ),
        Stage::Ready => (
            "Play",
            Action::Play,
            format!("{}   /   Ready to play", data.disc_id),
        ),
    };
    let dot = if data.stage == Stage::Ready {
        MINT
    } else {
        GOLD
    };
    p.circle_filled(at(0.633) + vec2(4., 0.), 4., dot);
    let status = if data.waiting {
        "Waiting for Android…".to_owned()
    } else if let Some(f) = data.progress {
        format!("Preparing game files   {:.0}%", 100. * f)
    } else {
        subtitle
    };
    text(
        p,
        at(0.633) + vec2(16., 0.),
        Align2::LEFT_CENTER,
        &status,
        15.,
        WHITE,
    );
    let button = Rect::from_min_size(at(0.829) - vec2(0., 27.), vec2(180., 54.));
    if busy {
        let bar = Rect::from_min_size(button.left_center(), vec2(292., 7.));
        p.rect_filled(bar, 4., DIVIDER);
        if let Some(f) = data.progress {
            p.rect_filled(
                Rect::from_min_size(bar.min, vec2(bar.width() * f.clamp(0., 1.), 7.)),
                4.,
                GOLD,
            );
        } else {
            let t = ui.input(|i| i.time as f32);
            p.rect_filled(
                Rect::from_center_size(
                    bar.center() + vec2(100. * (t * 3.).sin(), 0.),
                    vec2(78., 7.),
                ),
                4.,
                GOLD,
            );
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(33));
        }
    } else {
        if action(ui, button, label, true, main == Action::Play) {
            picked = Some(main);
        }
        let dev = Rect::from_min_size(button.min + vec2(192., 0.), vec2(164., 54.));
        if data.stage == Stage::Ready && data.disc_id.eq_ignore_ascii_case("NPJB40001") {
            let quest = Rect::from_center_size(pos2(hero.right() - 230., at(0.118).y), vec2(128., 48.));
            if action(ui, quest, "G3 Trial", false, false) {
                picked = Some(Action::GRank);
            }
        }
        if action(ui, dev, "Dev Play", false, false) {
            picked = Some(Action::Dev);
        }
    }
    p.rect_filled(stats, 0., INK);
    p.hline(stats.x_range(), stats.top(), Stroke::new(1_f32, DIVIDER));
    let secs = data.time;
    let items = [
        (
            "Play time",
            format!("{}h {:02}m", secs / 3600, (secs / 60) % 60),
            None,
        ),
        (
            "Graphics",
            format!(
                "{}x  /  {}",
                data.scale,
                data.fps.replace(" Fast-Forward", "")
            ),
            Some(Action::Graphics),
        ),
        ("Save slots", format!("{}", data.slots), Some(Action::Saves)),
    ];
    let w = stats.width() / 3.;
    for (i, (name, value, action)) in items.into_iter().enumerate() {
        let cell = Rect::from_min_size(stats.min + vec2(i as f32 * w, 0.), vec2(w, stats.height()));
        let c = cell.left_center() + vec2(pad.min(w * 0.16), 0.);
        if let Some(a) = action {
            p.vline(
                cell.left(),
                (cell.top() + 18.)..=(cell.bottom() - 18.),
                Stroke::new(1_f32, DIVIDER),
            );
            icon(
                p,
                c,
                if a == Action::Graphics {
                    Tab::Graphics
                } else {
                    Tab::Saves
                },
                MINT,
            );
            let end = cell.right_center() - vec2(22., 0.);
            p.add(Shape::line(
                vec![end - vec2(4., 5.), end, end + vec2(-4., 5.)],
                Stroke::new(1.6_f32, MUTED),
            ));
            if ui
                .interact(cell, ui.id().with(("stat", name)), Sense::click())
                .clicked()
            {
                picked = Some(a);
            }
        } else {
            p.circle_stroke(c, 10., Stroke::new(1.7_f32, MINT));
            p.add(Shape::line(
                vec![c - vec2(0., 6.), c, c + vec2(4., 3.)],
                Stroke::new(1.7_f32, MINT),
            ));
        }
        text(
            p,
            c + vec2(24., -10.),
            Align2::LEFT_CENTER,
            name,
            13.,
            MUTED,
        );
        text(
            p,
            c + vec2(24., 10.),
            Align2::LEFT_CENTER,
            &value,
            16.,
            WHITE,
        );
    }
    picked
}
#[cfg(target_os = "android")]
pub(super) fn show(app: &mut LauncherApp, ctx: &egui::Context) {
    egui::CentralPanel::default()
        .frame(egui::Frame::NONE.fill(INK))
        .show(ctx, |ui| {
            if app.tab == Tab::Controls && pages::editing_layout(app, ui) {
                return;
            }
            let area = ui.max_rect();
            let strip = Rect::from_min_size(area.min, vec2(82., area.height()));
            if app.tab == Tab::Home {
                app.status_msg = None;
            }
            app.tab = rail(ui, strip, app.tab);
            let body = Rect::from_min_max(strip.right_top(), area.max);
            if app.tab == Tab::Home {
                let id = app.disc.as_ref().map(|d| d.disc_id.as_str());
                let next = home(
                    ui,
                    body,
                    Home {
                        stage: stage(id),
                        disc_id: id.unwrap_or(""),
                        time: app.config.total_playtime_secs,
                        slots: app.save_slots.len(),
                        scale: app.config.resolution_scale,
                        fps: app.config.fps_target.label(),
                        progress: app.extract_progress.as_ref().map(|(f, _)| *f),
                        waiting: crate::platform::busy(),
                    },
                );
                if let Some(action) = next {
                    app.error_msg = None;
                    app.status_msg = None;
                    match action {
                        Action::Select => app.pick_iso(ctx),
                        Action::Extract => app.extract_files(false),
                        Action::Play => app.boot_builtin_runtime(crate::Launch::Normal),
                        Action::Dev | Action::GRank => match id {
                            None => app.pick_iso(ctx),
                            Some(disc) if !disc.eq_ignore_ascii_case("NPJB40001") => {
                                app.error_msg=Some("Direct launch requires NPJB40001. Choose Change game in Game files.".into());
                            }
                            Some(_) if stage(id)==Stage::Prepare => app.extract_files(false),
                            Some(_) if !crate::saves::savedata_dir().join(crate::dev_play::HUNTER_FILE).is_file() => {
                                app.tab=Tab::Saves;
                                app.status_msg=Some("Direct launch needs a hunter. Import the ULJM05800 folder containing MHP3RD.BIN.runtime or use Play to create a save.".into());
                            }
                            Some(_) => app.boot_builtin_runtime(if action == Action::GRank { crate::Launch::GRank } else { crate::Launch::Dev }),
                        }
                        Action::Files => app.tab = Tab::Files,
                        Action::Graphics => app.tab = Tab::Graphics,
                        Action::Saves => app.tab = Tab::Saves,
                    }
                }
            } else {
                pages::show(app, ui, body);
            }
            let message = app
                .error_msg
                .as_ref()
                .or_else(|| app.status_msg.as_ref().filter(|_| app.tab != Tab::Home));
            if let Some(msg) = message {
                let response = egui::Area::new(egui::Id::new("launcher_notice"))
                    .order(egui::Order::Foreground)
                    .anchor(Align2::CENTER_BOTTOM, vec2(36., -8.))
                    .show(ctx, |ui| {
                        egui::Frame::new()
                            .fill(CARD)
                            .stroke(Stroke::new(
                                1_f32,
                                if app.error_msg.is_some() { GOLD } else { MINT },
                            ))
                            .corner_radius(12.)
                            .inner_margin(10.)
                            .show(ui, |ui| {
                                ui.set_max_width(body.width().min(540.) - 36.);
                                ui.horizontal(|ui| {
                                    let close = ui
                                        .add_sized([64., 40.], egui::Button::new("Close"))
                                        .clicked();
                                    ui.colored_label(WHITE, msg);
                                    close
                                })
                                .inner
                            })
                            .inner
                    });
                if response.inner {
                    app.error_msg = None;
                    app.status_msg = None;
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // Feed egui the same press/release pair the Android touch adapter emits.
    fn tap(pos: Pos2, state: Stage, extracting: bool) -> (Tab, Option<Action>) {
        let ctx = egui::Context::default();
        install_title_font(&ctx);
        let mut result = (Tab::Home, None);
        for pressed in [None, Some(true), Some(false)] {
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(760., 412.))),
                ..Default::default()
            };
            if let Some(pressed) = pressed {
                input.events.push(egui::Event::PointerMoved(pos));
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let strip = Rect::from_min_size(Pos2::ZERO, vec2(82., 412.));
                        result.0 = rail(ui, strip, Tab::Home);
                        result.1 = home(
                            ui,
                            Rect::from_min_max(strip.right_top(), ui.max_rect().max),
                            Home {
                                stage: state,
                                disc_id: "NPJB40001",
                                time: 3600,
                                slots: 1,
                                scale: 2,
                                fps: "60 FPS",
                                progress: extracting.then_some(0.25),
                                waiting: false,
                            },
                        );
                    });
            });
        }
        result
    }

    #[test]
    fn primary_button_tracks_setup_and_blocks_duplicate_extraction() {
        let at = pos2(200., 280.);
        for (state, expected) in [
            (stage(None), Action::Select),
            (Stage::Prepare, Action::Extract),
            (Stage::Ready, Action::Play),
        ] {
            assert_eq!(tap(at, state, false).1, Some(expected));
        }
        assert_eq!(tap(at, Stage::Ready, true).1, None);
        for state in [Stage::Empty, Stage::Prepare, Stage::Ready] {
            assert_eq!(tap(pos2(370., 280.), state, false).1, Some(Action::Dev));
            assert_eq!(tap(pos2(370., 280.), state, true).1, None);
        }
    }

    #[test]
    fn phone_shortcuts_are_independent_of_navigation() {
        for (x, y, expected) in [
            (370., 280., Action::Dev),
            (530., 40., Action::GRank),
            (670., 40., Action::Files),
            (420., 380., Action::Graphics),
            (638., 380., Action::Saves),
        ] {
            let (tab, action) = tap(pos2(x, y), Stage::Ready, false);
            assert!(tab == Tab::Home);
            assert_eq!(action, Some(expected));
        }
        for (i, (tab, _)) in NAV.into_iter().enumerate() {
            let (selected, action) = tap(
                pos2(41., 8. + (i as f32 + 0.5) * 396. / NAV.len() as f32),
                Stage::Ready,
                false,
            );
            assert!(tab == selected);
            assert_eq!(action, None);
        }
    }
}
