#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod armor;
mod data;
mod dava;
mod dvpl;
mod garage;
mod guide;
mod icons;
mod raster;
mod mods;
mod rows;
mod steam;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Color32, RichText};

use data::{Class, Db, Loadout, Tank, nation_label, roman};
use icons::Icons;
use mods::{Mods, Setup};
use rows::{Row, Section};

fn main() -> eframe::Result {
    let mut size = [1280.0, 860.0];
    // debug-only: window size for screenshots, e.g. BLITZKIT_SIZE=1920x1017
    if cfg!(debug_assertions) {
        if let Some((w, h)) = std::env::var("BLITZKIT_SIZE").ok().as_deref().and_then(|s| s.split_once('x')) {
            size = [w.parse().unwrap_or(size[0]), h.parse().unwrap_or(size[1])];
        }
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("BlitzKit Rust")
            .with_inner_size(size)
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("blitzkit-rust", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

const GOLD: Color32 = Color32::from_rgb(255, 200, 92);

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Tankopedia,
    Armor,
    Compare,
}

#[derive(PartialEq, Clone, Copy)]
enum Shop {
    All,
    TechTree,
    Premium,
}

#[derive(PartialEq, Clone, Copy)]
enum Scope {
    TierClass,
    Tier,
    All,
}

struct PeerCache {
    selected: usize,
    scope: Scope,
    values: HashMap<&'static str, Vec<f64>>,
}

struct App {
    path: String,
    db: Option<Db>,
    loading: Option<Receiver<Result<Db, String>>>,
    error: Option<String>,

    search: String,
    tiers: [bool; 12],
    classes: Vec<Class>,
    nation: Option<String>,
    shop: Shop,
    show_hidden: bool,

    selected: Option<usize>,
    loadout: Loadout,
    setup: Setup,
    scope: Scope,
    angle: f32,
    peers: Option<PeerCache>,

    compare: Vec<usize>,
    tab: Tab,
    show_warnings: bool,
    /// debug-only scripted walkthrough used to record the demo video
    tour: Option<Tour>,
    armor: ArmorView,
    icons: Icons,
    focus: Option<garage::Focus>,
    guide: GuideState,
}

/// The guide for the open tank, redone when the tank, its modules or the goal change.
struct GuideState {
    goal: guide::Goal,
    /// fit the best setup on every tank that gets opened
    auto_fit: bool,
    key: Option<(usize, [usize; 4], guide::Goal)>,
    plan: Option<guide::Plan>,
    fitted_for: Option<(usize, [usize; 4], guide::Goal)>,
}

struct ArmorView {
    /// collision meshes per tank index, loaded on first view
    raw: HashMap<usize, Result<armor::RawModel, String>>,
    cam: Option<raster::Camera>,
    cam_for: Option<usize>,
    mode: raster::ColorMode,
    show_spaced: bool,
    frame: Option<raster::Frame>,
    texture: Option<egui::TextureHandle>,
    /// what the current frame was drawn for
    drawn: String,
    plates: Vec<armor::Plate>,
}

struct Tour {
    start: Option<f64>,
    done: usize,
    scroll: Option<f32>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        garage::theme(&cc.egui_ctx);
        let saved = cc.storage.and_then(|s| s.get_string("install_path"));
        #[cfg(debug_assertions)]
        let saved = std::env::var("BLITZ_PATH").ok().or(saved);
        let path = saved
            .filter(|p| data::looks_like_install(&PathBuf::from(p)))
            .or_else(|| steam::find_install().map(|p| p.display().to_string()))
            .unwrap_or_default();

        let mut app = App {
            path,
            db: None,
            loading: None,
            error: None,
            search: String::new(),
            tiers: [false; 12],
            classes: vec![],
            nation: None,
            shop: Shop::All,
            show_hidden: false,
            selected: None,
            loadout: Loadout::default(),
            setup: Setup::default(),
            scope: Scope::TierClass,
            angle: 30.0,
            peers: None,
            compare: vec![],
            tab: Tab::Tankopedia,
            show_warnings: false,
            tour: None,
            armor: ArmorView {
                raw: HashMap::new(),
                cam: None,
                cam_for: None,
                mode: raster::ColorMode::Penetration,
                show_spaced: true,
                frame: None,
                texture: None,
                drawn: String::new(),
                plates: vec![],
            },
            icons: Icons::new(&PathBuf::new()),
            focus: None,
            guide: GuideState {
                goal: guide::Goal::AllRound,
                auto_fit: cc.storage.and_then(|s| s.get_string("auto_fit")).as_deref() == Some("true"),
                key: None,
                plan: None,
                fitted_for: None,
            },
        };
        #[cfg(debug_assertions)]
        if std::env::var("BLITZKIT_TOUR").is_ok() {
            app.tour = Some(Tour { start: None, done: 0, scroll: None });
        }
        if !app.path.is_empty() {
            app.start_load(&cc.egui_ctx);
        }
        app
    }

    fn start_load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let path = PathBuf::from(self.path.trim());
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(data::load(&path));
            ctx.request_repaint();
        });
        self.loading = Some(rx);
        self.error = None;
    }

    fn poll_load(&mut self) {
        let Some(rx) = &self.loading else { return };
        if let Ok(res) = rx.try_recv() {
            self.loading = None;
            match res {
                Ok(db) => {
                    self.icons = Icons::new(&PathBuf::from(self.path.trim()));
                    self.armor.raw.clear();
                    self.armor.drawn.clear();
                    self.db = Some(db);
                    self.selected = None;
                    self.compare.clear();
                    self.peers = None;
                    self.guide.key = None;
                    // debug-only helper for screenshots: BLITZKIT_DEMO=compare|<tank key>
                    #[cfg(debug_assertions)]
                    if let Ok(mode) = std::env::var("BLITZKIT_DEMO") {
                        let i = self
                            .db
                            .as_ref()
                            .and_then(|d| d.tanks.iter().position(|t| t.key == mode))
                            .unwrap_or(0);
                        self.select(i);
                        self.compare = vec![0, 1, 2];
                        if mode == "compare" {
                            self.tab = Tab::Compare;
                        }
                        if std::env::var("BLITZKIT_DEMO_TAB").as_deref() == Ok("armor") {
                            self.tab = Tab::Armor;
                        }
                        if std::env::var("BLITZKIT_DEMO_EQUIP").is_ok() {
                            self.setup.equipment = [[2, 1, 1], [1, 2, 1], [1, 2, 2]];
                            self.setup.provisions = vec!["hot_coffee".into(), "improved_fuel".into()];
                            self.focus = Some(garage::Focus::Provision("hot_coffee".into()));
                        }
                    }
                }
                Err(e) => self.error = Some(e),
            }
        }
    }

    fn visible(&self, t: &Tank) -> bool {
        if t.hidden && !self.show_hidden {
            return false;
        }
        if self.tiers.iter().any(|b| *b) && !self.tiers.get(t.tier as usize).copied().unwrap_or(false) {
            return false;
        }
        if !self.classes.is_empty() && !self.classes.contains(&t.class) {
            return false;
        }
        if let Some(n) = &self.nation {
            if &t.nation != n {
                return false;
            }
        }
        match self.shop {
            Shop::TechTree if !t.is_tech_tree() => return false,
            Shop::Premium if t.is_tech_tree() => return false,
            _ => {}
        }
        let q = self.search.trim().to_lowercase();
        q.is_empty() || t.name.to_lowercase().contains(&q) || t.key.to_lowercase().contains(&q)
    }

    fn select(&mut self, i: usize) {
        if let Some(db) = &self.db {
            self.selected = Some(i);
            self.loadout = db.tanks[i].top_loadout();
            self.setup = Setup::default();
            self.focus = None;
            self.guide.fitted_for = None;
            if self.tab == Tab::Compare {
                self.tab = Tab::Tankopedia;
            }
        }
    }

    fn ensure_guide(&mut self) {
        let (Some(db), Some(i)) = (&self.db, self.selected) else { return };
        let (t, l) = (&db.tanks[i], self.loadout);
        let key = (i, [l.turret, l.gun, l.engine, l.chassis], self.guide.goal);
        if self.guide.key != Some(key) {
            let install = PathBuf::from(self.path.trim());
            let raw = self.armor.raw.entry(i).or_insert_with(|| armor::load_raw(&install, t));
            let front = raw.as_ref().ok().zip(guide::usual_shell(db, t)).and_then(|(r, s)| guide::front(r, t, l, &s));
            self.guide.plan = guide::plan(db, i, l, self.guide.goal, front);
            self.guide.key = Some(key);
        }
        if self.guide.auto_fit && self.guide.fitted_for != Some(key) {
            if let Some(p) = &self.guide.plan {
                self.setup = p.setup.clone();
            }
            self.guide.fitted_for = Some(key);
        }
    }

    /// Values of every row for the selected tank's peer group (top modules, no equipment).
    fn ensure_peers(&mut self) {
        let (Some(db), Some(sel)) = (&self.db, self.selected) else { return };
        if self.peers.as_ref().is_some_and(|p| p.selected == sel && p.scope == self.scope) {
            return;
        }
        let me = &db.tanks[sel];
        let none = Mods::default();
        let mut values: HashMap<&'static str, Vec<f64>> = HashMap::new();
        for (i, t) in db.tanks.iter().enumerate() {
            if i == sel || t.hidden {
                continue;
            }
            let in_scope = match self.scope {
                Scope::TierClass => t.tier == me.tier && t.class == me.class,
                Scope::Tier => t.tier == me.tier,
                Scope::All => true,
            };
            if !in_scope {
                continue;
            }
            if let Some(s) = t.stats(t.top_loadout(), &none) {
                for r in rows::rows(t, &s) {
                    values.entry(r.id).or_default().push(r.value);
                }
            }
        }
        self.peers = Some(PeerCache { selected: sel, scope: self.scope, values });
    }
}

