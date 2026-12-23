//! The tank list filters: rows of icon tiles, like the in-game tank filter.

use eframe::egui::{self, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};

use crate::data::{Class, GunType, Tank, nation_label, roman};
use crate::garage::{GREEN, ORANGE};
use crate::icons::Icons;
use crate::mods::{Catalog, MODES};
use crate::search;
use crate::sort::{MENU, Sort};

/// Same order as the game.
const NATIONS: [&str; 9] = ["usa", "germany", "ussr", "uk", "japan", "china", "france", "european", "other"];
const GUNS: [GunType; 3] = [GunType::Regular, GunType::Clip, GunType::Autoreloader];
const KINDS: [(&str, &str); 3] = [("Tech tree", "icon_tank-normal"), ("Premium", "icon_tank-premium"), ("Collector", "icon_tank-collectible")];

pub const GOLD: Color32 = Color32::from_rgb(255, 200, 92);
pub const BLUE: Color32 = Color32::from_rgb(112, 184, 255);

#[derive(Clone, Default, PartialEq)]
pub struct Filters {
    pub search: String,
    tiers: [bool; 12],
    classes: [bool; 4],
    /// tech tree, premium, collector
    kinds: [bool; 3],
    nations: Vec<String>,
    guns: [bool; 3],
    /// mode skills, a tank needs all of them
    skills: Vec<String>,
    /// tank mechanics, a tank needs all of them
    mechanics: Vec<&'static str>,
    /// only test and removed tanks, which are left out otherwise
    only_hidden: bool,
}

/// What happened in the filters this frame.
#[derive(Default)]
pub struct Did {
    pub cleared: bool,
    pub typed: bool,
    /// Enter in the search box: open the first result
    pub enter: bool,
    /// the order changed: back to the top
    pub sorted: bool,
}

fn kind_index(t: &Tank) -> usize {
    if t.collector { 2 } else if t.premium { 1 } else { 0 }
}

/// Name color by how a tank is obtained, as in game.
pub fn kind_color(t: &Tank) -> Color32 {
    [Color32::from_gray(225), GOLD, BLUE][kind_index(t)]
}

pub fn class_icon(c: Class) -> String {
    let n = match c {
        Class::Light => "light",
        Class::Medium => "medium",
        Class::Heavy => "heavy",
        _ => "at-spg",
    };
    format!("Gfx/Lobby/icons/icon_tank-class_{n}")
}

impl Filters {
    pub fn matches(&self, t: &Tank, cat: &Catalog) -> bool {
        // nothing picked in a row means that row doesn't filter
        let any = |v: &[bool]| v.iter().any(|b| *b);
        if t.hidden != self.only_hidden {
            return false;
        }
        if any(&self.tiers) && !self.tiers.get(t.tier as usize).copied().unwrap_or(false) {
            return false;
        }
        if any(&self.classes) && !Class::ALL.iter().zip(self.classes).any(|(c, on)| on && *c == t.class) {
            return false;
        }
        if any(&self.kinds) && !self.kinds[kind_index(t)] {
            return false;
        }
        if !self.nations.is_empty() && !self.nations.contains(&t.nation) {
            return false;
        }
        if any(&self.guns) {
            let has = |g: GunType| t.turrets.iter().flat_map(|t| &t.guns).any(|x| x.gun_type() == g);
            if !GUNS.iter().zip(self.guns).any(|(g, on)| on && has(*g)) {
                return false;
            }
        }
        if !self.skills.is_empty() {
            let mine = cat.skills_of(t);
            if !self.skills.iter().all(|s| mine.iter().any(|(_, i)| &i.key == s)) {
                return false;
            }
        }
        if !self.mechanics.iter().all(|m| t.mechanics.contains(m)) {
            return false;
        }
        search::score(&self.search, &t.name, &t.key).is_some()
    }

