#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod data;
mod dvpl;
mod mods;
mod rows;
mod steam;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Color32, RichText};

use data::{Class, Db, Loadout, Tank, nation_label, roman};
use mods::{CATEGORIES, Mods, Setup};
use rows::{Row, Section};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("BlitzKit Rust")
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native("blitzkit-rust", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

const GOLD: Color32 = Color32::from_rgb(240, 190, 90);

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Tankopedia,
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
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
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
        };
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
                    self.db = Some(db);
                    self.selected = None;
                    self.compare.clear();
                    self.peers = None;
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
                        if std::env::var("BLITZKIT_DEMO_EQUIP").is_ok() {
                            self.setup.equipment = [[1, 1, 1], [1, 0, 2], [1, 0, 0]];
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
            self.tab = Tab::Tankopedia;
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
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_load();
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
                ui.selectable_value(&mut self.tab, Tab::Compare, format!("Compare ({})", self.compare.len()));
            });
            ui.separator();
            match self.tab {
                Tab::Tankopedia => self.tankopedia(ui),
                Tab::Compare => self.compare_view(ui),
            }
        });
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
        let mut go_to = None;

        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let db = self.db.as_ref().unwrap();
            let t = &db.tanks[i];

            // ------------------------------------------------ header
            ui.horizontal(|ui| {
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
            });
            egui::Grid::new("overview").spacing([20.0, 3.0]).show(ui, |ui| {
                let kv = |ui: &mut egui::Ui, k: &str, v: String| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(k).small().weak());
                        ui.label(v);
                    });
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
                ui.end_row();
            });

            // ------------------------------------------------ tech tree line
            if t.parent.is_some() || !t.children.is_empty() {
                ui.add_space(6.0);
                ui.strong("Tech tree");
                let line = db.research_line(i);
                let xp: f64 = line.iter().filter_map(|j| db.tanks[*j].research_xp).sum();
                let credits: f64 = line.iter().map(|j| db.tanks[*j].price).sum();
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
                ui.label(
                    RichText::new(format!(
                        "From tier I: {} XP and {} credits to buy every tank on the line",
                        thousands(xp),
                        thousands(credits)
                    ))
                    .weak(),
                );
                if !t.children.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Leads to:").weak());
                        for c in &t.children {
                            let ct = &db.tanks[*c];
                            let label = format!(
                                "{} {} ({} XP)",
                                roman(ct.tier),
                                ct.name,
                                thousands(ct.research_xp.unwrap_or(0.0))
                            );
                            if ui.link(label).clicked() {
                                go_to = Some(*c);
                            }
                        }
                    });
                }
            }
            ui.separator();

            // ------------------------------------------------ modules
            let l = &mut self.loadout;
            ui.horizontal_wrapped(|ui| {
                ui.strong("Modules");
                if ui.small_button("Stock").clicked() {
                    *l = t.stock_loadout();
                }
                if ui.small_button("Top").clicked() {
                    *l = t.top_loadout();
                }
            });
            ui.horizontal_wrapped(|ui| {
                module_combo(ui, "Turret", "turret", &mut l.turret, t.turrets.iter().map(|m| (m.tier, m.name.as_str())));
                l.gun = l.gun.min(t.turrets[l.turret].guns.len() - 1);
                module_combo(ui, "Gun", "gun", &mut l.gun, t.turrets[l.turret].guns.iter().map(|m| (m.tier, m.name.as_str())));
                module_combo(ui, "Engine", "engine", &mut l.engine, t.engines.iter().map(|m| (m.tier, m.name.as_str())));
                module_combo(ui, "Tracks", "chassis", &mut l.chassis, t.chassis.iter().map(|m| (m.tier, m.name.as_str())));
                let gun = &t.turrets[l.turret].guns[l.gun];
                l.shell = l.shell.min(gun.shells.len().saturating_sub(1));
                if !gun.shells.is_empty() {
                    ui.label("Shell");
                    egui::ComboBox::from_id_salt("shell")
                        .selected_text(gun.shells[l.shell].kind_short())
                        .show_ui(ui, |ui| {
                            for (k, s) in gun.shells.iter().enumerate() {
                                ui.selectable_value(&mut l.shell, k, format!("{} ({})", s.kind_short(), s.name));
                            }
                        });
                }
            });
            let loadout = *l;
            let ext = t.extended_tags(loadout);

            // ------------------------------------------------ equipment / provisions / consumables
            ui.add_space(4.0);
            equipment_ui(ui, db, t, &mut self.setup);
            ui.add_space(4.0);
            ui.columns(2, |cols| {
                cols[0].style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                cols[1].style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                provisions_ui(&mut cols[0], db, t, &ext, &mut self.setup);
                consumables_ui(&mut cols[1], db, t, &ext, &mut self.setup);
            });
            ui.separator();

            // ------------------------------------------------ stats
            let m = db.catalog.build(t, &self.setup);
            let Some(s) = t.stats(loadout, &m) else { return };
            let all_rows = rows::rows(t, &s);

            ui.horizontal(|ui| {
                ui.label("Rank against:");
                let tc = format!("Tier {} {}s", roman(t.tier), t.class.label().to_lowercase());
                ui.selectable_value(&mut self.scope, Scope::TierClass, tc);
                ui.selectable_value(&mut self.scope, Scope::Tier, format!("All tier {}", roman(t.tier)));
                ui.selectable_value(&mut self.scope, Scope::All, "All tanks");
                ui.label(RichText::new(format!("  •  gun type: {}", s.gun_type.label())).weak());
            });
            let empty = HashMap::new();
            let peers = self.peers.as_ref().map(|p| &p.values).unwrap_or(&empty);

            ui.columns(3, |cols| {
                stat_section(&mut cols[0], "Firepower", Section::Firepower, &all_rows, peers);
                stat_section(&mut cols[1], "Maneuverability", Section::Maneuverability, &all_rows, peers);
                stat_section(&mut cols[2], "Survivability", Section::Survivability, &all_rows, peers);
                cols[2].add_space(8.0);
                cols[2].strong("Crew");
                for c in &t.crew {
                    cols[2].label(c);
                }
            });

            // ------------------------------------------------ shells + angle calc
            ui.add_space(8.0);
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

            if let Some(sh) = s.shell {
                ui.add_space(8.0);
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

fn equipment_ui(ui: &mut egui::Ui, db: &Db, t: &Tank, setup: &mut Setup) {
    ui.horizontal(|ui| {
        ui.strong("Equipment");
        if ui.small_button("Clear").clicked() {
            setup.equipment = [[0; 3]; 3];
        }
    });
    let Some(preset) = db.catalog.preset_for(t) else {
        ui.label(RichText::new("no equipment data").weak());
        return;
    };
    egui::Grid::new("equip").spacing([18.0, 4.0]).show(ui, |ui| {
        for c in CATEGORIES {
            ui.label(RichText::new(c).small().weak());
        }
        ui.end_row();
        for (lvl, row) in preset.iter().enumerate().take(3) {
            for (cat, pair) in row.iter().enumerate() {
                ui.horizontal(|ui| {
                    for opt in 0..2u8 {
                        let key = &pair[opt as usize];
                        let Some(dev) = db.catalog.devices.get(key) else { continue };
                        let on = setup.equipment[lvl][cat] == opt + 1;
                        let effect = dev.has_stat_effect();
                        let mut txt = RichText::new(short(&dev.name, 24)).small();
                        if !effect {
                            txt = txt.italics();
                        }
                        let resp = ui.selectable_label(on, txt).on_hover_text(hover(&dev.name, &dev.description, effect));
                        if resp.clicked() {
                            setup.equipment[lvl][cat] = if on { 0 } else { opt + 1 };
                        }
                    }
                });
            }
            ui.end_row();
        }
    });
}

fn provisions_ui(ui: &mut egui::Ui, db: &Db, t: &Tank, ext: &[String], setup: &mut Setup) {
    ui.horizontal(|ui| {
        ui.strong(format!("Provisions ({}/{})", setup.provisions.len(), t.provision_slots));
        if ui.small_button("Clear").clicked() {
            setup.provisions.clear();
        }
    });
    let avail = db.catalog.provisions_for(t, ext);
    if avail.is_empty() {
        ui.label(RichText::new("none available").weak());
    }
    ui.horizontal_wrapped(|ui| {
        for p in avail {
            let on = setup.provisions.contains(&p.key);
            let full = setup.provisions.len() as u32 >= t.provision_slots;
            let effect = p.has_stat_effect();
            let mut txt = RichText::new(&p.name).small();
            if !effect {
                txt = txt.italics();
            }
            let resp = ui
                .add_enabled(on || !full, egui::Button::selectable(on, txt))
                .on_hover_text(hover(&p.name, &p.description, effect));
            if resp.clicked() {
                if on {
                    setup.provisions.retain(|k| k != &p.key);
                } else {
                    setup.provisions.push(p.key.clone());
                }
            }
        }
    });
}

fn consumables_ui(ui: &mut egui::Ui, db: &Db, t: &Tank, ext: &[String], setup: &mut Setup) {
    ui.horizontal(|ui| {
        ui.strong(format!("Consumables ({} slots)", t.consumable_slots));
        if ui.small_button("Clear").clicked() {
            setup.consumables.clear();
        }
    });
    ui.label(RichText::new("click one to see its effect while active").small().weak());
    let avail = db.catalog.consumables_for(t, ext);
    ui.horizontal_wrapped(|ui| {
        for c in avail {
            let effect = c.has_stat_effect();
            let on = setup.consumables.contains(&c.key);
            let cd = c.cooldown.map(|v| format!(" {v:.0}s")).unwrap_or_default();
            let dur = c.duration.map(|v| format!("\nLasts {v:.0}s")).unwrap_or_default();
            let desc = format!("{}{dur}", c.description);
            let mut txt = RichText::new(format!("{}{cd}", c.name)).small();
            if !effect {
                txt = txt.italics();
            }
            let resp = ui
                .add_enabled(effect, egui::Button::selectable(on, txt))
                .on_hover_text(hover(&c.name, &desc, effect))
                .on_disabled_hover_text(hover(&c.name, &desc, effect));
            if resp.clicked() {
                if on {
                    setup.consumables.retain(|k| k != &c.key);
                } else {
                    setup.consumables.push(c.key.clone());
                }
            }
        }
    });
}

fn stat_section(
    ui: &mut egui::Ui,
    title: &str,
    section: Section,
    rows: &[Row],
    peers: &HashMap<&'static str, Vec<f64>>,
) {
    ui.strong(title);
    egui::Grid::new(title).striped(true).num_columns(3).spacing([12.0, 3.0]).show(ui, |ui| {
        for r in rows.iter().filter(|r| r.section == section) {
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

fn hover(name: &str, desc: &str, effect: bool) -> String {
    let note = if effect { "" } else { "\n\n(not reflected in the numbers here)" };
    format!("{name}\n{desc}{note}")
}

fn short(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n - 1).collect::<String>() + "…" }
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