impl eframe::App for App {
    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("install_path", self.path.clone());
        storage.set_string("auto_fit", self.guide.auto_fit.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_load();
        self.run_tour(ui.ctx());
        self.top_bar(ui);
        if self.db.is_some() {
            self.side_list(ui);
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if self.loading.is_some() {
                ui.centered_and_justified(|ui| ui.spinner());
                return;
            }
            if self.db.is_none() {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.heading("Point me at your World of Tanks Blitz folder");
                    ui.label("Paste the path above (the folder that has wotblitz.exe in it) and press Load.");
                });
                return;
            }
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Tankopedia, "Tankopedia");
                ui.selectable_value(&mut self.tab, Tab::Armor, "Armor");
                ui.selectable_value(&mut self.tab, Tab::Compare, format!("Compare ({})", self.compare.len()));
            });
            ui.separator();
            match self.tab {
                Tab::Tankopedia => self.tankopedia(ui),
                Tab::Armor => self.armor_view(ui),
                Tab::Compare => self.compare_view(ui),
            }
        });
    }
}

// ------------------------------------------------------------------ demo tour

impl App {
    /// Plays a fixed sequence of clicks on a timer so the demo can be filmed.
    fn run_tour(&mut self, ctx: &egui::Context) {
        if self.tour.is_none() || self.db.is_none() {
            return;
        }
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        let mut tour = self.tour.take().unwrap();
        if tour.start.is_none() {
            // no tooltips: the idle mouse pointer would pop them up in the recording
            ctx.all_styles_mut(|s| s.interaction.tooltip_delay = f32::MAX);
        }
        let start = *tour.start.get_or_insert(now);
        let t = now - start;

        // smooth scroll keyframes (seconds, offset px)
        let keys: [(f64, f32); 10] = [
            (0.0, 0.0), (10.0, 0.0), (12.0, 330.0), (16.0, 330.0), (18.5, 900.0),
            (24.0, 900.0), (25.0, 0.0), (40.0, 0.0), (40.1, 0.0), (60.0, 0.0),
        ];
        let mut y = 0.0;
        for w in keys.windows(2) {
            let ((t0, y0), (t1, y1)) = (w[0], w[1]);
            if t >= t0 && t <= t1 {
                let k = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32;
                let k = k * k * (3.0 - 2.0 * k);
                y = y0 + (y1 - y0) * k;
            }
        }
        tour.scroll = if self.tab == Tab::Tankopedia { Some(y) } else { None };

        // armor angle sweep
        if (19.0..23.5).contains(&t) {
            self.angle = (5.0 + (t - 19.0) / 4.5 * 70.0) as f32;
        }

        let find = |db: &Db, key: &str| db.tanks.iter().position(|x| x.key == key);
        // armor tab: slow turn around the tank
        if (32.0..44.0).contains(&t) && self.tab == Tab::Armor {
            if let Some(c) = &mut self.armor.cam {
                c.yaw = (215.0 + (t - 32.0) / 12.0 * 300.0).to_radians() as f32;
                c.pitch = 0.3;
            }
        }

        let steps: &[f64] = &[0.3, 0.6, 0.9, 1.2, 2.2, 4.0, 5.0, 6.0, 7.0, 8.5, 13.0, 14.5, 26.0, 28.5, 30.5, 31.5, 38.0, 41.0, 44.0, 44.5];
        while tour.done < steps.len() && t >= steps[tour.done] {
            let step = tour.done;
            tour.done += 1;
            let db = self.db.as_ref().unwrap();
            let sheridan = find(db, "A116_XM551");
            let t49 = find(db, "A100_T49");
            let cmp: Vec<usize> = ["A116_XM551", "A99_T92E1", "M103", "A100_T49"].iter().filter_map(|k| find(db, k)).collect();
            let m103 = find(db, "M103");
            match step {
                0 => self.search = "s".into(),
                1 => self.search = "sh".into(),
                2 => self.search = "she".into(),
                3 => self.search = "sher".into(),
                4 => {
                    if let Some(i) = sheridan {
                        self.select(i);
                    }
                    self.search.clear();
                }
                5 => self.setup.equipment[0][0] = 1,
                6 => self.setup.equipment[0][2] = 1,
                7 => self.setup.equipment[1][2] = 2,
                8 => self.setup.equipment[2][0] = 1,
                9 => self.setup.consumables = vec!["afterburning".into()],
                10 => self.scope = Scope::Tier,
                11 => self.scope = Scope::All,
                12 => {
                    if let Some(i) = t49 {
                        self.select(i);
                    }
                }
                13 => {
                    if let Some(t) = self.selected.map(|i| &self.db.as_ref().unwrap().tanks[i]) {
                        self.loadout = t.stock_loadout();
                    }
                }
                14 => {
                    if let Some(t) = self.selected.map(|i| &self.db.as_ref().unwrap().tanks[i]) {
                        self.loadout = t.top_loadout();
                    }
                }
                15 => {
                    if let Some(i) = m103 {
                        self.select(i);
                    }
                    self.tab = Tab::Armor;
                }
                16 => self.armor.mode = raster::ColorMode::Thickness,
                17 => self.armor.mode = raster::ColorMode::Penetration,
                18 => self.compare = cmp,
                19 => self.tab = Tab::Compare,
                _ => {}
            }
        }
        self.tour = Some(tour);
    }
}

