//! Read-only quest tracker for NPJB40001. The quest file holds the names
//! and requirements. The running quest manager holds the remaining counts.
use eframe::egui::{pos2, vec2, Color32, FontId, Painter, Rect};
use psp_hle::memory::{PspMemory, RAM_BASE};
use std::sync::Arc;

const QUEST: u32 = 0x08a3_a630;
const MANAGER: u32 = 0x09fb_e874;
const MESSAGES: u32 = 0x08a4_070c;
const MONSTERS: u32 = 0x08a4_0d08;
const ITEMS: u32 = 0x08a4_d0ee;
const ACTORS: u32 = 0x0a1b_0ae0;

#[derive(Default)]
pub struct Tracker {
    current: Option<Arc<Panel>>,
}

#[derive(Clone)]
pub struct Panel {
    key: (u16, u32),
    heading: String,
    rows: Vec<Row>,
}

#[derive(Clone)]
struct Row {
    id: u16,
    label: String,
    required: u16,
    remaining: u16,
    delivery: bool,
    counter: Option<u32>,
    actor: Option<u32>,
}

fn text(m: &PspMemory, base: u32, index: u32, limit: u32) -> Option<String> {
    let offset = m.read_u32(index);
    if !(1..limit).contains(&offset) {
        return None;
    }
    let start = (base + offset - RAM_BASE) as usize;
    let bytes = m.ram.get(start..start + 160)?;
    let end = bytes.iter().position(|&b| b == 0)?;
    let value = std::str::from_utf8(&bytes[..end])
        .ok()?
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    (!value.is_empty() && !value.chars().any(char::is_control)).then_some(value)
}

fn monster(m: &PspMemory, id: u16) -> Option<String> {
    if !(1..=74).contains(&id) {
        return None;
    }
    text(m, MESSAGES, MONSTERS + u32::from(id) * 4, 0xd000)
}

impl Panel {
    fn read(m: &PspMemory, header: u32, key: (u16, u32)) -> Option<Self> {
        let locales = m.read_u32(header + 0x18);
        if !(0x40..0x6000).contains(&locales) {
            return None;
        }
        let strings = m.read_u32(QUEST + locales);
        if !(0x40..0x6000).contains(&strings) {
            return None;
        }
        let title = text(m, QUEST, QUEST + strings, 0x6000)?;
        let objective = text(m, QUEST, QUEST + strings + 4, 0x6000)?;
        let capture = objective.to_ascii_lowercase().contains("captur");
        let mut rows = Vec::new();
        for i in 0..2 {
            let goal = header + 0x28 + 8 * i;
            let kind = m.read_u32(goal) & 3;
            if kind == 0 {
                continue;
            }
            let id = m.read_u16(goal + 4);
            let required = m.read_u16(goal + 6);
            let delivery = kind == 2;
            let counter = key.1 + 0x18 + 12 * i;
            if required == 0
                || m.read_u32(counter) != if delivery { 1 } else { 2 }
                || m.read_u32(counter + 4) != m.read_u32(goal + 4)
            {
                return None;
            }
            let label = if delivery {
                if id == 0 || id >= 980 {
                    return None;
                }
                format!(
                    "Deliver {}",
                    text(m, ITEMS, ITEMS + 4 * u32::from(id), 0x6000)?
                )
            } else {
                let verb = if capture { "Capture" } else { "Hunt" };
                format!("{verb} {}", monster(m, id)?)
            };
            rows.push(Row {
                id,
                label,
                required,
                remaining: required,
                delivery,
                counter: Some(counter + 8),
                actor: None,
            });
        }
        let kind = if rows.first()?.delivery {
            "Deliver"
        } else if capture {
            "Capture"
        } else {
            "Slay"
        };
        // Marathon quests can list only the final monster in the win
        // condition. The ordered main-monster roster excludes intruders.
        if m.read_u32(header) & 8 != 0 && rows.len() == 1 && !rows[0].delivery {
            let mut prefix = Vec::new();
            for i in 0..5 {
                let id = m.read_u16(header + 0x3c + 2 * i);
                if id == 0 || id == rows[0].id {
                    break;
                }
                let Some(name) = monster(m, id) else { break };
                prefix.push(Row {
                    id,
                    label: format!("Hunt {name}"),
                    required: 1,
                    remaining: 1,
                    delivery: false,
                    counter: None,
                    actor: None,
                });
            }
            prefix.append(&mut rows);
            rows = prefix;
        }
        Some(Self {
            key,
            heading: format!("{title} - {kind}"),
            rows,
        })
    }
}

