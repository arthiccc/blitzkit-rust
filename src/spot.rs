//! How far away the enemy spots you: a map with your tank on it, against the tanks
//! you really meet at that tier.
//!
//! The formula isn't in the game files. It comes from the Blitz community
//! (wikiwiki.jp/wotblitz), as does the rule that a bush more than 15 m away, one that
//! looks opaque, keeps hiding you after a shot. What a bush is worth isn't known
//! exactly: WotInspector counts a usual one as 50%, so that's where the slider starts.

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, RichText, Sense, Stroke, Ui};

use crate::data::{roman, Class, Db, Stats, Tank};
use crate::icons::Icons;
use crate::maps::{Canvas, Map};
use crate::mods::Mods;

// 50 m. through walls. through buildings. through the power of friendship.
// at this range concealment is just a word you say to feel better.
/// Closer than this, tanks always see each other.
pub const ALWAYS: f64 = 50.0;

/// How far away a tank with this camo is spotted by someone with this view range.
pub fn distance(view: f64, camo: f64) -> f64 {
    if view <= ALWAYS {
        return ALWAYS;
    }
    ALWAYS + (view - ALWAYS) * (1.0 - camo.clamp(0.0, 1.0))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Gear {
    Stock,
    Optics,
    Full,
}

const GEAR: [(Gear, &str, &str); 3] = [
    (Gear::Stock, "Stock", "No equipment or food"),
    (Gear::Optics, "Optics", "Improved Optics"),
    (Gear::Full, "Optics + food", "Improved Optics, Improved Ventilation and the big food"),
];

fn mods(db: &Db, gear: Gear) -> Mods {
    let mut m = Mods::default();
    if gear != Gear::Stock {
        if let Some(d) = db.catalog.devices.get("coatedOptics") {
            d.apply(&mut m);
        }
    }
    if gear == Gear::Full {
        if let Some(d) = db.catalog.devices.get("improvedVentilation") {
            d.apply(&mut m);
        }
        // every nation has its own food, all with the same numbers
        let food = db.catalog.provisions.iter().filter(|p| p.script == "Stimulator");
        if let Some(p) = food.max_by(|a, b| a.vals.get("crewLevelIncrease").unwrap_or(&0.0).total_cmp(b.vals.get("crewLevelIncrease").unwrap_or(&0.0))) {
            p.apply(&mut m);
        }
    }
    m
}

/// Average view range of the tanks in these tiers, and how many there are.
fn enemy_view(db: &Db, tiers: [u32; 2], class: Option<Class>, gear: Gear) -> Option<(f64, usize)> {
    let m = mods(db, gear);
    let views: Vec<f64> = db
        .tanks
        .iter()
        .filter(|t| !t.hidden && tiers.contains(&t.tier) && class.is_none_or(|c| t.class == c))
        .filter_map(|t| t.stats(t.top_loadout(), &m).map(|s| s.view_range))
        .collect();
    (!views.is_empty()).then(|| (views.iter().sum::<f64>() / views.len() as f64, views.len()))
}

/// The two pairs of tiers a tank can be matched in, the harder one first.
fn battles(tier: u32) -> Vec<[u32; 2]> {
    let up = (tier < 10).then(|| [tier, tier + 1]);
    let down = (tier > 1).then(|| [tier - 1, tier]);
    up.into_iter().chain(down).collect()
}

pub struct Spot {
    /// none picked yet: the first one with a picture
    map: Option<usize>,
    /// the tank's place on the map, in metres from its center
    at: Option<[f32; 2]>,
    /// meet lower tiers instead of higher ones
    lower: bool,
    class: Option<Class>,
    gear: Gear,
    /// typed in by the user, instead of the average
    own: Option<f64>,
    /// what an opaque bush adds, in percent
    bush: f64,
    /// which camo paint is on: 0 for none, then weakest to strongest
    paint: usize,
    /// level of the Camouflage crew skill, 0 to 7
    skill: u32,
}

impl Default for Spot {
    fn default() -> Self {
        Spot { map: None, at: None, lower: false, class: None, gear: Gear::Optics, own: None, bush: 50.0, paint: 1, skill: 7 }
    }
}

const HIDDEN: Color32 = Color32::from_rgb(86, 214, 92);
const STILL: Color32 = Color32::from_rgb(110, 180, 255);
const FIRED_BUSH: Color32 = Color32::from_rgb(255, 190, 60);
// the color of regret
const FIRED: Color32 = Color32::from_rgb(240, 84, 72);

/// (name, distance, color of its circle, explanation)
type Line = (&'static str, f64, Option<Color32>, &'static str);

/// How well the tank hides, from 0 to 1.
#[derive(Clone, Copy)]
struct Camo {
    still: f64,
    moving: f64,
    /// what's left of it after a shot, as a factor
    fired: f64,
}

/// The skill multiplies the tank's own camo, then the net and the paint are added
/// (measured by the Blitz community; the garage adds the skill up wrong). A shot
/// takes the same share of all of it.
fn camo(s: &Stats, net: [f64; 2], skill: f64, paint: f64) -> Camo {
    let total = |all: f64, net: f64| (all - net) * (1.0 + skill) + net + paint;
    Camo { still: total(s.camo_still, net[0]), moving: total(s.camo_moving, net[1]), fired: s.gun.invis_at_shot }
}

fn lines(c: Camo, view: f64, bush: f64) -> [Line; 5] {
    [
        ("Still, behind a bush", distance(view, c.still + bush), Some(HIDDEN), "You haven't fired and a bush covers the whole tank."),
        ("Still, in the open", distance(view, c.still), Some(STILL), "You haven't fired and nothing covers you."),
        ("Driving, in the open", distance(view, c.moving), None, "You're moving and nothing covers you."),
        ("Fired, opaque bush", distance(view, c.still * c.fired + bush), Some(FIRED_BUSH), "Back up until the bush in front turns opaque (about 15 m), then fire. It keeps hiding you, only your tank's own camo drops."),
        ("Fired, see-through bush or none", distance(view, c.still * c.fired), Some(FIRED), "A bush you can see through stops hiding you when you fire, so it's the same as having none."),
    ]
}

impl Spot {
    /// The paint and skill level, to remember them.
    pub fn saved(&self) -> String {
        format!("{} {}", self.paint, self.skill)
    }

    pub fn load(saved: Option<String>) -> Self {
        let mut s = Spot::default();
        if let Some((paint, skill)) = saved.as_deref().and_then(|v| v.split_once(' ')) {
            s.paint = paint.parse().unwrap_or(s.paint).min(9);
            s.skill = skill.parse().unwrap_or(s.skill).min(7);
        }
        s
    }

    pub fn show(&mut self, ui: &mut Ui, db: &Db, t: &Tank, s: &Stats, m: &Mods, icons: &mut Icons) {
        ui.label(RichText::new("HOW FAR THEY SPOT YOU").size(12.0).strong().color(Color32::WHITE));
        let tiers = battles(t.tier);
        let pair = if self.lower { tiers.last() } else { tiers.first() }.copied().unwrap_or([t.tier; 2]);
        let average = enemy_view(db, pair, self.class, self.gear);
        let view = self.own.or(average.map(|a| a.0)).unwrap_or(250.0);
        let class = t.class.game_tag();
        let paints = db.catalog.paints.get(class).map(Vec::as_slice).unwrap_or(&[]);
        let paint = self.paint.checked_sub(1).and_then(|k| paints.get(k.min(paints.len().saturating_sub(1)))).copied().unwrap_or(0.0);
        let net = [m.camo_still_add(class), m.camo_moving_add(class)];
        let camo = camo(s, net, self.skill as f64 * db.catalog.camo_skill, paint);
        let lines = lines(camo, view, self.bush / 100.0);

        const SIDE: f32 = 430.0;
        let width = ui.available_width();
        let wide = width >= 760.0;
        let size = if wide { 400.0 } else { width.min(400.0) };
        // room for the map pictures next to the numbers, or else they go under them
        let beside = width - size - SIDE - 40.0 >= 480.0;
        if wide {
            ui.horizontal_top(|ui| {
                self.map(ui, db, icons, &lines, size);
                ui.add_space(12.0);
                ui.vertical(|ui| {
                    ui.set_max_width(SIDE.min(width - size - 24.0));
                    self.side(ui, &tiers, pair, average, view, &lines, paints, db.catalog.camo_skill);
                });
                if beside {
                    ui.add_space(12.0);
                    ui.vertical(|ui| self.pick_map(ui, db, icons));
                }
            });
        } else {
            self.map(ui, db, icons, &lines, size);
            self.side(ui, &tiers, pair, average, view, &lines, paints, db.catalog.camo_skill);
        }
        if !beside {
            ui.add_space(4.0);
            self.pick_map(ui, db, icons);
        }
    }

    /// Every map as a small picture to click.
    fn pick_map(&mut self, ui: &mut Ui, db: &Db, icons: &mut Icons) {
        const TILE: f32 = 78.0;
        let mut fresh = 0;
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.horizontal_wrapped(|ui| {
            for (k, m) in db.maps.iter().enumerate().filter(|(_, m)| !m.is_part()) {
                let (rect, r) = ui.allocate_exact_size(vec2(TILE, TILE), Sense::click());
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                p.rect_filled(rect, 4.0, Color32::from_rgb(24, 30, 34));
                // two new pictures a frame, so opening a tank doesn't stutter
                if icons.has_minimap(&m.key) || fresh < 2 {
                    fresh += !icons.has_minimap(&m.key) as u32;
                    if let Some(t) = icons.minimap(ui.ctx(), &m.key) {
                        let on = r.hovered() || self.map == Some(k);
                        let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                        p.image(t.id(), rect, uv, Color32::from_gray(if on { 255 } else { 170 }));
                    }
                } else {
                    ui.ctx().request_repaint();
                }
                let g = p.layout(m.name.clone(), FontId::proportional(11.0), Color32::WHITE, TILE - 6.0);
                let strip = egui::Rect::from_min_max(pos2(rect.left(), rect.bottom() - g.size().y - 4.0), rect.max);
                p.rect_filled(strip, 0.0, Color32::from_black_alpha(170));
                p.galley(strip.min + vec2(3.0, 2.0), g, Color32::WHITE);
                if self.map == Some(k) {
                    p.rect_stroke(rect, 4.0, Stroke::new(2.0, FIRED_BUSH), egui::StrokeKind::Inside);
                }
                if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    self.map = Some(k);
                }
            }
        });
    }

    fn map(&mut self, ui: &mut Ui, db: &Db, icons: &mut Icons, lines: &[Line; 5], size: f32) {
        let map = *self.map.get_or_insert_with(|| {
            // Ghost Factory, or whatever has a picture
            let mut order: Vec<usize> = (0..db.maps.len()).collect();
            order.sort_by_key(|k| db.maps[*k].key != "plant");
            order.into_iter().find(|k| icons.minimap(ui.ctx(), &db.maps[*k].key).is_some()).unwrap_or(0)
        });
        let m: Option<&Map> = db.maps.get(map);
        let key = m.map(|m| m.key.as_str()).unwrap_or("");
        let picture = icons.minimap(ui.ctx(), key);
        let (rect, r) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
        let c = Canvas::new(rect, key);
        c.background(ui, picture.as_ref());

        let half = Map::half(key);
        let place = |p: egui::Pos2| {
            let k = 2.0 * half / size;
            [((p.x - rect.center().x) * k).clamp(-half, half), ((rect.center().y - p.y) * k).clamp(-half, half)]
        };
        let moving = r.dragged() || r.clicked();
        if let (true, Some(p)) = (moving, r.interact_pointer_pos()) {
            self.at = Some(place(p));
        }
        let at = self.at.unwrap_or([-half * 0.55, -half * 0.55]);
        let me = c.at(at[0], at[1]);
        let px = |d: f64| d as f32 * size / 2.0 / half;

        let p = ui.painter().with_clip_rect(rect);
        let mut circles: Vec<&Line> = lines.iter().filter(|l| l.2.is_some()).collect();
        circles.sort_by(|a, b| b.1.total_cmp(&a.1));
        for l in circles {
            let color = l.2.unwrap_or_default();
            p.circle(me, px(l.1), color.gamma_multiply(0.05), Stroke::new(2.0, color));
        }
        p.circle(me, 5.0, Color32::WHITE, Stroke::new(2.0, Color32::BLACK));

        // the mouse is an enemy
        if let (false, Some(q)) = (moving, r.hover_pos()) {
            let [x, z] = place(q);
            let d = (x - at[0]).hypot(z - at[1]) as f64;
            p.line_segment([me, q], Stroke::new(1.0, Color32::from_white_alpha(140)));
            p.circle(q, 5.0, FIRED, Stroke::new(2.0, Color32::BLACK));
            let text = format!("{d:.0} m\n{}", verdict(d, lines));
            let g = p.layout_no_wrap(text, FontId::proportional(13.0), Color32::WHITE);
            let mut min = q + vec2(12.0, 12.0);
            min.x = min.x.min(rect.right() - g.size().x - 10.0).max(rect.left() + 6.0);
            if min.y + g.size().y + 8.0 > rect.bottom() {
                min.y = q.y - g.size().y - 14.0;
            }
            p.rect_filled(egui::Rect::from_min_size(min, g.size()).expand(5.0), 4.0, Color32::from_black_alpha(215));
            p.galley(min, g, Color32::WHITE);
        } else if self.at.is_none() {
            let at = pos2(rect.center().x, rect.bottom() - 12.0);
            p.text(at + vec2(1.0, 1.0), Align2::CENTER_BOTTOM, "Drag your tank. Your mouse is the enemy.", FontId::proportional(13.0), Color32::BLACK);
            p.text(at, Align2::CENTER_BOTTOM, "Drag your tank. Your mouse is the enemy.", FontId::proportional(13.0), Color32::WHITE);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn side(&mut self, ui: &mut Ui, tiers: &[[u32; 2]], pair: [u32; 2], average: Option<(f64, usize)>, view: f64, lines: &[Line; 5], paints: &[f64], per_level: f64) {
        egui::Grid::new("spotted").spacing([14.0, 6.0]).show(ui, |ui| {
            for (name, d, color, tip) in lines {
                ui.horizontal(|ui| {
                    let (dot, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                    if let Some(c) = color {
                        ui.painter().circle_filled(dot.center(), 5.0, *c);
                    }
                    ui.label(*name).on_hover_text(*tip);
                });
                ui.label(RichText::new(format!("{d:.0} m")).strong().size(16.0)).on_hover_text(*tip);
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(advice(lines)).color(Color32::WHITE)).wrap());
        ui.add_space(8.0);

        ui.horizontal_wrapped(|ui| {
            ui.label("Your camouflage").on_hover_text("The one you put on the tank. The game shows its number: +% to concealment. Some give nothing.");
            let picked = self.paint.min(paints.len());
            if ui.selectable_label(picked == 0, "None").clicked() {
                self.paint = 0;
            }
            for (k, v) in paints.iter().enumerate() {
                if ui.selectable_label(picked == k + 1, format!("+{:.0}%", v * 100.0)).clicked() {
                    self.paint = k + 1;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Camouflage crew skill").on_hover_text(format!("The crew skill. Each level makes the tank's own concealment {:.0}% better.", per_level * 100.0));
            ui.add(egui::Slider::new(&mut self.skill, 0..=7));
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Battle");
            for (k, p) in tiers.iter().enumerate() {
                let name = format!("{}-{}", roman(p[0]), roman(p[1]));
                if ui.selectable_label(*p == pair, name).clicked() {
                    self.lower = k > 0;
                    self.own = None;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Enemy");
            let mut pick = |ui: &mut Ui, c: Option<Class>, name: &str| {
                if ui.selectable_label(self.class == c, name).clicked() {
                    self.class = c;
                    self.own = None;
                }
            };
            pick(ui, None, "Average");
            for c in Class::ALL {
                pick(ui, Some(c), c.label());
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("With");
            for (g, name, tip) in GEAR {
                if ui.selectable_label(self.gear == g, name).on_hover_text(tip).clicked() {
                    self.gear = g;
                    self.own = None;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Their view range");
            let mut v = view.round();
            if ui.add(egui::DragValue::new(&mut v).range(100.0..=500.0).speed(1.0).suffix(" m")).changed() {
                self.own = Some(v);
            }
            match (self.own, average) {
                (Some(_), _) => {
                    if ui.small_button("Reset").clicked() {
                        self.own = None;
                    }
                }
                (None, Some((_, n))) => {
                    ui.label(RichText::new(format!("average of {n} tanks")).weak());
                }
                _ => {}
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Bush").on_hover_text("How much camo the bush adds. The game doesn't say, and bushes differ. 50% is what WotInspector counts for a usual one.");
            ui.add(egui::Slider::new(&mut self.bush, 0.0..=80.0).suffix("%").fixed_decimals(0));
            ui.label(RichText::new("estimate").weak());
        });
        ui.add_space(4.0);
        let note = "Your Camouflage Net counts too, pick it above. Closer than 50 m they always see you.";
        ui.add(egui::Label::new(RichText::new(note).weak().small()).wrap());
    }
}

// your honor, my client was in a bush
// (the bush was see-through, your honor)
/// What an enemy at this distance sees.
fn verdict(d: f64, l: &[Line; 5]) -> &'static str {
    let [hidden, still, _, bush, fired] = [l[0].1, l[1].1, l[2].1, l[3].1, l[4].1];
    if d <= ALWAYS {
        "Always sees you"
    } else if d <= hidden {
        "Sees you even behind a bush"
    } else if d <= bush && d <= still {
        "Doesn't see you behind a bush until you fire"
    } else if d <= still {
        "Sees you in the open, not behind an opaque bush"
    } else if d <= bush || d <= fired {
        "Sees you only if you fire without an opaque bush"
    } else {
        "Can't see you, even when you fire"
    }
}

fn advice(l: &[Line; 5]) -> String {
    let (still, bush, fired) = (l[1].1, l[3].1, l[4].1);
    let lost = fired - still;
    let saved = fired - bush;
    let mut text = format!("Fire in the open and they spot you from {lost:.0} m further away.");
    if saved >= 5.0 {
        text += &format!(" Fire from an opaque bush and they have to be within {bush:.0} m.");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_known_examples() {
        assert_eq!(distance(250.0, 0.10).round(), 230.0);
        assert_eq!(distance(300.0, 0.60).round(), 150.0);
        // never under 50 m, whatever the bush
        assert_eq!(distance(300.0, 1.4), 50.0);
        assert_eq!(distance(40.0, 0.0), 50.0);
    }

    #[test]
    fn remembers_paint_and_skill() {
        let s = Spot { paint: 2, skill: 7, ..Spot::default() };
        let back = Spot::load(Some(s.saved()));
        assert_eq!((back.paint, back.skill), (2, 7));
        assert_eq!(Spot::load(Some("x 99".into())).skill, 7);
        let new = Spot::load(None);
        assert_eq!((new.paint, new.skill), (1, 7));
    }

    #[test]
    fn paint_and_skill_hide_you() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        assert_eq!(db.catalog.camo_skill, 0.03);
        assert_eq!(db.catalog.paints["lightTank"], vec![0.03]);
        assert_eq!(db.catalog.paints["heavyTank"], vec![0.02]);
        let t = db.tanks.iter().find(|t| t.key.contains("XM551")).unwrap();
        let mut m = Mods::default();
        db.catalog.devices["camouflageNet"].apply(&mut m);
        let s = t.stats(t.top_loadout(), &m).unwrap();
        let net = [m.camo_still_add("lightTank"), m.camo_moving_add("lightTank")];
        // 25.4% x 1.21 + 12% net + 3% paint, the net giving half of that on the move
        let c = camo(&s, net, 0.21, 0.03);
        assert!((c.still - (0.254 * 1.21 + 0.12 + 0.03)).abs() < 1e-9, "{}", c.still);
        assert!((c.moving - (0.254 * 1.21 + 0.06 + 0.03)).abs() < 1e-9, "{}", c.moving);
        for n in ["XM551 Sheridan", "T-100 LT", "Object 268", "E 100"] {
            let Some(t) = db.tanks.iter().find(|t| t.name == n) else { continue };
            let class = t.class.game_tag();
            let bare = t.stats(t.top_loadout(), &Mods::default()).unwrap();
            let net = [m.camo_still_add(class), m.camo_moving_add(class)];
            let netted = t.stats(t.top_loadout(), &m).unwrap();
            let paint = db.catalog.paints[class][0];
            for (what, c) in [
                ("bare", camo(&bare, [0.0; 2], 0.0, 0.0)),
                ("paint", camo(&bare, [0.0; 2], 0.0, paint)),
                ("paint+skill", camo(&bare, [0.0; 2], 0.21, paint)),
                ("paint+skill+net", camo(&netted, net, 0.21, paint)),
            ] {
                println!("ZC {n} {what}: {}", lines(c, 269.0, 0.5).iter().map(|l| format!("{:.0}", l.1)).collect::<Vec<_>>().join(" "));
            }
        }
    }

    #[test]
    fn battles_are_two_tiers() {
        assert_eq!(battles(9), vec![[9, 10], [8, 9]]);
        assert_eq!(battles(10), vec![[9, 10]]);
        assert_eq!(battles(1), vec![[1, 2]]);
    }

    #[test]
    fn enemies_of_the_install() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(std::path::Path::new(&p)).unwrap();
        let avg = |g| enemy_view(&db, [9, 10], None, g).unwrap().0;
        let (stock, optics, full) = (avg(Gear::Stock), avg(Gear::Optics), avg(Gear::Full));
        println!("tier 9-10: {stock:.0} / {optics:.0} / {full:.0} m");
        assert!((240.0..265.0).contains(&stock) && optics > stock * 1.04 && full > optics * 1.03);
        for (name, t) in ["T-100 LT", "Object 268", "E 100"].iter().filter_map(|n| db.tanks.iter().find(|t| t.name == *n).map(|t| (n, t))) {
            let s = t.stats(t.top_loadout(), &Mods::default()).unwrap();
            let l = lines(camo(&s, [0.0; 2], 0.0, 0.0), optics, 0.5);
            println!("{name}: {}", l.iter().map(|l| format!("{} {:.0}", l.0, l.1)).collect::<Vec<_>>().join(", "));
            assert!(l[0].1 <= l[1].1 && l[1].1 <= l[4].1 && l[3].1 < l[4].1);
            // every distance on the way out has a verdict that fits it
            assert_eq!(verdict(400.0, &l), "Can't see you, even when you fire");
            assert_eq!(verdict(30.0, &l), "Always sees you");
        }
    }
}