// ------------------------------------------------------------------ panels

impl App {
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("BlitzKit Rust");
                if let Some(db) = &self.db {
                    ui.label(RichText::new(format!("game {}  •  {} tanks", db.version, db.tanks.len())).weak());
                }
                ui.separator();
                ui.label("Game folder:");
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(360.0));
                if ui.add_enabled(self.loading.is_none(), egui::Button::new("Load")).clicked() {
                    self.start_load(&ctx);
                }
                if ui.button("Auto-detect").clicked() {
                    match steam::find_install() {
                        Some(p) => {
                            self.path = p.display().to_string();
                            self.start_load(&ctx);
                        }
                        None => self.error = Some("Couldn't find the game. Paste the folder path instead.".into()),
                    }
                }
                if let Some(db) = &self.db {
                    if !db.warnings.is_empty() {
                        ui.toggle_value(&mut self.show_warnings, format!("{} warnings", db.warnings.len()));
                    }
                }
            });
            if let Some(e) = &self.error {
                ui.colored_label(Color32::LIGHT_RED, e);
            }
            if self.show_warnings {
                if let Some(db) = &self.db {
                    egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                        for w in &db.warnings {
                            ui.label(RichText::new(w).small().weak());
                        }
                    });
                }
            }
        });
    }

    fn side_list(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("list").default_size(300.0).show(ui, |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search tanks…"));

            ui.horizontal_wrapped(|ui| {
                for t in 1..=10u32 {
                    ui.toggle_value(&mut self.tiers[t as usize], roman(t));
                }
            });
            ui.horizontal(|ui| {
                for c in Class::ALL {
                    let mut on = self.classes.contains(&c);
                    if ui.toggle_value(&mut on, c.label()).changed() {
                        if on {
                            self.classes.push(c);
                        } else {
                            self.classes.retain(|x| *x != c);
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                let nations = self.db.as_ref().map(|d| d.nations.clone()).unwrap_or_default();
                egui::ComboBox::from_id_salt("nation")
                    .selected_text(self.nation.as_deref().map(nation_label).unwrap_or("All nations".into()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.nation, None, "All nations");
                        for n in nations {
                            let label = nation_label(&n);
                            ui.selectable_value(&mut self.nation, Some(n), label);
                        }
                    });
                egui::ComboBox::from_id_salt("shop")
                    .selected_text(match self.shop {
                        Shop::All => "All",
                        Shop::TechTree => "Tech tree",
                        Shop::Premium => "Premium",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.shop, Shop::All, "All");
                        ui.selectable_value(&mut self.shop, Shop::TechTree, "Tech tree");
                        ui.selectable_value(&mut self.shop, Shop::Premium, "Premium");
                    });
            });
            ui.checkbox(&mut self.show_hidden, "Show test / removed tanks");
            ui.separator();

            let Some(db) = &self.db else { return };
            let rows: Vec<usize> = (0..db.tanks.len()).filter(|i| self.visible(&db.tanks[*i])).collect();
            ui.label(RichText::new(format!("{} shown", rows.len())).weak());

            let mut clicked = None;
            let row_h = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, row_h, rows.len(), |ui, range| {
                for &i in &rows[range] {
                    let t = &db.tanks[i];
                    let mut label = RichText::new(format!("{:>4}  {}", roman(t.tier), t.name));
                    if !t.is_tech_tree() {
                        label = label.color(GOLD);
                    }
                    let resp = ui.selectable_label(self.selected == Some(i), label);
                    let resp = resp.on_hover_text(format!("{} • {} • {}", t.class.label(), nation_label(&t.nation), t.key));
                    if resp.clicked() {
                        clicked = Some(i);
                    }
                }
            });
            if let Some(i) = clicked {
                self.select(i);
            }
        });
    }

    fn tankopedia(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.selected else {
            ui.label("Pick a tank on the left.");
            return;
        };
        self.ensure_peers();
        self.ensure_guide();
        let mut go_to = None;

        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if let Some(y) = self.tour.as_ref().and_then(|t| t.scroll) {
            area = area.vertical_scroll_offset(y);
        }
        area.show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let db = self.db.as_ref().unwrap();
            let t = &db.tanks[i];

            // ------------------------------------------------ header
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(&t.name).size(26.0).strong());
                let in_cmp = self.compare.contains(&i);
                let txt = if in_cmp { "Remove from compare" } else { "Add to compare" };
                if ui.add_enabled(in_cmp || self.compare.len() < 6, egui::Button::new(txt)).clicked() {
                    if in_cmp {
                        self.compare.retain(|x| *x != i);
                    } else {
                        self.compare.push(i);
                    }
                }
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing = egui::vec2(20.0, 4.0);
                // one two-line label each, so they wrap as whole items
                let kv = |ui: &mut egui::Ui, k: &str, v: String| {
                    let mut job = egui::text::LayoutJob::default();
                    let format = |size, color| egui::TextFormat::simple(egui::FontId::proportional(size), color);
                    job.append(&format!("{k}\n"), 0.0, format(12.0, ui.visuals().weak_text_color()));
                    job.append(&v, 0.0, format(14.0, ui.visuals().text_color()));
                    ui.label(ui.fonts_mut(|f| f.layout_job(job)));
                };
                kv(ui, "Nation", nation_label(&t.nation));
                kv(ui, "Class", t.class.label().into());
                kv(ui, "Tier", roman(t.tier).into());
                kv(ui, "Type", t.type_label().into());
                let currency = if t.price_gold { " gold" } else { " credits" };
                kv(ui, "Purchase price", format!("{}{currency}", thousands(t.price)));
                if !t.price_gold {
                    kv(ui, "Sale price", format!("{} credits", thousands(t.price / 2.0)));
                }
                if let Some(xp) = t.research_xp {
                    kv(ui, "Research XP", thousands(xp));
                }
                kv(ui, "ID", t.tank_id().map(|v| v.to_string()).unwrap_or_else(|| t.id.to_string()));
                kv(ui, "Game name", t.key.clone());
                kv(ui, "Crew", t.crew.join(", "));
            });

            // ------------------------------------------------ tech tree line
            if t.parent.is_some() || !t.children.is_empty() {
                ui.add_space(4.0);
                let line = db.research_line(i);
                let xp: f64 = line.iter().filter_map(|j| db.tanks[*j].research_xp).sum();
                let credits: f64 = line.iter().map(|j| db.tanks[*j].price).sum();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Tech tree");
                    ui.label(
                        RichText::new(format!("{} XP and {} credits from tier I", thousands(xp), thousands(credits))).weak(),
                    );
                    if !t.children.is_empty() {
                        ui.label(RichText::new("•  leads to").weak());
                    }
                    for c in &t.children {
                        let ct = &db.tanks[*c];
                        let label = format!("{} {} ({} XP)", roman(ct.tier), ct.name, thousands(ct.research_xp.unwrap_or(0.0)));
                        if ui.link(label).clicked() {
                            go_to = Some(*c);
                        }
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    for (n, j) in line.iter().enumerate() {
                        let lt = &db.tanks[*j];
                        if n > 0 {
                            ui.label(RichText::new("›").weak());
                        }
                        let txt = format!("{} {}", roman(lt.tier), lt.name);
                        let tip = format!(
                            "{} XP • {} credits",
                            thousands(lt.research_xp.unwrap_or(0.0)),
                            thousands(lt.price)
                        );
                        if ui.selectable_label(*j == i, txt).on_hover_text(tip).clicked() && *j != i {
                            go_to = Some(*j);
                        }
                    }
                });
            }
            ui.separator();

            // ------------------------------------------------ modules
            let l = &mut self.loadout;
            ui.horizontal(|ui| {
                ui.label(RichText::new("MODULES").size(12.0).strong().color(Color32::WHITE));
                if ui.small_button("Stock").clicked() {
                    *l = t.stock_loadout();
                }
                if ui.small_button("Top").clicked() {
                    *l = t.top_loadout();
                }
            });
            l.gun = l.gun.min(t.turrets[l.turret].guns.len() - 1);
            let guns = &t.turrets[l.turret].guns;
            let mut cards = [
                ("Turret", &mut l.turret, t.turrets.iter().map(|m| (m.tier, m.name.as_str())).collect::<Vec<_>>()),
                ("Gun", &mut l.gun, guns.iter().map(|m| (m.tier, m.name.as_str())).collect()),
                ("Engine", &mut l.engine, t.engines.iter().map(|m| (m.tier, m.name.as_str())).collect()),
                ("Chassis", &mut l.chassis, t.chassis.iter().map(|m| (m.tier, m.name.as_str())).collect()),
            ];
            let per_row = if ui.available_width() >= 960.0 { 4 } else { 2 };
            let width = ((ui.available_width() - 12.0) / per_row as f32 - 8.0).min(330.0);
            for row in cards.chunks_mut(per_row) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (kind, sel, items) in row {
                        module_card(ui, &mut self.icons, kind, width, sel, items);
                    }
                });
            }
            // the turret may just have changed, and with it the guns
            l.gun = l.gun.min(t.turrets[l.turret].guns.len() - 1);
            l.shell = l.shell.min(t.turrets[l.turret].guns[l.gun].shells.len().saturating_sub(1));

            // ------------------------------------------------ equipment, ammo, provisions, consumables
            ui.add_space(6.0);
            let g = &mut self.guide;
            garage::show(ui, db, t, l, &mut self.setup, &mut self.focus, &mut self.icons, g.plan.as_ref(), &mut g.goal, &mut g.auto_fit);
            let loadout = *l;
            ui.separator();

            // ------------------------------------------------ stats
            let m = db.catalog.build(t, &self.setup);
            let Some(s) = t.stats(loadout, &m) else { return };
            let all_rows = rows::rows(t, &s);

            ui.horizontal(|ui| {
                ui.label("Rank against:");
                let tc = format!("Tier {} {}", roman(t.tier), t.class.plural());
                ui.selectable_value(&mut self.scope, Scope::TierClass, tc);
                ui.selectable_value(&mut self.scope, Scope::Tier, format!("All tier {}", roman(t.tier)));
                ui.selectable_value(&mut self.scope, Scope::All, "All tanks");
                ui.label(RichText::new(format!("  •  others counted without equipment  •  gun type: {}", s.gun_type.label())).weak());
            });
            let empty = HashMap::new();
            let peers = self.peers.as_ref().map(|p| &p.values).unwrap_or(&empty);

            stat_table(ui, &all_rows, peers);

            // ------------------------------------------------ shells + angle calc
            ui.add_space(6.0);
            let shells = |ui: &mut egui::Ui| {
            ui.strong("Shells");
            egui::Grid::new("shells").striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for h in ["Type", "Name", "Damage", "Module", "Pen", "Pen 500 m", "Velocity", "Normal.", "Ricochet", "Range"] {
                    ui.label(RichText::new(h).weak());
                }
                ui.end_row();
                for sh in &s.gun.shells {
                    ui.label(sh.kind_short());
                    ui.label(&sh.name);
                    ui.label(fmt0(sh.damage));
                    ui.label(fmt0(sh.module_damage));
                    ui.label(format!("{} mm", fmt0(sh.pen_near)));
                    ui.label(format!("{} mm", fmt0(sh.pen_far)));
                    ui.label(format!("{} m/s", fmt0(sh.speed)));
                    ui.label(format!("{}°", fmt0(sh.normalization)));
                    ui.label(format!("{}°", fmt0(sh.ricochet)));
                    ui.label(format!("{} m", fmt0(sh.max_distance)));
                    ui.end_row();
                }
            });
            };
            let mut angle = |ui: &mut egui::Ui| {
            if let Some(sh) = s.shell {
                ui.strong(format!("Armor angle ({})", sh.kind_short()));
                ui.add(egui::Slider::new(&mut self.angle, 0.0..=85.0).text("impact angle from straight-on").suffix("°"));
                let a = self.angle as f64;
                let eff = (a - sh.normalization).max(0.0);
                let mult = 1.0 / eff.to_radians().cos();
                let ricochet = sh.kind_short() != "HE" && sh.kind_short() != "HESH" && a >= sh.ricochet;
                let line = if ricochet {
                    format!("Ricochet: {a:.0}° is at or past this shell's {:.0}° limit.", sh.ricochet)
                } else {
                    format!(
                        "After {:.0}° normalization the shell meets the plate at {eff:.1}°, so armor counts as {:.0}% of its thickness. \
                         {:.0} mm pen beats up to {:.0} mm of plate here.",
                        sh.normalization,
                        mult * 100.0,
                        s.pen_near,
                        s.pen_near / mult
                    )
                };
                ui.add(egui::Label::new(line).wrap());
            }
            };
            if ui.available_width() >= 1100.0 {
                ui.horizontal_top(|ui| {
                    ui.vertical(shells);
                    ui.add_space(24.0);
                    ui.vertical(angle);
                });
            } else {
                shells(ui);
                ui.add_space(8.0);
                angle(ui);
            }
        });

        if let Some(j) = go_to {
            self.select(j);
        }
    }

    fn compare_view(&mut self, ui: &mut egui::Ui) {
        let Some(db) = &self.db else { return };
        if self.compare.is_empty() {
            ui.label("Add tanks with \"Add to compare\" on their page (up to 6). They're compared with top modules, standard shell, no equipment.");
            return;
        }
        let none = Mods::default();
        let tanks: Vec<&Tank> = self.compare.iter().map(|i| &db.tanks[*i]).collect();
        let per_tank: Vec<Vec<Row>> = tanks
            .iter()
            .map(|t| t.stats(t.top_loadout(), &none).map(|s| rows::rows(t, &s)).unwrap_or_default())
            .collect();
        // row order from the first tank, plus any extra rows the others have
        let mut order: Vec<(&'static str, &'static str, rows::Better)> = vec![];
        for r in per_tank.iter().flatten() {
            if !order.iter().any(|o| o.0 == r.id) {
                order.push((r.id, r.label, r.better));
            }
        }

        let mut remove = None;
        let mut open = None;
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("cmp").striped(true).min_col_width(120.0).spacing([24.0, 4.0]).show(ui, |ui| {
                ui.label("");
                for (k, t) in tanks.iter().enumerate() {
                    ui.vertical(|ui| {
                        if ui.link(RichText::new(format!("{} {}", roman(t.tier), t.name)).strong()).clicked() {
                            open = Some(self.compare[k]);
                        }
                        if ui.small_button("remove").clicked() {
                            remove = Some(k);
                        }
                    });
                }
                ui.end_row();
                for (id, label, better) in &order {
                    ui.label(RichText::new(label.trim()).weak());
                    let vals: Vec<Option<&Row>> = per_tank.iter().map(|rs| rs.iter().find(|r| r.id == *id)).collect();
                    let nums: Vec<f64> = vals.iter().flatten().map(|r| r.value).collect();
                    let best = match better {
                        rows::Better::Higher => nums.iter().cloned().fold(f64::NAN, f64::max),
                        rows::Better::Lower => nums.iter().cloned().fold(f64::NAN, f64::min),
                        rows::Better::Neither => f64::NAN,
                    };
                    for v in vals {
                        match v {
                            Some(r) => {
                                let mut rt = RichText::new(r.text());
                                if nums.len() > 1 && (best - r.value).abs() < 1e-9 {
                                    rt = rt.color(Color32::from_rgb(120, 210, 120)).strong();
                                }
                                ui.label(rt);
                            }
                            None => {
                                ui.label("-");
                            }
                        }
                    }
                    ui.end_row();
                }
            });
        });
        if let Some(k) = remove {
            self.compare.remove(k);
        }
        if let Some(i) = open {
            self.select(i);
        }
    }
}

