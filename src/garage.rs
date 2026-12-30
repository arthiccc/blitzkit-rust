//! The loadout screen: equipment, provisions, consumables and ammo as icon
//! tiles with a detail panel, laid out like the in-game garage.

use std::collections::HashMap;

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

use crate::data::{Db, Loadout, Tank};
use crate::guide::{Goal, Plan};
use crate::icons::Icons;
use crate::mods::{CATEGORIES, Item, Setup};
use crate::rows::{self, Better, Row};

pub const ORANGE: Color32 = Color32::from_rgb(255, 166, 0);
pub const GREEN: Color32 = Color32::from_rgb(52, 224, 32);
// my team's hp bar, 90 seconds in
pub const RED: Color32 = Color32::from_rgb(238, 82, 62);
const MINT: Color32 = Color32::from_rgb(150, 225, 205);
pub const PANEL: Color32 = Color32::from_rgb(29, 34, 40);
const TILE: Color32 = Color32::from_rgb(66, 72, 78);
const TILE_ON: Color32 = Color32::from_rgb(38, 82, 38);
const DARK: Color32 = Color32::from_rgb(19, 22, 26);

/// The item shown in the detail panel.
#[derive(Clone, PartialEq)]
pub enum Focus {
    Device { lvl: usize, cat: usize, opt: u8 },
    Provision(String),
    Consumable(String),
}

struct Page<'a> {
    db: &'a Db,
    t: &'a Tank,
    icons: &'a mut Icons,
    plan: Option<&'a Plan>,
    /// hovered this frame
    hovered: Option<Focus>,
}

pub fn show(
    ui: &mut Ui,
    db: &Db,
    t: &Tank,
    loadout: &mut Loadout,
    setup: &mut Setup,
    focus: &mut Option<Focus>,
    icons: &mut Icons,
    plan: Option<&Plan>,
    goal: &mut Goal,
    auto_fit: &mut bool,
) {
    let mut page = Page { db, t, icons, plan, hovered: None };
    // the panel describes last frame's hover, so tiles can be drawn first
    let hover_id = ui.scope_id().with("garage_hover");
    let hovered: Option<Focus> = ui.data(|d| d.get_temp::<Hover>(hover_id)).and_then(|h| h.0);
    // nothing under the mouse: the panel shows the guide
    let shown = hovered;
    // fingers can't hover, so a touch screen shows what was tapped last
    let shown = shown.or_else(|| ui.input(|i| i.has_touch_screen()).then(|| focus.clone()).flatten());

    let width = ui.available_width();
    const EQUIP: f32 = 478.0;
    const SUPPLIES: f32 = 520.0;
    let roomy = width >= EQUIP + SUPPLIES + 360.0;
    let detail = if roomy { width - EQUIP - SUPPLIES - 36.0 } else { (width - EQUIP - 24.0).max(270.0) }.min(760.0).min(width);
    let side = width >= EQUIP + detail + 14.0;

    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 14.0;
        column(ui, EQUIP.min(width), |ui| {
            page.equipment(ui, setup, focus);
            if !side {
                ui.add_space(8.0);
                page.panel(ui, *loadout, setup, shown.as_ref(), goal, auto_fit);
            }
            if !roomy {
                ui.add_space(8.0);
                page.supplies(ui, loadout, setup, focus);
            }
        });
        if roomy {
            column(ui, SUPPLIES, |ui| page.supplies(ui, loadout, setup, focus));
        }
        if side {
            column(ui, detail, |ui| page.panel(ui, *loadout, setup, shown.as_ref(), goal, auto_fit));
        }
    });
    let now = page.hovered;
    ui.data_mut(|d| d.insert_temp(hover_id, Hover(now)));
}

