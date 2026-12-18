#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod data;
mod dvpl;
mod steam;

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use eframe::egui::{self, Color32, RichText};

use data::{Class, Db, Loadout, Stats, Tank, roman};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("BlitzKit Rust")
            .with_inner_size([1200.0, 760.0])
            .with_min_inner_size([800.0, 500.0]),
        ..Default::default()
    };
    eframe::run_native("blitzkit-rust", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Details,
    Compare,
}

#[derive(PartialEq, Clone, Copy)]
enum Shop {
    All,
    TechTree,
    Premium,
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
            compare: vec![],
            tab: Tab::Details,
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
                    // debug-only helper for screenshots: BLITZKIT_DEMO=details|compare
                    #[cfg(debug_assertions)]
                    if let Ok(mode) = std::env::var("BLITZKIT_DEMO") {
                        self.select(0);
                        self.compare = vec![0, 1, 2];
                        if mode == "compare" {
                            self.tab = Tab::Compare;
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
            Shop::TechTree if t.premium || t.collector => return false,
            Shop::Premium if !(t.premium || t.collector) => return false,
            _ => {}
        }
        let q = self.search.trim().to_lowercase();
        q.is_empty() || t.name.to_lowercase().contains(&q) || t.key.to_lowercase().contains(&q)
    }

    fn select(&mut self, i: usize) {
        if let Some(db) = &self.db {
            self.selected = Some(i);
            self.loadout = db.tanks[i].top_loadout();
            self.tab = Tab::Details;
        }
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
                ui.selectable_value(&mut self.tab, Tab::Details, "Details");
                ui.selectable_value(&mut self.tab, Tab::Compare, format!("Compare ({})", self.compare.len()));
            });
            ui.separator();
            match self.tab {
                Tab::Details => self.details(ui),
                Tab::Compare => self.compare_view(ui),
            }
        });
    }
}

// ------------------------------------------------------------------ panels