// ------------------------------------------------------------------ armor inspector

impl App {
    fn armor_view(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.selected else {
            ui.label("Pick a tank on the left.");
            return;
        };
        let db = self.db.as_ref().unwrap();
        let t = &db.tanks[i];
        let install = PathBuf::from(self.path.trim());
        let av = &mut self.armor;
        let raw = av.raw.entry(i).or_insert_with(|| armor::load_raw(&install, t));
        let raw = match raw {
            Ok(r) => r,
            Err(e) => {
                ui.colored_label(Color32::LIGHT_RED, format!("Couldn't load this tank's armor model: {e}"));
                return;
            }
        };

        let m = db.catalog.build(t, &self.setup);
        let Some(stats) = t.stats(self.loadout, &m) else { return };
        let Some(shell) = stats.shell else {
            ui.label("This gun has no shells.");
            return;
        };
        let ss = armor::ShotShell::from(shell, stats.pen_near);

        // ---- controls
        let l = &mut self.loadout;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} {}", roman(t.tier), t.name));
            module_combo(ui, "Turret", "a_turret", &mut l.turret, t.turrets.iter().map(|m| (m.tier, m.name.as_str())));
            l.gun = l.gun.min(t.turrets[l.turret].guns.len() - 1);
            module_combo(ui, "Gun", "a_gun", &mut l.gun, t.turrets[l.turret].guns.iter().map(|m| (m.tier, m.name.as_str())));
            let gun = &t.turrets[l.turret].guns[l.gun];
            l.shell = l.shell.min(gun.shells.len().saturating_sub(1));
            ui.label("Shot with");
            egui::ComboBox::from_id_salt("a_shell")
                .selected_text(format!("{} {:.0} mm", gun.shells[l.shell].kind_short(), stats.pen_near))
                .show_ui(ui, |ui| {
                    for (k, s) in gun.shells.iter().enumerate() {
                        ui.selectable_value(&mut l.shell, k, format!("{} {:.0} mm ({})", s.kind_short(), s.pen_near, s.name));
                    }
                });
        });
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut av.mode, raster::ColorMode::Penetration, "Penetration");
            ui.selectable_value(&mut av.mode, raster::ColorMode::Thickness, "Thickness");
            ui.checkbox(&mut av.show_spaced, "Show spaced armor");
            ui.separator();
            // the tank faces -Z, so "front" puts the camera at yaw 180
            for (label, yaw, pitch) in [("Front", 180.0f32, 0.12f32), ("Side", 90.0, 0.12), ("Rear", 0.0, 0.12), ("Top", 180.0, 1.45), ("3/4", 215.0, 0.35)] {
                if ui.small_button(label).clicked() {
                    if let Some(c) = &mut av.cam {
                        c.yaw = yaw.to_radians();
                        c.pitch = pitch;
                    }
                }
            }
            ui.label(RichText::new("drag to rotate, scroll to zoom").small().weak());
        });

        // ---- geometry for this setup
        let geo_key = format!("{i}:{}:{}:{}:{}", self.loadout.turret, self.loadout.gun, self.loadout.chassis, m.armor_f);
        if !av.drawn.starts_with(&format!("{geo_key}|")) {
            av.plates = armor::assemble(raw, t, self.loadout, m.armor_f as f32);
        }
        if av.plates.is_empty() {
            ui.label("No armor plates found for this module setup.");
            return;
        }
        if av.cam_for != Some(i) || av.cam.is_none() {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in &av.plates {
                for v in p.v {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v[k]);
                        hi[k] = hi[k].max(v[k]);
                    }
                }
            }
            let center = armor::scale(armor::add(lo, hi), 0.5);
            let radius = armor::dot(armor::sub(hi, lo), armor::sub(hi, lo)).sqrt() / 2.0;
            av.cam = Some(raster::Camera { yaw: 215f32.to_radians(), pitch: 0.3, dist: radius * 2.6, target: center, fov: 0.6 });
            av.cam_for = Some(i);
        }

        // ---- modules and crew beside the model
        if ui.available_width() > 760.0 {
            egui::Panel::right("internals").frame(egui::Frame::new().inner_margin(egui::Margin { left: 14, ..Default::default() })).resizable(false).exact_size(290.0).show(ui, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| garage::internals(ui, db, t, self.loadout));
            });
        }

        // ---- viewport
        let size = ui.available_size() - egui::vec2(0.0, 92.0);
        let (rect, resp) = ui.allocate_exact_size(size.max(egui::vec2(200.0, 150.0)), egui::Sense::click_and_drag());
        let cam = av.cam.as_mut().unwrap();
        if resp.dragged() {
            let d = resp.drag_delta();
            cam.yaw -= d.x * 0.01;
            cam.pitch = (cam.pitch + d.y * 0.01).clamp(-1.4, 1.5);
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                cam.dist = (cam.dist * (1.0 - scroll * 0.002)).clamp(1.0, 60.0);
            }
        }
        let ppp = ui.ctx().pixels_per_point();
        let (w, h) = ((rect.width() * ppp) as usize, (rect.height() * ppp) as usize);
        let key = format!(
            "{geo_key}|{:.4}{:.4}{:.3}|{}x{}|{}{}|{}",
            cam.yaw, cam.pitch, cam.dist, w, h,
            av.mode == raster::ColorMode::Penetration, av.show_spaced, self.loadout.shell as f64 + stats.pen_near
        );
        if key != av.drawn || av.frame.is_none() {
            let frame = raster::render(&av.plates, cam, w.max(1), h.max(1), &ss, av.mode, av.show_spaced);
            let opts = egui::TextureOptions::LINEAR;
            match &mut av.texture {
                Some(tex) => tex.set(frame.image.clone(), opts),
                None => av.texture = Some(ui.ctx().load_texture("armor", frame.image.clone(), opts)),
            }
            av.frame = Some(frame);
            av.drawn = key;
        }
        if let Some(tex) = &av.texture {
            ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }

        // ---- hover readout
        let mut info = String::from("Hover a plate to see its armor.");
        if let (Some(pos), Some(frame)) = (resp.hover_pos(), &av.frame) {
            let x = ((pos.x - rect.min.x) * ppp) as usize;
            let y = ((pos.y - rect.min.y) * ppp) as usize;
            if let Some((p, sp, gap)) = frame.pick(x, y) {
                let mut parts = vec![];
                if let Some(j) = sp {
                    let pl = &av.plates[j];
                    let hit = &frame.hits[j];
                    parts.push(format!(
                        "Spaced: {} armor #{} • {:.0} mm at {:.0}° = {}",
                        pl.part.label(), pl.armor_id, pl.thickness, hit.angle.to_degrees(),
                        if hit.ricochet { "ricochet".to_string() } else { format!("{:.0} mm effective", hit.effective) }
                    ));
                }
                if let Some(j) = p {
                    let pl = &av.plates[j];
                    let hit = &frame.hits[j];
                    let spaced_hit = sp.map(|k| (&frame.hits[k], gap));
                    let (chance, splash) = armor::shot(hit, pl.thickness, spaced_hit, &ss);
                    let mut line = format!(
                        "{} armor #{} • {:.0} mm at {:.0}°",
                        pl.part.label(), pl.armor_id, pl.thickness, hit.angle.to_degrees()
                    );
                    if hit.ricochet && sp.is_none() {
                        line += &format!(" • ricochet (angle past {:.0}°)", ss.ricochet.to_degrees());
                    } else {
                        line += &format!(" • {:.0} mm effective", hit.effective);
                        if hit.two_cal {
                            line += " (2-caliber rule)";
                        }
                        if hit.three_cal {
                            line += " • overmatched, can't bounce";
                        }
                    }
                    line += &format!(" • {:.0}% to pen", chance * 100.0);
                    if ss.he && splash > 0.0 {
                        line += " • HE splash does damage";
                    }
                    parts.push(line);
                }
                info = parts.join("\n");
            }
        }
        ui.label(info);
        ui.label(
            RichText::new(match av.mode {
                raster::ColorMode::Penetration => "green = pens • red = doesn't • magenta = ricochet • orange = HE splash • blue-grey = spaced armor in front",
                raster::ColorMode::Thickness => "blue = thin • green • yellow • red = thickest plate on this tank",
            })
            .small()
            .weak(),
        );
    }
}