/// What a setup has in it, item by item, with why each was picked when that's known.
pub fn contents(ui: &mut Ui, db: &Db, t: &Tank, setup: &Setup, why: Option<&HashMap<String, String>>, icons: &mut Icons) {
    let c = &db.catalog;
    let preset = c.preset_for(t);
    let device = |lvl: usize, cat: usize| {
        let opt = (setup.equipment[lvl][cat] as usize).checked_sub(1)?;
        c.devices.get(preset?.get(lvl)?.get(cat)?.get(opt)?)
    };
    let equipment = (0..3).flat_map(|cat| (0..3).filter_map(move |lvl| Some((lvl, cat)))).filter_map(|(lvl, cat)| device(lvl, cat)).collect();
    let named = |keys: &[String], all: &'_ [Item]| -> Vec<usize> { keys.iter().filter_map(|k| all.iter().position(|x| &x.key == k)).collect() };
    let provisions = named(&setup.provisions, &c.provisions).into_iter().map(|i| &c.provisions[i]).collect();
    let consumables = named(&setup.consumables, &c.consumables).into_iter().map(|i| &c.consumables[i]).collect();
    let groups: [(&str, Vec<&Item>); 3] = [("EQUIPMENT", equipment), ("PROVISIONS", provisions), ("CONSUMABLES", consumables)];
    ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
    for (title, items) in groups {
        ui.label(RichText::new(title).size(11.0).strong().color(Color32::WHITE));
        if items.is_empty() {
            ui.weak("nothing");
        }
        for it in items {
            ui.horizontal_top(|ui| {
                if let Some(tex) = icons.item(ui.ctx(), &it.icon, 26.0) {
                    ui.image((tex.id(), Vec2::splat(26.0)));
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(&it.name).size(13.0).color(Color32::from_gray(235)));
                    if let Some(why) = why.and_then(|w| w.get(&it.key)) {
                        ui.label(RichText::new(why).size(11.5).weak());
                    }
                });
            });
        }
        ui.add_space(4.0);
    }
}

/// Only the tiles: equipment, provisions and consumables, one under the other.
pub fn tiles(ui: &mut Ui, db: &Db, t: &Tank, loadout: Loadout, setup: &mut Setup, icons: &mut Icons) {
    let mut page = Page { db, t, icons, plan: None, hovered: None };
    let mut focus = None;
    page.equipment(ui, setup, &mut focus);
    ui.add_space(8.0);
    page.fitted(ui, loadout, setup, &mut focus);
    // no panel here to explain it
    if let Some(it) = page.hovered.as_ref().and_then(|f| page.find(f)) {
        let text = format!("{}\n{}", it.name, it.text(t.class));
        egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), ui.scope_id().with("tile tip"), egui::PopupAnchor::Pointer).gap(14.0).show(|ui| ui.label(text));
    }
}

#[derive(Clone, Default)]
struct Hover(Option<Focus>);

fn column(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
        ui.set_width(w);
        add(ui);
    });
}

pub fn heading(ui: &mut Ui, text: &str, note: &str) -> Response {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(text).size(12.0).strong().color(Color32::WHITE));
        ui.label(RichText::new(note).size(12.0).weak());
        ui.add(egui::Button::new(RichText::new("clear").size(12.0).weak()).frame(false))
    })
    .inner
}

struct Look {
    on: bool,
    focused: bool,
    /// a tick in the corner, as the game marks fitted provisions
    tick: bool,
    /// a star: the guide's pick
    best: bool,
}