    /// The tanks to list, closest names first while searching.
    pub fn pick(&self, tanks: &[Tank], cat: &Catalog) -> Vec<usize> {
        let mut v: Vec<usize> = (0..tanks.len()).filter(|i| self.matches(&tanks[*i], cat)).collect();
        if !self.search.trim().is_empty() {
            let score = |i: &usize| search::score(&self.search, &tanks[*i].name, &tanks[*i].key).unwrap_or(u32::MAX);
            // typo guesses only when nothing fits as typed
            if v.iter().any(|i| score(i) < 5) {
                v.retain(|i| score(i) < 5);
            }
            // stable, so equal scores keep the tier order
            v.sort_by_cached_key(score);
        }
        v
    }

    /// How many things are picked.
    fn count(&self) -> usize {
        let n = |v: &[bool]| v.iter().filter(|b| **b).count();
        n(&self.tiers)
            + n(&self.classes)
            + n(&self.kinds)
            + n(&self.guns)
            + self.nations.len()
            + self.skills.len()
            + self.mechanics.len()
            + !self.search.trim().is_empty() as usize
            + self.only_hidden as usize
    }

    /// Draws the filters.
    pub fn show(&mut self, ui: &mut Ui, icons: &mut Icons, cat: &Catalog, sort: &mut Sort, top_tier: u32) -> Did {
        let mut did = Did::default();
        ui.spacing_mut().item_spacing = vec2(3.0, 5.0);
        let width = ui.available_width();
        let r = ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search tanks… (Ctrl+F)").desired_width(width - 8.0));
        did.typed = r.changed();
        did.enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !self.search.trim().is_empty();
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::F)) {
            r.request_focus();
        }

        let tiers = top_tier.max(10);
        let w = tile_width(width, tiers as usize);
        ui.horizontal(|ui| {
            for t in 1..=tiers {
                let on = &mut self.tiers[t as usize];
                let r = tile(ui, vec2(w, 26.0), on, &format!("Tier {}", roman(t)));
                let c = if *on { Color32::WHITE } else { Color32::from_gray(190) };
                ui.painter().text(r.rect.center(), egui::Align2::CENTER_CENTER, roman(t), FontId::proportional(12.5), c);
            }
        });

        let w = tile_width(width - 8.0, 7);
        ui.horizontal(|ui| {
            for (k, c) in Class::ALL.iter().enumerate() {
                let r = tile(ui, vec2(w, 30.0), &mut self.classes[k], c.label());
                picture(ui, icons, &class_icon(*c), r.rect, 20.0, Color32::WHITE, c.label());
            }
            ui.add_space(8.0);
            for (k, (name, icon)) in KINDS.iter().enumerate() {
                let r = tile(ui, vec2(w, 30.0), &mut self.kinds[k], name);
                picture(ui, icons, &format!("Gfx/Lobby/icons/{icon}"), r.rect, 26.0, Color32::WHITE, name);
            }
        });

        let w = tile_width(width, 9);
        ui.horizontal(|ui| {
            for n in NATIONS {
                let mut on = self.nations.iter().any(|x| x == n);
                let label = nation_label(n);
                let r = tile(ui, vec2(w, 26.0), &mut on, &label);
                picture(ui, icons, &format!("Gfx/Lobby/flags/flag_filter_{n}"), r.rect, w - 6.0, Color32::WHITE, &label);
                if r.clicked() {
                    if on {
                        self.nations.push(n.into());
                    } else {
                        self.nations.retain(|x| x != n);
                    }
                }
            }
        });

        ui.horizontal(|ui| {
            for (k, g) in GUNS.iter().enumerate() {
                let r = tile(ui, vec2(40.0, 28.0), &mut self.guns[k], g.label());
                gun_mark(ui, r.rect.center(), *g);
            }
            ui.add_space(2.0);
            // tight, so a count like "(1)" still fits without widening the panel
            ui.spacing_mut().button_padding.x = 1.0;
            let size = vec2(((ui.available_width() - 3.0) / 2.0).floor(), 28.0);
            let text = if self.mechanics.is_empty() { "Mechanics".to_string() } else { format!("Mechanics ({})", self.mechanics.len()) };
            let config = || egui::containers::menu::MenuConfig::new().close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
            egui::containers::menu::MenuButton::from_button(egui::Button::new(RichText::new(text).size(11.5)).min_size(size))
                .config(config())
                .ui(ui, |ui| self.mechanic_menu(ui, icons, cat));
            let text = if self.skills.is_empty() { "Mode skills".to_string() } else { format!("Mode skills ({})", self.skills.len()) };
            egui::containers::menu::MenuButton::from_button(egui::Button::new(RichText::new(text).size(11.5)).min_size(size))
                .config(config())
                .ui(ui, |ui| self.skill_menu(ui, icons, cat));
        });

        ui.horizontal(|ui| {
            let text = match sort.by {
                Some(by) => format!("Sort: {}", by.1),
                None => "Sort by stat".into(),
            };
            let text = RichText::new(text).size(12.5);
            let button = egui::Button::new(if sort.by.is_some() { text.color(GREEN) } else { text });
            let wide = ui.available_width() - 34.0;
            egui::containers::menu::MenuButton::from_button(button.min_size(vec2(wide, 26.0))).ui(ui, |ui| sort_menu(ui, sort));
            let (arrow, tip) = if sort.flip { ("▲", "Worst first") } else { ("▼", "Best first") };
            if ui.add_enabled(sort.by.is_some(), egui::Button::new(arrow).min_size(vec2(30.0, 26.0))).on_hover_text(tip).clicked() {
                sort.flip = !sort.flip;
                did.sorted = true;
            }
        });

        ui.horizontal(|ui| {
            ui.checkbox(&mut self.only_hidden, RichText::new("Test / removed only").size(12.5)).on_hover_text("Shows just the tanks that never came out or can't be played anymore.");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = self.count();
                let text = if n == 0 { "Clear filters".to_string() } else { format!("Clear filters ({n})") };
                let text = RichText::new(text).size(12.5);
                let b = if n > 0 { egui::Button::new(text.color(Color32::BLACK)).fill(ORANGE) } else { egui::Button::new(text) };
                if ui.add_enabled(n > 0, b).on_hover_text("Show every tank again. The open tank stays open.").clicked() {
                    *self = Filters::default();
                    did.cleared = true;
                }
            });
        });
        did
    }

    fn mechanic_menu(&mut self, ui: &mut Ui, icons: &mut Icons, cat: &Catalog) {
        ui.set_min_width(230.0);
        ui.weak("Tanks that have all the picked mechanics");
        for m in cat.mechanics.iter().filter(|m| m.tanks > 0) {
            let mut on = self.mechanics.contains(&m.key);
            ui.horizontal(|ui| {
                if let Some(t) = icons.picture(ui.ctx(), &m.icon, 22.0) {
                    ui.image((t.id(), Vec2::splat(22.0)));
                }
                let mut r = ui.toggle_value(&mut on, format!("{} ({})", m.name, m.tanks));
                if !m.description.is_empty() {
                    r = r.on_hover_text(&m.description);
                }
                if r.clicked() {
                    if on {
                        self.mechanics.push(m.key);
                    } else {
                        self.mechanics.retain(|k| *k != m.key);
                    }
                }
            });
        }
    }

    fn skill_menu(&mut self, ui: &mut Ui, icons: &mut Icons, cat: &Catalog) {
        ui.set_min_width(230.0);
        ui.weak("Tanks that have all the picked skills");
        for (mode, title) in MODES {
            ui.add_space(4.0);
            ui.label(RichText::new(title).size(12.5).color(ORANGE));
            for s in cat.skills_in(mode) {
                let mut on = self.skills.contains(&s.key);
                ui.horizontal(|ui| {
                    if let Some(t) = icons.item(ui.ctx(), &s.icon, 22.0) {
                        ui.image((t.id(), Vec2::splat(22.0)));
                    }
                    if ui.toggle_value(&mut on, &s.name).on_hover_text(&s.description).clicked() {
                        if on {
                            self.skills.push(s.key.clone());
                        } else {
                            self.skills.retain(|k| k != &s.key);
                        }
                    }
                });
            }
        }
    }
}