// ------------------------------------------------------------------ widgets

fn module_combo<'a>(
    ui: &mut egui::Ui,
    label: &str,
    id: &str,
    sel: &mut usize,
    items: impl Iterator<Item = (u32, &'a str)>,
) {
    let items: Vec<(u32, &str)> = items.collect();
    if items.is_empty() {
        return;
    }
    *sel = (*sel).min(items.len() - 1);
    ui.label(label);
    egui::ComboBox::from_id_salt(id)
        .selected_text(format!("{} {}", roman(items[*sel].0), items[*sel].1))
        .show_ui(ui, |ui| {
            for (k, (tier, name)) in items.iter().enumerate() {
                ui.selectable_value(sel, k, format!("{} {}", roman(*tier), name));
            }
        });
}

/// A module slot: the game's icon next to a picker.
fn module_card(ui: &mut egui::Ui, icons: &mut Icons, kind: &str, width: f32, sel: &mut usize, items: &[(u32, &str)]) {
    let Some(&(tier, name)) = items.get(*sel) else { return };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 54.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 4.0, garage::PANEL);
    let mut ui = ui.new_child(
        egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(8.0, 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    if let Some(t) = icons.module(ui.ctx(), kind, 40.0) {
        ui.image((t.id(), egui::Vec2::splat(40.0)));
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.label(RichText::new(if kind == "Chassis" { "Tracks" } else { kind }).small().weak());
        egui::ComboBox::from_id_salt(kind)
            .width(ui.available_width())
            .truncate()
            .selected_text(format!("{} {name}", roman(tier)))
            .show_ui(ui, |ui| {
                for (k, (tier, name)) in items.iter().enumerate() {
                    ui.selectable_value(sel, k, format!("{} {name}", roman(*tier)));
                }
            });
    });
}