/// One square icon button. Without an icon it falls back to the item's name.
fn tile(ui: &mut Ui, size: f32, tex: Option<egui::TextureHandle>, name: &str, look: Look) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, look.on, name));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let p = ui.painter();
    let mut fill = if look.on { TILE_ON } else { TILE };
    if resp.hovered() {
        fill = fill.gamma_multiply(1.25);
    }
    p.rect_filled(rect, CornerRadius::same(3), fill);
    if look.on {
        // the lit strip on top of a fitted item
        let bar = Rect::from_center_size(pos2(rect.center().x, rect.top() - 3.0), vec2(size * 0.36, 4.0));
        p.rect_filled(bar, CornerRadius::same(2), GREEN);
    }
    let icon = rect.shrink(size * 0.04);
    match tex {
        Some(t) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), icon, uv, Color32::WHITE);
        }
        None => {
            let g = p.layout(name.to_string(), FontId::proportional(11.0), Color32::WHITE, icon.width());
            p.galley(icon.center() - g.size() / 2.0, g, Color32::WHITE);
        }
    }
    let edge = if look.focused { Stroke::new(2.0, ORANGE) } else { Stroke::new(1.0, Color32::from_white_alpha(16)) };
    p.rect_stroke(rect, CornerRadius::same(3), edge, StrokeKind::Inside);
    if look.tick {
        let c = rect.right_bottom() - vec2(8.0, 8.0);
        p.circle_filled(c, 8.0, Color32::WHITE);
        let s = Stroke::new(2.0, Color32::from_rgb(30, 34, 38));
        p.line_segment([c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0)], s);
        p.line_segment([c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], s);
    }
    if look.best {
        let at = rect.left_top() + vec2(3.0, 0.0);
        p.text(at + vec2(1.0, 1.0), Align2::LEFT_TOP, "★", FontId::proportional(14.0), Color32::BLACK);
        p.text(at, Align2::LEFT_TOP, "★", FontId::proportional(14.0), ORANGE);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Puts `key` in or takes it out. When every slot is full the oldest one makes room.
fn toggle(list: &mut Vec<String>, key: &str, slots: usize) {
    if let Some(i) = list.iter().position(|k| k == key) {
        list.remove(i);
    } else if slots > 0 {
        while list.len() >= slots {
            list.remove(0);
        }
        list.push(key.to_string());
    }
}

impl Page<'_> {
    fn icon(&mut self, ui: &Ui, it: &Item, size: f32) -> Option<egui::TextureHandle> {
        self.icons.item(ui.ctx(), &it.icon, size)
    }

    fn equipment(&mut self, ui: &mut Ui, setup: &mut Setup, focus: &mut Option<Focus>) {
        // smaller tiles in a narrow window
        let s = (((ui.available_width() - 52.0) / 3.0 - 22.0) / 2.0).clamp(36.0, 60.0);
        let pair_w = s * 2.0 + 22.0;
        let Some(preset) = self.db.catalog.preset_for(self.t) else {
            ui.weak("This tank has no equipment data.");
            return;
        };
        let used = setup.equipment.iter().flatten().filter(|p| **p > 0).count();
        if heading(ui, "EQUIPMENT", &format!("{used}/9")).clicked() {
            setup.equipment = Default::default();
        }
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        ui.horizontal(|ui| {
            ui.add_space(26.0);
            for (k, c) in CATEGORIES.iter().enumerate() {
                let (r, _) = ui.allocate_exact_size(vec2(pair_w, 20.0), Sense::hover());
                category_mark(ui, pos2(r.left() + 9.0, r.center().y), k);
                ui.painter().text(pos2(r.left() + 24.0, r.center().y), Align2::LEFT_CENTER, *c, FontId::proportional(if pair_w > 115.0 { 12.0 } else { 9.5 }), Color32::from_gray(215));
            }
        });
        for (lvl, row) in preset.iter().enumerate().take(3) {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(vec2(18.0, s + 16.0), Sense::hover());
                ui.painter().text(r.center(), Align2::CENTER_CENTER, ["I", "II", "III"][lvl], FontId::proportional(15.0), Color32::WHITE);
                for (cat, pair) in row.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(vec2(pair_w, s + 16.0), Sense::hover());
                    ui.painter().rect_filled(r, CornerRadius::same(4), DARK);
                    let mut ui = ui.new_child(
                        egui::UiBuilder::new().max_rect(r.shrink(8.0)).layout(egui::Layout::left_to_right(egui::Align::Center)),
                    );
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for opt in 1..=2u8 {
                        let Some(dev) = self.db.catalog.devices.get(&pair[opt as usize - 1]) else { continue };
                        let me = Focus::Device { lvl, cat, opt };
                        let on = setup.equipment[lvl][cat] == opt;
                        let tex = self.icon(&ui, dev, s);
                        let best = self.plan.is_some_and(|p| p.setup.equipment[lvl][cat] == opt);
                        let look = Look { on, focused: focus.as_ref() == Some(&me), tick: false, best };
                        let resp = tile(&mut ui, s, tex, &dev.name, look);
                        if resp.clicked() {
                            setup.equipment[lvl][cat] = if on { 0 } else { opt };
                            *focus = Some(me.clone());
                        }
                        if resp.hovered() {
                            self.hovered = Some(me);
                        }
                    }
                }
            });
        }
    }

    fn supplies(&mut self, ui: &mut Ui, loadout: &mut Loadout, setup: &mut Setup, focus: &mut Option<Focus>) {
        self.ammo(ui, loadout);
        ui.add_space(8.0);
        self.fitted(ui, *loadout, setup, focus);
    }

    fn fitted(&mut self, ui: &mut Ui, loadout: Loadout, setup: &mut Setup, focus: &mut Option<Focus>) {
        let ext = self.t.extended_tags(loadout);
        let db = self.db;
        // a module change can make a fitted item unavailable
        setup.provisions.retain(|k| db.catalog.provisions.iter().any(|p| &p.key == k && p.available_for(self.t, &ext)));
        setup.consumables.retain(|k| db.catalog.consumables.iter().any(|p| &p.key == k && p.available_for(self.t, &ext)));

        let slots = self.t.provision_slots as usize;
        if heading(ui, "PROVISIONS", &format!("{}/{slots}", setup.provisions.len())).clicked() {
            setup.provisions.clear();
        }
        self.supply_row(ui, db.catalog.provisions_for(self.t, &ext), &mut setup.provisions, slots, focus, Focus::Provision);

        ui.add_space(8.0);
        let slots = self.t.consumable_slots as usize;
        let note = format!("{}/{slots}, shown as if activated", setup.consumables.len());
        if heading(ui, "CONSUMABLES", &note).clicked() {
            setup.consumables.clear();
        }
        self.supply_row(ui, db.catalog.consumables_for(self.t, &ext), &mut setup.consumables, slots, focus, Focus::Consumable);
    }

    fn supply_row(
        &mut self,
        ui: &mut Ui,
        items: Vec<&Item>,
        fitted: &mut Vec<String>,
        slots: usize,
        focus: &mut Option<Focus>,
        wrap: fn(String) -> Focus,
    ) {
        const S: f32 = 56.0;
        if items.is_empty() {
            ui.weak("None for this tank.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            for it in items {
                let me = wrap(it.key.clone());
                let on = fitted.contains(&it.key);
                let tex = self.icon(ui, it, S);
                let best = self.plan.is_some_and(|p| p.setup.provisions.contains(&it.key) || p.setup.consumables.contains(&it.key));
                let resp = tile(ui, S, tex, &it.name, Look { on, focused: focus.as_ref() == Some(&me), tick: on, best });
                if resp.clicked() {
                    toggle(fitted, &it.key, slots);
                    *focus = Some(me.clone());
                }
                if resp.hovered() {
                    self.hovered = Some(me);
                }
            }
        });
    }

    fn ammo(&mut self, ui: &mut Ui, l: &mut Loadout) {
        ui.label(RichText::new("AMMO").size(12.0).strong().color(Color32::WHITE));
        let Some(gun) = self.t.turrets.get(l.turret).and_then(|t| t.guns.get(l.gun)) else { return };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 10.0);
            for (k, sh) in gun.shells.iter().enumerate() {
                let (rect, resp) = ui.allocate_exact_size(vec2(128.0, 56.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, l.shell == k, sh.kind_short()));
                let on = l.shell == k;
                let p = ui.painter();
                let fill = if on { Color32::from_rgb(52, 58, 64) } else { DARK };
                p.rect_filled(rect, CornerRadius::same(4), if resp.hovered() { fill.gamma_multiply(1.3) } else { fill });
                if on {
                    p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(2.0, ORANGE), StrokeKind::Inside);
                }
                if let Some(t) = self.icons.shell(ui.ctx(), &sh.icon, 48.0) {
                    let r = Rect::from_min_size(rect.min + vec2(4.0, 4.0), Vec2::splat(48.0));
                    p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                let x = rect.left() + 58.0;
                p.text(pos2(x, rect.top() + 10.0), Align2::LEFT_TOP, sh.kind_short(), FontId::proportional(14.0), Color32::WHITE);
                let sub = format!("{:.0} mm", sh.pen_near);
                p.text(pos2(x, rect.top() + 29.0), Align2::LEFT_TOP, sub, FontId::proportional(12.5), Color32::from_gray(180));
                let resp = resp.on_hover_text(format!("{}\n{:.0} damage", sh.name, sh.damage));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    l.shell = k;
                }
            }
        });
    }

    fn find(&self, f: &Focus) -> Option<&Item> {
        let c = &self.db.catalog;
        match f {
            Focus::Device { lvl, cat, opt } => {
                c.devices.get(c.preset_for(self.t)?.get(*lvl)?.get(*cat)?.get(*opt as usize - 1)?)
            }
            Focus::Provision(k) => c.provisions.iter().find(|p| &p.key == k),
            Focus::Consumable(k) => c.consumables.iter().find(|p| &p.key == k),
        }
    }

    /// The hovered item, or the guide when the mouse is elsewhere.
    fn panel(&mut self, ui: &mut Ui, loadout: Loadout, setup: &mut Setup, focus: Option<&Focus>, goal: &mut Goal, auto_fit: &mut bool) {
        egui::Frame::new().fill(PANEL).corner_radius(6).inner_margin(14.0).show(ui, |ui| {
            // a steady height, so the page below doesn't jump while hovering
            ui.set_min_size(vec2(ui.available_width(), 262.0));
            ui.spacing_mut().item_spacing.y = 6.0;
            let found = focus.and_then(|f| self.find(f).cloned().map(|i| (f, i)));
            let Some((f, it)) = found else {
                self.guide(ui, setup, goal, auto_fit);
                return;
            };
            ui.horizontal(|ui| {
                if let Some(tex) = self.icon(ui, &it, 44.0) {
                    ui.image((tex.id(), Vec2::splat(44.0)));
                }
                ui.add(egui::Label::new(RichText::new(&it.name).size(18.0).color(Color32::WHITE)).wrap());
            });
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.spacing_mut().interact_size.y = 16.0;
            let desc: Vec<&str> = it.text(self.t.class).lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            ui.add(egui::Label::new(RichText::new(desc.join("\n")).size(13.5).color(Color32::from_gray(175))).wrap());
            // the equipment that changes consumables counts, as in the garage
            let m = self.db.catalog.build(self.t, setup);
            let times: Vec<String> = [("Lasts", it.duration.map(|v| v * m.duration_f)), ("Cooldown", it.cooldown.map(|v| (v / m.cooldown_speed).floor()))]
                .iter()
                .filter_map(|(n, v)| v.map(|v| format!("{n} {v:.0} s")))
                .collect();
            if !times.is_empty() {
                ui.label(RichText::new(times.join("   ")).size(13.5));
            }
            if let Some((ours, why)) = self.advice(f, &it) {
                let text = if ours { format!("★ Best pick. {why}") } else { why };
                ui.add(egui::Label::new(RichText::new(text).size(13.5).color(ORANGE)).wrap());
            }
            ui.separator();
            let changes = self.changes(loadout, setup, f);
            if changes.is_empty() {
                ui.weak("No change to the stats this app shows.");
            }
            for c in changes {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(c.label).size(13.5).color(Color32::from_gray(200)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(c.value).size(13.5).strong().color(Color32::WHITE));
                        let col = match c.good {
                            Some(true) => GREEN,
                            Some(false) => RED,
                            None => Color32::from_gray(170),
                        };
                        let (r, _) = ui.allocate_exact_size(vec2(9.0, 8.0), Sense::hover());
                        let tri = if c.up {
                            vec![r.left_bottom(), r.center_top(), r.right_bottom()]
                        } else {
                            vec![r.left_top(), r.right_top(), r.center_bottom()]
                        };
                        ui.painter().add(egui::Shape::convex_polygon(tri, col, Stroke::NONE));
                        ui.label(RichText::new(c.delta).size(13.5).color(col));
                    });
                });
            }
        });
    }

    /// Why the guide picks this item, or what it takes in the same slot instead.
    fn advice(&self, f: &Focus, it: &Item) -> Option<(bool, String)> {
        let plan = self.plan?;
        let picked = match f {
            Focus::Device { lvl, cat, opt } => {
                let best = plan.setup.equipment[*lvl][*cat];
                if best != 0 && best != *opt {
                    let other = self.find(&Focus::Device { lvl: *lvl, cat: *cat, opt: best })?;
                    return Some((false, format!("Better here: {}. {}", other.name, plan.why.get(&other.key)?)));
                }
                best == *opt
            }
            Focus::Provision(k) => plan.setup.provisions.contains(k),
            Focus::Consumable(k) => plan.setup.consumables.contains(k),
        };
        if picked { Some((true, plan.why.get(&it.key)?.clone())) } else { None }
    }

    fn guide(&mut self, ui: &mut Ui, setup: &mut Setup, goal: &mut Goal, auto_fit: &mut bool) {
        let Some(plan) = self.plan else {
            ui.weak("No guide for this tank.");
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(plan.role).size(17.0).color(Color32::WHITE));
            ui.add_space(6.0);
            for g in Goal::ALL {
                ui.selectable_value(goal, g, g.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            let fitted = same(setup, &plan.setup);
            let text = RichText::new(if fitted { "Best setup fitted" } else { "★ Fit best setup" }).color(Color32::BLACK);
            if ui.add_enabled(!fitted, egui::Button::new(text).fill(ORANGE)).clicked() {
                *setup = plan.setup.clone();
            }
            ui.checkbox(auto_fit, "Fit it on every tank I open");
        });
        ui.separator();
        let line = |ui: &mut Ui, head: &str, col: Color32, items: &[String]| {
            if !items.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.label(RichText::new(head).size(13.5).color(col));
                    ui.label(RichText::new(items.join(", ")).size(13.5));
                });
            }
        };
        line(ui, "Good for its class:", GREEN, &plan.good);
        line(ui, "Weak for its class:", RED, &plan.bad);
        ui.spacing_mut().item_spacing.y = 3.0;
        for tip in &plan.tips {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(RichText::new("•").size(13.5).color(ORANGE));
                ui.add(egui::Label::new(RichText::new(tip).size(13.5).color(Color32::from_gray(205))).wrap());
            });
        }
    }

    /// Stats with the item fitted, against the same setup without it.
    fn changes(&self, loadout: Loadout, setup: &Setup, f: &Focus) -> Vec<Change> {
        let (mut with, mut without) = (setup.clone(), setup.clone());
        match f {
            Focus::Device { lvl, cat, opt } => {
                with.equipment[*lvl][*cat] = *opt;
                without.equipment[*lvl][*cat] = 0;
            }
            Focus::Provision(k) => {
                without.provisions.retain(|x| x != k);
                with.provisions = without.provisions.clone();
                with.provisions.push(k.clone());
            }
            Focus::Consumable(k) => {
                without.consumables.retain(|x| x != k);
                with.consumables = without.consumables.clone();
                with.consumables.push(k.clone());
            }
        }
        let calc = |s: &Setup, l: Loadout| {
            let m = self.db.catalog.build(self.t, s);
            self.t.stats(l, &m).map(|s| rows::rows(self.t, &s)).unwrap_or_default()
        };
        // shell numbers for every shell the gun has, not just the picked one
        let shells = self.t.turrets.get(loadout.turret).and_then(|t| t.guns.get(loadout.gun)).map_or(&[][..], |g| &g.shells);
        let mut out = vec![];
        for (id, what) in [("pen", "penetration"), ("pen300", "penetration at 300 m"), ("damage", "damage"), ("velocity", "velocity")] {
            // the 300 m number moves along with the normal one, so it's only news on its own
            if id == "pen300" && !out.is_empty() {
                continue;
            }
            for (k, sh) in shells.iter().enumerate() {
                let l = Loadout { shell: k, ..loadout };
                let find = |s: &Setup| calc(s, l).into_iter().find(|r| r.id == id);
                if let (Some(a), Some(b)) = (find(&without), find(&with)) {
                    out.extend(change(&b, a.value, format!("{} {what}", sh.kind_short())));
                }
            }
        }
        let before = calc(&without, loadout);
        let rest = calc(&with, loadout)
            .into_iter()
            .filter(|r| !["pen", "damage", "velocity"].contains(&r.id))
            // the per-terrain rows repeat a change already listed
            .filter(|r| !["pw_", "trav_med", "trav_soft", "terr_", "pen50", "pen100", "pen200", "pen300"].iter().any(|p| r.id.starts_with(p)))
            .filter_map(|r| {
                let old = before.iter().find(|b| b.id == r.id)?.value;
                change(&r, old, r.label.trim().trim_start_matches("+ ").to_string())
            });
        out.extend(rest);
        out
    }
}