fn sort_menu(ui: &mut Ui, sort: &mut Sort) {
    ui.set_min_width(170.0);
    if ui.selectable_label(sort.by.is_none(), "Tier and name").clicked() {
        *sort = Sort::default();
    }
    for (title, stats) in MENU {
        let picked = stats.iter().any(|s| sort.by == Some(*s));
        let title = if picked { RichText::new(title).color(GREEN) } else { RichText::new(title) };
        ui.menu_button(title, |ui| {
            ui.set_min_width(190.0);
            for s in stats {
                if ui.selectable_label(sort.by == Some(*s), s.1).clicked() {
                    *sort = Sort::by(*s);
                    ui.close();
                }
            }
        });
    }
}

fn tile_width(total: f32, n: usize) -> f32 {
    ((total - 3.0 * (n - 1) as f32) / n as f32).floor()
}

/// A toggle tile: dark, with the game's green frame when it's on.
fn tile(ui: &mut Ui, size: Vec2, on: &mut bool, name: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, *on, name));
    let base = if *on { Color32::from_rgb(34, 62, 34) } else { Color32::from_rgb(45, 50, 56) };
    let fill = if resp.hovered() { base.gamma_multiply(1.3) } else { base };
    let edge = if *on { Stroke::new(1.5, GREEN) } else { Stroke::new(1.0, Color32::from_white_alpha(14)) };
    ui.painter().rect(rect, CornerRadius::same(3), fill, edge, StrokeKind::Inside);
    resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A sprite in the middle of `rect`, or its name when the game has no such file.