/// Every stat, spread over as many columns as fit so the page stays short.
fn stat_table(ui: &mut egui::Ui, rows: &[Row], peers: &HashMap<&'static str, Vec<f64>>) {
    let fit = (ui.available_width() / 250.0) as usize;
    // columns for firepower, maneuverability, survivability
    let split = match fit {
        0..=2 => [1, 1, 1],
        3 => [1, 1, 1],
        4 => [2, 1, 1],
        5 => [2, 2, 1],
        _ => [3, 2, 1],
    };
    let names = ["Firepower", "Maneuverability", "Survivability"];
    let sections = [Section::Firepower, Section::Maneuverability, Section::Survivability];
    let mut columns: Vec<(usize, usize, Vec<Row>)> = vec![];
    for k in 0..3 {
        let mine: Vec<Row> = rows.iter().filter(|r| r.section == sections[k]).cloned().collect();
        let mut from = 0;
        for part in 1..=split[k] {
            let mut to = (mine.len() * part).div_ceil(split[k]).min(mine.len());
            // don't cut a sub-stat off from the row it belongs to
            while to > from + 1 && mine.get(to).is_some_and(|r| r.sub) {
                to -= 1;
            }
            columns.push((k, part, mine[from..to].to_vec()));
            from = to;
        }
    }
    ui.columns(columns.len(), |cols| {
        for (ui, (k, part, rows)) in cols.iter_mut().zip(&columns) {
            // a blank heading keeps continued columns level with the first
            let title = if *part == 1 { names[*k] } else { "" };
            stat_section(ui, &format!("{}{part}", names[*k]), title, rows, peers);
        }
    });
}