/// The step from `old` to the row's value, if it shows at the row's precision.
fn change(r: &Row, old: f64, label: String) -> Option<Change> {
    let d = r.value - old;
    let delta = format!("{:.*}", r.decimals, d.abs());
    if delta.parse::<f64>().ok()? == 0.0 {
        return None;
    }
    let good = match r.better {
        Better::Higher => Some(d > 0.0),
        Better::Lower => Some(d < 0.0),
        Better::Neither => None,
    };
    Some(Change { label, value: r.text(), delta, up: d > 0.0, good })
}

/// Same items, whatever order they were clicked in.
fn same(a: &Setup, b: &Setup) -> bool {
    let sorted = |v: &[String]| {
        let mut v = v.to_vec();
        v.sort();
        v
    };
    a.equipment == b.equipment && sorted(&a.provisions) == sorted(&b.provisions) && sorted(&a.consumables) == sorted(&b.consumables)
}

struct Change {
    label: String,
    value: String,
    delta: String,
    up: bool,
    good: Option<bool>,
}

/// Small drawn marks for the three equipment columns.
fn category_mark(ui: &Ui, c: egui::Pos2, kind: usize) {
    let p = ui.painter();
    let s = Stroke::new(1.5, Color32::from_gray(215));
    match kind {
        0 => {
            p.circle_stroke(c, 5.0, s);
            for d in [vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)] {
                p.line_segment([c + d * 3.0, c + d * 8.0], s);
            }
        }
        1 => {
            let pts = [(-5.0, -6.0), (5.0, -6.0), (5.0, 1.5), (0.0, 7.0), (-5.0, 1.5)];
            p.add(egui::Shape::closed_line(pts.iter().map(|(x, y)| c + vec2(*x, *y)).collect(), s));
        }
        _ => {
            p.circle_stroke(c, 6.5, s);
            p.line_segment([c + vec2(-1.5, 2.0), c + vec2(3.0, -3.0)], s);
            p.circle_filled(c + vec2(-1.5, 2.0), 1.8, s.color);
        }
    }
}