impl Tracker {
    pub fn sample(&mut self, m: &PspMemory) -> Option<Arc<Panel>> {
        let offset = m.read_u32(QUEST);
        let manager = m.read_u32(MANAGER);
        if !(0x40..0x1000).contains(&offset)
            || !(0x0880_0000..=0x0bff_ffc0).contains(&manager)
            || m.read_u32(QUEST + 4) != u32::from_le_bytes(*b"v005")
            || m.read_u32(manager + 0x10) != manager + 0x14
        {
            self.current = None;
            return None;
        }
        let header = QUEST + offset;
        let key = (m.read_u16(header + 0x1c), manager);
        if self.current.as_ref().map(|p| p.key) != Some(key) {
            self.current = Panel::read(m, header, key).map(Arc::new);
        }
        let panel = self.current.as_mut()?;
        // Copy only on a change. Published frames keep their own snapshot.
        for i in 0..panel.rows.len() {
            let row = &panel.rows[i];
            if let Some(counter) = row.counter {
                let remaining = m.read_u16(counter);
                if remaining > row.required {
                    return None;
                }
                if remaining != row.remaining {
                    Arc::make_mut(panel).rows[i].remaining = remaining;
                }
            } else if row.remaining != 0 {
                for slot in 0..4 {
                    let actor = m.read_u32(ACTORS + slot * 4);
                    if !(0x0880_0000..=0x0bff_fd00).contains(&actor)
                        || u16::from(m.read_u8(actor + 0x62)) != row.id
                    {
                        continue;
                    }
                    let hp = m.read_u16(actor + 0x246);
                    if hp > 0 && row.actor != Some(actor) {
                        Arc::make_mut(panel).rows[i].actor = Some(actor);
                    } else if hp == 0 && row.actor == Some(actor) {
                        Arc::make_mut(panel).rows[i].remaining = 0;
                    }
                    break;
                }
            }
        }
        Some(Arc::clone(panel))
    }
}

impl Row {
    fn display(&self) -> std::borrow::Cow<'_, str> {
        if self.delivery || self.required > 1 {
            format!(
                "{} {}/{}",
                self.label,
                self.required - self.remaining,
                self.required
            )
            .into()
        } else {
            self.label.as_str().into()
        }
    }
}