impl App {
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let ctx = &ctx;
        egui::Panel::top("top").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("BlitzKit Rust");
                if let Some(db) = &self.db {
                    ui.label(RichText::new(format!("game {}  •  {} tanks", db.version, db.tanks.len())).weak());
                }
                ui.separator();
                ui.label("Game folder:");
                ui.add(egui::TextEdit::singleline(&mut self.path).desired_width(380.0));
                if ui.add_enabled(self.loading.is_none(), egui::Button::new("Load")).clicked() {
                    self.start_load(ctx);
                }
                if ui.button("Auto-detect").clicked() {
                    match steam::find_install() {
                        Some(p) => {
                            self.path = p.display().to_string();
                            self.start_load(ctx);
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
        egui::Panel::left("list").default_size(310.0).show(ui, |ui| {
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
                    .selected_text(self.nation.clone().unwrap_or("All nations".into()))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.nation, None, "All nations");
                        for n in nations {
                            ui.selectable_value(&mut self.nation, Some(n.clone()), n);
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
                    if t.premium || t.collector {
                        label = label.color(Color32::from_rgb(240, 190, 90));
                    }
                    let resp = ui.selectable_label(self.selected == Some(i), label);
                    let resp = resp.on_hover_text(format!("{} • {} • {}", t.class.label(), t.nation, t.key));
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

    fn details(&mut self, ui: &mut egui::Ui) {
        let Some(db) = &self.db else { return };
        let Some(i) = self.selected else {
            ui.label("Pick a tank on the left.");
            return;
        };
        let t = &db.tanks[i];

        ui.horizontal(|ui| {
            ui.heading(format!("{}  {}", roman(t.tier), t.name));
            ui.label(RichText::new(format!("{} • {}", t.class.label(), t.nation)).weak());
            if t.premium {
                ui.label(RichText::new("premium").color(Color32::from_rgb(240, 190, 90)));
            }
            if t.collector {
                ui.label(RichText::new("collector").color(Color32::from_rgb(240, 190, 90)));
            }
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
        ui.add_space(4.0);

        // module pickers
        let l = &mut self.loadout;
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
        ui.separator();

        let Some(s) = t.stats(self.loadout) else { return };
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.columns(3, |cols| {
                section(&mut cols[0], "Firepower", &firepower_rows(&s));
                section(&mut cols[1], "Survivability", &survival_rows(t, &s));
                section(&mut cols[2], "Mobility", &mobility_rows(t, &s));
            });
            ui.add_space(8.0);
            ui.strong("Shells");
            egui::Grid::new("shells").striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for h in ["Type", "Name", "Damage", "Module dmg", "Pen (near)", "Pen (far)", "Velocity", "Caliber"] {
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
                    ui.label(format!("{} mm", fmt1(sh.caliber)));
                    ui.end_row();
                }
            });
        });
    }

    fn compare_view(&mut self, ui: &mut egui::Ui) {
        let Some(db) = &self.db else { return };
        if self.compare.is_empty() {
            ui.label("Add tanks with \"Add to compare\" on their details page (up to 6). They're compared fully upgraded, standard shell.");
            return;
        }
        let tanks: Vec<&Tank> = self.compare.iter().map(|i| &db.tanks[*i]).collect();
        let stats: Vec<Stats> = tanks.iter().filter_map(|t| t.stats(t.top_loadout())).collect();
        if stats.len() != tanks.len() {
            return;
        }

        // (label, values, higher is better?)
        let rows: Vec<(&str, Vec<f64>, Option<bool>)> = vec![
            ("Tier", tanks.iter().map(|t| t.tier as f64).collect(), None),
            ("HP", stats.iter().map(|s| s.hp).collect(), Some(true)),
            ("Damage", stats.iter().map(|s| s.shell.map(|x| x.damage).unwrap_or(0.0)).collect(), Some(true)),
            ("Pen (near)", stats.iter().map(|s| s.shell.map(|x| x.pen_near).unwrap_or(0.0)).collect(), Some(true)),
            ("DPM", stats.iter().map(|s| s.dpm).collect(), Some(true)),
            ("Reload (s)", stats.iter().map(|s| s.gun.reload).collect(), Some(false)),
            ("Aim time (s)", stats.iter().map(|s| s.gun.aim_time).collect(), Some(false)),
            ("Dispersion", stats.iter().map(|s| s.gun.dispersion).collect(), Some(false)),
            ("Depression (°)", stats.iter().map(|s| s.gun.depression).collect(), Some(true)),
            ("Elevation (°)", stats.iter().map(|s| s.gun.elevation).collect(), Some(true)),
            ("Shell speed", stats.iter().map(|s| s.shell.map(|x| x.speed).unwrap_or(0.0)).collect(), Some(true)),
            ("Top speed", tanks.iter().map(|t| t.speed_forward).collect(), Some(true)),
            ("Reverse", tanks.iter().map(|t| t.speed_backward).collect(), Some(true)),
            ("hp/t", stats.iter().map(|s| s.power_to_weight).collect(), Some(true)),
            ("Hull traverse", stats.iter().map(|s| s.chassis.traverse).collect(), Some(true)),
            ("Turret traverse", stats.iter().map(|s| s.turret.traverse).collect(), Some(true)),
            ("View range", stats.iter().map(|s| s.turret.view_range).collect(), Some(true)),
            ("Camo still", tanks.iter().map(|t| t.camo_still * 100.0).collect(), Some(true)),
            ("Weight (t)", stats.iter().map(|s| s.weight_t).collect(), None),
        ];

        let mut remove = None;
        let mut open = None;
        egui::ScrollArea::both().show(ui, |ui| {
            egui::Grid::new("cmp").striped(true).min_col_width(120.0).spacing([24.0, 5.0]).show(ui, |ui| {
                ui.label("");
                for (k, t) in tanks.iter().enumerate() {
                    ui.vertical(|ui| {
                        if ui.link(RichText::new(&t.name).strong()).clicked() {
                            open = Some(self.compare[k]);
                        }
                        if ui.small_button("remove").clicked() {
                            remove = Some(k);
                        }
                    });
                }
                ui.end_row();
                for (label, vals, higher) in &rows {
                    ui.label(RichText::new(*label).weak());
                    let best = higher.map(|h| {
                        if h {
                            vals.iter().cloned().fold(f64::MIN, f64::max)
                        } else {
                            vals.iter().cloned().fold(f64::MAX, f64::min)
                        }
                    });
                    for v in vals {
                        let txt = if *label == "Tier" { roman(*v as u32).to_string() } else { smart(*v) };
                        let mut rt = RichText::new(txt);
                        if vals.len() > 1 && best.is_some_and(|b| (b - v).abs() < 1e-9) {
                            rt = rt.color(Color32::from_rgb(120, 210, 120)).strong();
                        }
                        ui.label(rt);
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

// ------------------------------------------------------------------ helpers

fn module_combo<'a>(ui: &mut egui::Ui, label: &str, id: &str, sel: &mut usize, items: impl Iterator<Item = (u32, &'a str)>) {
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

fn section(ui: &mut egui::Ui, title: &str, rows: &[(String, String)]) {
    ui.strong(title);
    egui::Grid::new(title).striped(true).num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
        for (k, v) in rows {
            ui.label(RichText::new(k).weak());
            ui.label(v);
            ui.end_row();
        }
    });
}

fn firepower_rows(s: &Stats) -> Vec<(String, String)> {
    let g = s.gun;
    let mut r = vec![];
    if let Some(sh) = s.shell {
        r.push(("Damage".into(), fmt0(sh.damage)));
        r.push(("Penetration".into(), format!("{} / {} mm", fmt0(sh.pen_near), fmt0(sh.pen_far))));
        r.push(("DPM".into(), fmt0(s.dpm)));
        r.push(("Shell velocity".into(), format!("{} m/s", fmt0(sh.speed))));
    }
    if g.is_autoreloader() {
        r.push(("Reload (per shell)".into(), format!("{} s", g.reload_raw)));
    } else {
        r.push(("Reload".into(), format!("{} s", fmt2(g.reload))));
    }
    if let Some(c) = g.clip {
        if c.count > 1 {
            r.push(("Clip".into(), format!("{} shells, {} s between", c.count, fmt2(60.0 / c.rate.max(1.0)))));
        }
    }
    r.push(("Aim time".into(), format!("{} s", fmt2(g.aim_time))));
    r.push(("Dispersion".into(), fmt2(g.dispersion)));
    r.push(("Gun depression".into(), format!("{}°", fmt1(g.depression))));
    r.push(("Gun elevation".into(), format!("{}°", fmt1(g.elevation))));
    r.push(("Ammo capacity".into(), g.max_ammo.to_string()));
    r
}

fn survival_rows(t: &Tank, s: &Stats) -> Vec<(String, String)> {
    vec![
        ("Hit points".into(), fmt0(s.hp)),
        ("Hull HP".into(), fmt0(t.hull_hp)),
        ("Turret HP".into(), fmt0(s.turret.hp)),
        ("View range".into(), format!("{} m", fmt0(s.turret.view_range))),
        ("Camo (still)".into(), format!("{}%", fmt1(t.camo_still * 100.0))),
        ("Camo (moving)".into(), format!("{}%", fmt1(t.camo_moving * 100.0))),
        ("Engine fire chance".into(), format!("{}%", fmt0(s.engine.fire_chance * 100.0))),
    ]
}

fn mobility_rows(t: &Tank, s: &Stats) -> Vec<(String, String)> {
    vec![
        ("Top speed".into(), format!("{} km/h", fmt1(t.speed_forward))),
        ("Reverse speed".into(), format!("{} km/h", fmt1(t.speed_backward))),
        ("Engine power".into(), format!("{} hp", fmt0(s.engine.power))),
        ("Power/weight".into(), format!("{} hp/t", fmt1(s.power_to_weight))),
        ("Weight".into(), format!("{} t", fmt2(s.weight_t))),
        ("Hull traverse".into(), format!("{}°/s", fmt1(s.chassis.traverse))),
        ("Turret traverse".into(), format!("{}°/s", fmt1(s.turret.traverse))),
    ]
}

fn fmt0(v: f64) -> String {
    format!("{v:.0}")
}
fn fmt1(v: f64) -> String {
    trim(format!("{v:.1}"))
}
fn fmt2(v: f64) -> String {
    trim(format!("{v:.2}"))
}
fn trim(s: String) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}
fn smart(v: f64) -> String {
    if v.abs() >= 100.0 { fmt0(v) } else { fmt2(v) }
}