/// The skills a tank gets in special modes, as a card next to its modules.
pub fn skill_card(ui: &mut Ui, db: &Db, t: &Tank, icons: &mut Icons, width: f32) {
    let skills = db.catalog.skills_of(t);
    if skills.is_empty() {
        return;
    }
    let (rect, _) = ui.allocate_exact_size(vec2(width, 54.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(4), PANEL);
    let mut ui = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 3.0))).layout(egui::Layout::left_to_right(egui::Align::Min)),
    );
    ui.spacing_mut().item_spacing = vec2(6.0, 1.0);
    for (_, mode) in crate::mods::MODES {
        let mine: Vec<&Item> = skills.iter().filter(|s| s.0 == mode).map(|s| s.1).collect();
        if mine.is_empty() {
            continue;
        }
        ui.vertical(|ui| {
            ui.set_width(100.0);
            ui.label(RichText::new(mode).small().weak());
            ui.horizontal(|ui| {
                for s in mine {
                    let r = match icons.item(ui.ctx(), &s.icon, 32.0) {
                        Some(tex) => ui.image((tex.id(), Vec2::splat(32.0))),
                        None => ui.label(RichText::new(&s.name).size(12.5)),
                    };
                    r.on_hover_ui(|ui| {
                        ui.set_max_width(320.0);
                        ui.label(RichText::new(&s.name).size(15.0).color(Color32::WHITE));
                        ui.label(s.description.trim());
                    });
                }
            });
        });
    }
}