pub fn paint(p: &Painter, rect: Rect, panel: &Panel, g_rank: bool, hall_rank: Option<usize>) {
    let unit = rect.height().min(rect.width() * 0.5625);
    let line = unit * 0.034;
    let top = rect.top()
        + unit
            * if cfg!(target_os = "android") {
                0.16
            } else {
                0.34
            };
    let left = rect.left() + unit * 0.018;
    let p = p.with_clip_rect(rect);
    let layout = |s: &str| {
        p.layout(
            s.to_owned(),
            FontId::proportional(line * 0.74),
            Color32::PLACEHOLDER,
            rect.width() * 0.39,
        )
    };
    use eframe::egui::{Shape, Stroke, StrokeKind};
    let heading = if g_rank {
        layout(crate::g_rank::TITLE)
    } else if let Some(rank) = hall_rank {
        layout(&format!("G{rank} / {}", panel.heading))
    } else {
        layout(&panel.heading)
    };
    let mut rows: Vec<_> = panel
        .rows
        .iter()
        .map(|row| (layout(&row.display()), row.remaining == 0))
        .collect();
    if g_rank {
        rows.push((layout("Finish without fainting"), false));
    }
    let width = rows
        .iter()
        .map(|(g, _)| g.size().x + line * 1.2)
        .fold(heading.size().x, f32::max);
    let edge = (line * 0.055).max(0.75);
    let shadow = Color32::from_black_alpha(195);
    let outlined = |origin, g: &std::sync::Arc<eframe::egui::Galley>, color| {
        for d in [
            vec2(-edge, 0.),
            vec2(edge, 0.),
            vec2(0., -edge),
            vec2(0., edge),
        ] {
            p.galley(origin + d, g.clone(), shadow);
        }
        p.galley(origin, g.clone(), color);
    };

    // Leave the scene visible behind the text. Only the header has a rule.
    outlined(
        pos2(left, top + (line - heading.size().y).max(0.) * 0.5),
        &heading,
        Color32::from_rgb(252, 235, 203),
    );
    let mut y = top + heading.size().y.max(line) + line * 0.06;
    let rule = [pos2(left, y), pos2(left + width, y)];
    p.line_segment(rule.map(|v| v + vec2(0., edge)), Stroke::new(edge, shadow));
    p.line_segment(
        rule,
        Stroke::new(edge, Color32::from_rgba_unmultiplied(239, 213, 170, 174)),
    );
    y += line * 0.23;
    for (g, done) in rows {
        let h = g.size().y.max(line);
        let color = if done {
            Color32::from_rgb(255, 104, 98)
        } else {
            Color32::WHITE
        };
        outlined(pos2(left, y + (h - g.size().y) * 0.5), &g, color);
        let c = pos2(left + width - line * 0.48, y + h * 0.5);
        let size = line * 0.78;
        let mark = Rect::from_center_size(c, vec2(size, size));
        p.rect_stroke(
            mark,
            line * 0.16,
            Stroke::new(edge * 2.5, Color32::from_black_alpha(105)),
            StrokeKind::Middle,
        );
        p.rect_stroke(
            mark,
            line * 0.16,
            Stroke::new(edge, Color32::from_rgba_unmultiplied(240, 224, 192, 145)),
            StrokeKind::Middle,
        );
        if done {
            p.add(Shape::line(
                vec![
                    c + vec2(-0.26, 0.) * size,
                    c + vec2(-0.06, 0.22) * size,
                    c + vec2(0.28, -0.22) * size,
                ],
                Stroke::new(edge * 1.8, color),
            ));
        }
        y += h;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: u32 = QUEST + 0x94;
    const LIVE: u32 = 0x09fb_2ca0;
    fn fixture(objective: &str) -> PspMemory {
        let mut m = PspMemory::default();
        m.write_u32(QUEST, 0x94);
        m.write_bytes(QUEST + 4, b"v005");
        m.write_u16(HEADER + 0x1c, 10840);
        m.write_u32(HEADER + 0x18, 0x294);
        m.write_u32(QUEST + 0x294, 0x27c);
        m.write_u32(QUEST + 0x27c, 0xdc);
        m.write_u32(QUEST + 0x280, 0xf0);
        m.write_bytes(QUEST + 0xdc, b"Test Quest");
        m.write_bytes(QUEST + 0xf0, objective.as_bytes());
        m.write_u32(MANAGER, LIVE);
        m.write_u32(LIVE + 0x10, LIVE + 0x14);
        for (id, name) in [(58, "Tigrex"), (59, "Nargacuga")] {
            m.write_u32(MONSTERS + 4 * id, 0x6000 + 32 * id);
            m.write_bytes(MESSAGES + 0x6000 + 32 * id, name.as_bytes());
        }
        m
    }

    fn goal(m: &mut PspMemory, index: u32, id: u16, count: u16, delivery: bool) {
        let src = HEADER + 0x28 + index * 8;
        let dst = LIVE + 0x18 + index * 12;
        m.write_u32(src, if delivery { 2 } else { 1 });
        m.write_u32(dst, if delivery { 1 } else { 2 });
        for a in [src, dst] {
            m.write_u16(a + 4, id);
            m.write_u16(a + 6, count);
        }
        m.write_u16(dst + 8, count);
    }

    #[test]
    fn two_targets_update_independently_and_keep_previous_frame() {
        let mut m = fixture("Hunt both monsters");
        goal(&mut m, 0, 58, 1, false);
        goal(&mut m, 1, 59, 1, false);
        let mut tracker = Tracker::default();
        let first = tracker.sample(&m).unwrap();
        assert_eq!(first.heading, "Test Quest - Slay");
        assert_eq!(first.rows[0].display(), "Hunt Tigrex");
        assert_eq!(first.rows[1].display(), "Hunt Nargacuga");
        assert!(Arc::ptr_eq(&first, &tracker.sample(&m).unwrap()));
        m.write_u16(LIVE + 0x20, 0);
        let second = tracker.sample(&m).unwrap();
        assert_eq!(first.rows[0].remaining, 1);
        assert_eq!(second.rows[0].remaining, 0);
        assert_eq!(second.rows[1].remaining, 1);
        m.write_u32(MANAGER, 0);
        assert!(tracker.sample(&m).is_none());
    }

    #[test]
    fn delivery_shows_submitted_quantity() {
        let mut m = fixture("Deliver 3 Eggs");
        goal(&mut m, 0, 100, 3, true);
        m.write_u32(ITEMS + 400, 0x1000);
        m.write_bytes(ITEMS + 0x1000, b"Egg");
        let mut tracker = Tracker::default();
        for n in 0..=3 {
            m.write_u16(LIVE + 0x20, 3 - n);
            let panel = tracker.sample(&m).unwrap();
            assert_eq!(panel.heading, "Test Quest - Deliver");
            assert_eq!(panel.rows[0].display(), format!("Deliver Egg {n}/3"));
        }
    }

    #[test]
    fn capture_uses_quest_counter_even_if_monster_has_no_hp() {
        let mut m = fixture("Capture the Nargacuga");
        goal(&mut m, 0, 59, 1, false);
        let panel = Tracker::default().sample(&m).unwrap();
        assert_eq!(panel.heading, "Test Quest - Capture");
        assert_eq!(panel.rows[0].display(), "Capture Nargacuga");
        assert_eq!(panel.rows[0].remaining, 1);
    }

    #[test]
    fn marathon_keeps_defeated_monster_after_despawn() {
        let mut m = fixture("Hunt the Main Monsters");
        goal(&mut m, 0, 59, 1, false);
        m.write_u32(HEADER, 8);
        m.write_u16(HEADER + 0x3c, 58);
        m.write_u16(HEADER + 0x3e, 59);
        let mut tracker = Tracker::default();
        let actor = 0x0a5e_9120;
        m.write_u32(ACTORS, actor);
        m.write_u8(actor + 0x62, 58);
        m.write_u16(actor + 0x246, 200);
        assert_eq!(tracker.sample(&m).unwrap().rows[0].remaining, 1);
        m.write_u16(actor + 0x246, 0);
        tracker.sample(&m).unwrap();
        m.write_u32(ACTORS, 0);
        let panel = tracker.sample(&m).unwrap();
        assert_eq!(panel.rows.len(), 2);
        assert_eq!(panel.rows[0].remaining, 0);
        assert_eq!(panel.rows[1].remaining, 1);
    }

    #[test]
    fn panel_stays_in_left_margin_and_only_completed_row_is_red() {
        use eframe::egui;
        let mut m = fixture("Hunt both monsters");
        goal(&mut m, 0, 58, 1, false);
        goal(&mut m, 1, 59, 1, false);
        m.write_u16(LIVE + 0x20, 0);
        let panel = Tracker::default().sample(&m).unwrap();
        let ctx = egui::Context::default();
        for width in [480., 960., 1920.] {
            let rect = Rect::from_min_size(pos2(0., 0.), vec2(width, width * 0.5625));
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| {
                    paint(
                        &ctx.layer_painter(egui::LayerId::background()),
                        rect,
                        &panel,
                        false,
                        None,
                    )
                },
            );
            let mut red = Vec::new();
            for shape in out.shapes {
                if let egui::Shape::Rect(r) = &shape.shape {
                    assert_eq!(
                        r.fill,
                        Color32::TRANSPARENT,
                        "tracker must have no backdrop"
                    );
                }
                let bounds = shape.shape.visual_bounding_rect();
                assert!(
                    bounds.right() < rect.center().x
                        && bounds.top() > rect.height() * 0.3
                        && bounds.bottom() < rect.height() * 0.5
                );
                if let egui::Shape::Text(t) = shape.shape {
                    if t.fallback_color == Color32::from_rgb(255, 104, 98) {
                        red.push(t.galley.text().to_owned());
                    }
                }
            }
            assert_eq!(red, ["Hunt Tigrex"]);
        }
    }
}