pub fn picture(ui: &Ui, icons: &mut Icons, path: &str, rect: Rect, size: f32, tint: Color32, name: &str) {
    match icons.picture(ui.ctx(), path, size) {
        Some(t) => {
            let r = Rect::from_center_size(rect.center(), Vec2::splat(size));
            ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
        }
        None => {
            let short: String = name.chars().take(3).collect();
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, short, FontId::proportional(11.0), tint);
        }
    }
}

/// One shell, three shells, or a shell in a ring: single shot, autoloader, autoreloader.
fn gun_mark(ui: &Ui, c: egui::Pos2, g: GunType) {
    let p = ui.painter();
    let col = Color32::from_gray(225);
    let shell = |x: f32, h: f32| {
        let (l, r, top, bottom) = (c.x + x - 2.0, c.x + x + 2.0, c.y - h, c.y + h);
        let pts = vec![pos2(l, bottom), pos2(l, top + 4.0), pos2(c.x + x, top), pos2(r, top + 4.0), pos2(r, bottom)];
        p.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
    };
    match g {
        GunType::Regular => shell(0.0, 8.0),
        GunType::Clip => [-6.0, 0.0, 6.0].iter().for_each(|x| shell(*x, 8.0)),
        GunType::Autoreloader => {
            shell(0.0, 5.0);
            p.circle_stroke(c, 10.0, Stroke::new(1.5, col));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_and_clear() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        let hits = |f: &Filters| db.tanks.iter().filter(|t| f.matches(t, &db.catalog)).count();
        let all = hits(&Filters::default());
        let mut f = Filters { guns: [false, true, false], ..Default::default() };
        assert!(hits(&f) > 0 && hits(&f) < all);
        // every skill in the menu is on some tank or none, and never on all of them
        for (mode, _) in MODES {
            assert!(!db.catalog.skills_in(mode).is_empty());
            for s in db.catalog.skills_in(mode) {
                f = Filters { skills: vec![s.key.clone()], ..Default::default() };
                println!("{mode} {} ({}) {} tanks", s.name, s.icon, hits(&f));
                assert!(hits(&f) < all);
            }
        }
        assert_eq!(f.count(), 1);
        assert_eq!(hits(&Filters::default()), all);
    }
}