/// The tank's special mechanics in one line: icon and name, the text on hover.
pub fn mechanics(ui: &mut Ui, db: &Db, t: &Tank, l: Loadout, icons: &mut Icons) {
    let mine: Vec<_> = db.catalog.mechanics.iter().filter(|m| t.mechanics.contains(&m.key)).collect();
    if mine.is_empty() {
        return;
    }
    ui.add_space(18.0);
    ui.label(RichText::new("MECHANICS").size(12.0).strong().color(Color32::WHITE));
    for m in mine {
        let text = RichText::new(&m.name).size(13.0).color(MINT);
        let button = match icons.picture(ui.ctx(), &m.icon, 18.0) {
            Some(tex) => egui::Button::image_and_text((tex.id(), Vec2::splat(18.0)), text),
            None => egui::Button::new(text),
        };
        ui.add(button.fill(Color32::from_rgb(30, 48, 48)).sense(Sense::hover())).on_hover_ui(|ui| {
            ui.set_max_width(340.0);
            ui.label(RichText::new(&m.name).size(15.0).color(Color32::WHITE));
            if m.key == "TrayShell" {
                // the game's file has no text for it, but it has the numbers, per gun
                let mounted = t.turrets.get(l.turret).and_then(|t| t.guns.get(l.gun)).filter(|g| g.assault.is_some());
                let gun = mounted.or_else(|| t.turrets.iter().flat_map(|t| &t.guns).find(|g| g.assault.is_some()));
                if let Some((g, a)) = gun.and_then(|g| Some((g, g.assault.as_ref()?))) {
                    ui.label(a.text(&g.shells));
                    if mounted.is_none() {
                        ui.colored_label(ORANGE, format!("Only with the {}, which isn't mounted now.", g.name));
                    }
                }
            } else if !m.description.is_empty() {
                ui.label(&m.description);
            }
        });
    }
}