fn stat_section(
    ui: &mut egui::Ui,
    id: &str,
    title: &str,
    rows: &[Row],
    peers: &HashMap<&'static str, Vec<f64>>,
) {
    ui.strong(title);
    egui::Grid::new(id).striped(true).num_columns(3).spacing([10.0, 2.0]).show(ui, |ui| {
        for r in rows {
            let label = if r.sub { format!("   {}", r.label.trim()) } else { r.label.to_string() };
            ui.label(RichText::new(label).weak());
            ui.label(r.text());
            let empty = vec![];
            match rows::rank(r, peers.get(r.id).unwrap_or(&empty)) {
                Some((rank, of)) if of > 1 => {
                    let frac = (rank - 1) as f32 / (of - 1).max(1) as f32;
                    let color = if rank == 1 {
                        Color32::from_rgb(120, 210, 120)
                    } else if frac < 0.34 {
                        Color32::from_rgb(170, 200, 120)
                    } else if frac < 0.67 {
                        Color32::from_rgb(200, 190, 120)
                    } else {
                        Color32::from_rgb(220, 140, 110)
                    };
                    ui.label(RichText::new(format!("{rank} / {of}")).small().color(color));
                }
                _ => {
                    ui.label("");
                }
            }
            ui.end_row();
        }
    });
}

fn fmt0(v: f64) -> String {
    format!("{v:.0}")
}

fn thousands(v: f64) -> String {
    let s = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0.0 { format!("-{out}") } else { out }
}