// the ammo rack has a 27% chance to take damage.
// the ammo rack is a liar and so is 27%.
/// Which modules and crew a tank has, how tough they are and how often a shell
/// passing through one damages it. The client files hold no positions for them.
pub fn internals(ui: &mut Ui, db: &Db, t: &Tank, l: Loadout) {
    let (Some(tu), Some(en), Some(ch)) = (t.turrets.get(l.turret), t.engines.get(l.engine), t.chassis.get(l.chassis)) else { return };
    let Some(gun) = tu.guns.get(l.gun) else { return };
    ui.label(RichText::new("MODULES AND CREW").size(12.0).strong().color(Color32::WHITE));
    egui::Grid::new("internals").num_columns(3).striped(true).spacing([14.0, 5.0]).show(ui, |ui| {
        ui.label("");
        ui.weak("HP");
        ui.weak("Chance");
        ui.end_row();
        let mut line = |name: &str, hp: f64, key: &str| {
            ui.label(name);
            ui.label(if hp > 0.0 { format!("{hp:.0}") } else { "-".into() });
            ui.label(db.catalog.hit_chance.get(key).map(|c| format!("{:.0}%", c * 100.0)).unwrap_or("-".into()));
            ui.end_row();
        };
        line("Ammo rack", t.ammo_hp, "ammoBay");
        line("Engine", en.hp, "engine");
        line("Fuel tank", t.fuel_hp, "fuelTank");
        line("Gun", gun.hp, "gun");
        line("Turret ring", tu.rotator_hp, "turretRotator");
        line("Observation device", tu.optics_hp, "surveyingDevice");
        line("Tracks", ch.hp, "leftTrack");
        for c in &t.crew {
            let key = match c.split(' ').next().unwrap_or("") {
                "Commander" => "commander",
                "Driver" => "driver",
                "Gunner" => "gunner_1",
                "Loader" => "loader_1",
                _ => "",
            };
            line(c, 0.0, key);
        }
    });
    ui.add_space(6.0);
    ui.add(egui::Label::new(RichText::new("Chance = damage chance for a shell that passes through it. Where each one sits isn't in the game's files, so they can't be drawn on the model.").size(12.0).weak()).wrap());
    ui.add_space(6.0);
    ui.hyperlink_to("Module locations on WoTInspector", "https://armor.wotinspector.com/").on_hover_text("Opens in your browser. Their own data, not from the game's files. Search for the tank there.");
    ui.hyperlink_to("Module view on BlitzKit", blitzkit_page(db, t)).on_hover_text("Opens in your browser. Open Modules there. Their positions come from Reforged, so tanks it didn't have get a sign instead.");
}

/// The tank's page on BlitzKit, or their list when two tanks share its name.
fn blitzkit_page(db: &Db, t: &Tank) -> String {
    let slug = slug(&t.name);
    let alone = db.tanks.iter().filter(|o| self::slug(&o.name) == slug).count() == 1;
    if alone && !slug.is_empty() { format!("https://blitzkit.app/tanks/{slug}/") } else { "https://blitzkit.app/tanks/".into() }
}

/// "Bat.-Châtillon 25 t" -> "bat-chatillon-25-t", "" when a letter isn't known.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        let plain = match c {
            'a'..='z' | '0'..='9' => c,
            'à'..='å' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'è'..='ë' | 'ę' | 'ě' => 'e',
            'ì'..='ï' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' => 'n',
            'ò'..='ö' | 'ø' => 'o',
            'ś' | 'š' => 's',
            'ù'..='ü' | 'ů' => 'u',
            'ý' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c if c.is_ascii() || c.is_whitespace() => '-',
            _ => return String::new(),
        };
        if plain != '-' || !(out.is_empty() || out.ends_with('-')) {
            out.push(plain);
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Dark garage colours for the whole app.
pub fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles.insert(egui::TextStyle::Small, FontId::proportional(12.0));
        s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.0));
        s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.0));
        let v = &mut s.visuals;
        v.panel_fill = Color32::from_rgb(36, 41, 47);
        v.window_fill = PANEL;
        v.extreme_bg_color = DARK;
        v.faint_bg_color = Color32::from_white_alpha(7);
        v.weak_text_color = Some(Color32::from_rgb(156, 163, 170));
        v.override_text_color = None;
        v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(214);
        v.widgets.noninteractive.bg_stroke.color = Color32::from_white_alpha(22);
        v.widgets.inactive.weak_bg_fill = Color32::from_rgb(56, 63, 70);
        v.widgets.inactive.fg_stroke.color = Color32::from_gray(222);
        v.selection.bg_fill = Color32::from_rgb(150, 92, 0);
        v.selection.stroke.color = Color32::WHITE;
        v.hyperlink_color = ORANGE;
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_slots_drop_the_oldest() {
        let mut l = vec![];
        for k in ["a", "b", "c", "d"] {
            toggle(&mut l, k, 3);
        }
        assert_eq!(l, ["b", "c", "d"]);
        toggle(&mut l, "c", 3);
        assert_eq!(l, ["b", "d"]);
        toggle(&mut l, "x", 0);
        assert_eq!(l.len(), 2);
    }
}
