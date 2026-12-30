//! BlitzKit Rust: World of Tanks Blitz tank stats, armor, replays and maps, read from
//! the local game files.

mod accel;
mod armor;
mod bait;
mod audio;
mod battles;
mod credits;
mod data;
mod dava;
mod decal;
mod duel;
mod top;
mod dvpl;
mod filters;
mod garage;
mod guide;
mod icons;
mod library;
mod maps;
mod mechanics;
mod raster;
mod replay;
mod mods;
mod paint;
mod ping;
mod rows;
mod scroll;
mod search;
mod skins;
mod sort;
mod spot;
mod steam;
mod texture;
mod voices;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Color32, RichText};

use credits::Credits;
use data::{Class, Db, Loadout, Tank, nation_label, roman};
use filters::Filters;
use icons::{Icons, Thumb};
use mods::{Mods, Setup};
use rows::{Row, Section};

pub fn options() -> eframe::NativeOptions {
    let mut size = [1280.0, 860.0];
    let mut least = [900.0, 560.0];
    // debug-only: window size for screenshots, e.g. BLITZKIT_SIZE=1920x1017
    if cfg!(debug_assertions) {
        if let Some((w, h)) = std::env::var("BLITZKIT_SIZE").ok().as_deref().and_then(|s| s.split_once('x')) {
            size = [w.parse().unwrap_or(size[0]), h.parse().unwrap_or(size[1])];
            least = [200.0, 200.0];
        }
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).expect("assets/icon.png is a png");
    eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_icon(icon).with_title("BlitzKit Rust").with_inner_size(size).with_min_inner_size(least),
        ..Default::default()
    }
}

pub fn run(options: eframe::NativeOptions) -> eframe::Result {
    eframe::run_native("blitzkit-rust", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}

/// Windows narrower than this show one page at a time.
const NARROW: f32 = 760.0;

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Tankopedia,
    Armor,
    Compare,
    Duel,
    Voices,
    Replays,
    Maps,
    Ping,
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

    filters: Filters,
    sort: sort::Sort,
    /// scroll the list to the open tank on the next frame
    reveal: bool,

    selected: Option<usize>,
    loadout: Loadout,
    setup: Setup,
    spot: spot::Spot,
    scope: Scope,
    peers: Option<PeerCache>,

    compare: Vec<usize>,
    tab: Tab,
    show_warnings: bool,
    /// debug-only scripted walkthrough used to record the demo video
    tour: Option<Tour>,
    armor: ArmorView,
    icons: Icons,
    duel: duel::Duel,
    /// every way to research the selected tank
    routes: Option<(usize, Vec<Vec<usize>>, Vec<data::Detour>)>,
    scrolling: scroll::How,
    wheel: scroll::Wheel,
    /// loaded when first needed
    voices: Option<voices::Voices>,
    focus: Option<garage::Focus>,
    guide: GuideState,
    battles: battles::Battles,
    ping: ping::Ping,
    /// narrow window: one page at a time, and this one is the list
    list_open: bool,
}

/// The guide for the open tank, redone when the tank, its modules or the goal change.
struct GuideState {
    goal: guide::Goal,
    /// fit the best setup on every tank that gets opened
    auto_fit: bool,
    key: Option<(usize, [usize; 4], guide::Goal)>,
    plan: Option<guide::Plan>,
    fitted_for: Option<(usize, [usize; 4], guide::Goal)>,
    /// armor of the tier's heavies, for the last tier looked at
    targets: Option<(u32, Vec<Vec<armor::Plate>>)>,
}

/// Whose gun colors the armor view.
#[derive(PartialEq, Clone, Copy)]
enum Shooter {
    /// this tank's own gun and ammo
    Own,
    /// the middle gun of a class at this tier
    Typical(Class),
}

/// Fighting positions, seen from the enemy's gun.
#[derive(PartialEq, Clone, Copy, Debug)]
enum Pose {
    None,
    /// on a ridge with the gun all the way down, only the turret showing
    HullDown,
    /// nose to nose, gun all the way up
    FaceHug,
    /// gun and turret moved by hand, to put the barrel in front of a weak spot
    GunBlock,
    /// hull and turret swinging in front of an enemy
    Wiggle,
    /// rolling out from behind a wall and back
    Bait,
}

/// A turret or gun being dragged: degrees per point of mouse movement.
#[derive(Clone, Copy)]
struct Grab {
    turn: f32,
    up: f32,
}

struct ArmorView {
    pose: Pose,
    /// collision meshes per tank index, loaded on first view
    raw: HashMap<usize, Result<armor::RawModel, String>>,
    cam: Option<raster::Camera>,
    cam_for: Option<usize>,
    mode: raster::ColorMode,
    layers: raster::Layers,
    show_gun: bool,
    show_barrel: bool,
    show_tracks: bool,
    /// gun up and turret left in degrees, for `Pose::GunBlock` and `by_hand`
    aim: (f32, f32),
    /// the turret or gun was dragged, so `aim` wins over the pose
    by_hand: bool,
    grab: Option<Grab>,
    /// the tank whose gun height the face hug is seen from
    hugger: Option<usize>,
    /// what is typed in its list, while that is open
    hug_search: Option<String>,
    /// best gun block, and what it was worked out for
    block: Option<(String, Option<guide::GunBlock>)>,
    /// how to wiggle, and what it was worked out for
    wiggle: Option<(String, Option<guide::Wiggle>)>,
    /// how it does behind a wall, and what that was worked out for
    bait: Option<(String, Option<bait::Bait>)>,
    /// what's tried there, and whether it's still his view (not turned by hand)
    bait_way: Option<bait::Way>,
    bait_view: bool,
    /// seconds into the swing, and whether it runs
    swing: (f32, bool),
    /// what the barrel does in the current frame
    barrel: raster::Block,
    shooter: Shooter,
    premium: bool,
    /// share of hits that go in from the current camera
    share: Option<f64>,
    frame: Option<raster::Frame>,
    /// seconds the last sharp picture took
    took: f32,
    last_cam: [f32; 6],
    texture: Option<egui::TextureHandle>,
    /// what the current frame was drawn for
    drawn: String,
    plates: Vec<armor::Plate>,
    /// the tank with its paint instead of its armor
    textured: bool,
    /// its camo, as a place in `Db::camos`
    camo: Option<usize>,
    /// an attachment, in the same list
    hung: Option<usize>,
    /// what this tank can wear, and the search in it
    wardrobe: Option<(usize, Wardrobe)>,
    camo_search: String,
    /// animated camos move
    play: bool,
    look: Look,
    /// three Gun Marks on the barrel
    marks: bool,
}

/// Camos and attachments for one tank, as places in `Db::camos`.
#[derive(Default)]
struct Wardrobe {
    /// (title, its camos)
    groups: Vec<(&'static str, Vec<usize>)>,
    /// (which camo, its picture under `Data`) for those without an icon
    swatches: HashMap<usize, String>,
    /// the ones that move
    animated: std::collections::HashSet<usize>,
}

impl Wardrobe {
    fn new(install: &std::path::Path, db: &data::Db, t: &data::Tank) -> Wardrobe {
        use skins::{Grade, Kind};
        let points = skins::attachment_points(install, t);
        let mut w = Wardrobe::default();
        let mut groups: [(&str, Vec<usize>); 6] =
            [("Only for this tank", vec![]), ("Attachments", vec![]), ("Legendary", vec![]), ("Special", vec![]), ("Improved", vec![]), ("Standard", vec![])];
        for (i, c) in db.camos.iter().enumerate().filter(|(_, c)| c.fits(t)) {
            let group = match c.kind {
                Kind::Skin => 0,
                // nothing to hang it on
                Kind::Attachment if !c.items(t).iter().any(|(at, _)| points.contains(at)) => continue,
                Kind::Attachment => 1,
                Kind::Pattern => {
                    let Some(paint) = c.paint(t) else { continue };
                    if paint.motion.is_some() {
                        w.animated.insert(i);
                    }
                    match c.grade {
                        Grade::Legendary => 2,
                        Grade::Special => 3,
                        Grade::Improved => 4,
                        Grade::Standard => 5,
                    }
                }
            };
            if c.icon.is_empty()
                && let Some(p) = c.swatch(t)
            {
                w.swatches.insert(i, p);
            }
            groups[group].1.push(i);
        }
        w.groups = groups.into_iter().filter(|g| !g.1.is_empty()).collect();
        w
    }

    /// Words the search knows a camo by, besides its name.
    fn labels(&self, it: &skins::Camo, c: usize) -> Vec<&'static str> {
        use skins::{Grade, Kind};
        let mut out = vec![match it.grade {
            Grade::Legendary => "legendary",
            Grade::Special => "special",
            Grade::Improved => "improved",
            Grade::Standard => "standard",
        }];
        if it.kind == Kind::Attachment {
            out.push("attachments");
        }
        if self.animated.contains(&c) {
            out.extend(["animated", "animation"]);
        }
        out
    }
}

/// The textured tank in the armor view.
#[derive(Default)]
struct Look {
    /// (tank, whether its model is in this install)
    there: Option<(usize, bool)>,
    /// (model key, whether that gun can have Gun Marks)
    marked: Option<(String, bool)>,
    /// tank, turret, gun and camo the model is for
    key: String,
    loading: Option<Receiver<Result<skins::Model, String>>>,
    model: Option<Result<Arc<skins::Model>, String>>,
    /// the model's triangles with the gun and turret where they should be
    tris: Arc<Vec<skins::Tri>>,
    /// the next picture of an animated camo, being drawn on another thread
    /// so nothing else has to wait for it
    next: Option<Receiver<(egui::ColorImage, f32)>>,
    posed: String,
    drawn: String,
    /// seconds the last picture took, at normal sharpness
    took: f32,
    texture: Option<egui::TextureHandle>,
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
            list_open: true,
            path,
            db: None,
            loading: None,
            error: None,
            filters: Filters::default(),
            sort: sort::Sort::default(),
            reveal: false,
            selected: None,
            loadout: Loadout::default(),
            setup: Setup::default(),
            spot: spot::Spot::load(cc.storage.and_then(|s| s.get_string("spotting"))),
            scope: Scope::TierClass,
            peers: None,
            compare: vec![],
            tab: Tab::Tankopedia,
            show_warnings: false,
            tour: None,
            armor: ArmorView {
                pose: Pose::None,
                raw: HashMap::new(),
                cam: None,
                cam_for: None,
                mode: raster::ColorMode::Heat,
                layers: raster::Layers { primary: true, spaced: true },
                show_gun: true,
                show_barrel: true,
                show_tracks: true,
                aim: (0.0, 0.0),
                hugger: None,
                hug_search: None,
                block: None,
                wiggle: None,
                bait: None,
                bait_way: None,
                bait_view: false,
                swing: (0.0, true),
                took: 0.0,
                last_cam: Default::default(),
                by_hand: false,
                grab: None,
                barrel: raster::Block::default(),
                shooter: Shooter::Own,
                premium: false,
                share: None,
                frame: None,
                texture: None,
                drawn: String::new(),
                plates: vec![],
                textured: false,
                marks: false,
                camo: None,
                hung: None,
                wardrobe: None,
                camo_search: String::new(),
                play: true,
                look: Look::default(),
            },
            voices: None,
            battles: battles::Battles::new(cc.storage.and_then(|s| s.get_string("replay_folder")).unwrap_or_default()),
            ping: ping::Ping::new(cc.storage.and_then(|s| s.get_string("ping_region")).unwrap_or("Asia".into())),
            icons: Icons::new(&PathBuf::new()),
            scrolling: scroll::How::load(cc.storage.and_then(|s| s.get_string("scrolling"))),
            wheel: scroll::Wheel::default(),
            routes: None,
            duel: duel::Duel::default(),
            focus: None,
            guide: GuideState {
                goal: guide::Goal::AllRound,
                auto_fit: cc.storage.and_then(|s| s.get_string("auto_fit")).as_deref() == Some("true"),
                key: None,
                plan: None,
                fitted_for: None,
                targets: None,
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
                    self.armor.camo = None;
                    self.armor.hung = None;
                    self.armor.wardrobe = None;
                    self.armor.look = Look::default();
                    self.db = Some(db);
                    self.selected = None;
                    self.compare.clear();
                    self.peers = None;
                    self.routes = None;
                    self.duel.clear();
                    self.guide.key = None;
                    self.guide.targets = None;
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
                        // which camo comes from BLITZKIT_DEMO_CAMO, below
                        if std::env::var("BLITZKIT_DEMO_TAB").as_deref() == Ok("textured") {
                            self.tab = Tab::Armor;
                            self.armor.textured = true;
                            self.armor.marks = std::env::var("BLITZKIT_DEMO_MARKS").is_ok();
                        }
                        // replays:<map>:<seconds> or maps:<map>
                        if let Ok(v) = std::env::var("BLITZKIT_DEMO_TAB") {
                            let mut v = v.split(':');
                            let tab = v.next().unwrap_or("");
                            if let (true, Some(db)) = (tab == "replays" || tab == "maps", &self.db) {
                                self.tab = if tab == "maps" { Tab::Maps } else { Tab::Replays };
                                let map = v.next().unwrap_or("faust").to_string();
                                let at = v.next().and_then(|s| s.parse().ok()).unwrap_or(0.0);
                                self.battles.demo(db, &PathBuf::from(self.path.trim()), &map, at);
                            }
                        }
                        if std::env::var("BLITZKIT_DEMO_TAB").as_deref() == Ok("ping") {
                            self.tab = Tab::Ping;
                            self.ping.demo(self.path.trim());
                        }
                        // duel:<other tank's key>
                        if let Some(b) = std::env::var("BLITZKIT_DEMO_TAB").ok().as_deref().and_then(|v| v.strip_prefix("duel:")) {
                            self.tab = Tab::Duel;
                            if let Some(b) = self.db.as_ref().and_then(|d| d.tanks.iter().position(|t| t.key == b)) {
                                if let Some(db) = &self.db {
                                    self.duel.demo(db, i, b);
                                }
                            }
                        }
                        if std::env::var("BLITZKIT_DEMO_TAB").as_deref() == Ok("bait") {
                            self.tab = Tab::Armor;
                        }
                        if std::env::var("BLITZKIT_DEMO_TAB").as_deref() == Ok("voices") {
                            self.tab = Tab::Voices;
                        }
                        if std::env::var("BLITZKIT_DEMO_EQUIP").is_ok() {
                            self.setup.equipment = [[2, 1, 1], [1, 2, 1], [1, 2, 2]];
                            self.setup.provisions = vec!["hot_coffee".into(), "improved_fuel".into()];
                            self.focus = Some(garage::Focus::Provision("hot_coffee".into()));
                        }
                    }
                }
                Err(e) => self.error = Some(e).filter(|e| !e.is_empty()),
            }
        }
    }

    fn select(&mut self, i: usize) {
        if let Some(db) = &self.db {
            self.selected = Some(i);
            self.loadout = db.tanks[i].top_loadout();
            self.setup = Setup::default();
            self.focus = None;
            self.guide.fitted_for = None;
            self.list_open = false;
            if self.tab == Tab::Compare {
                self.tab = Tab::Tankopedia;
            }
        }
    }

    /// Replays are read only once one of their tabs is opened, or one is dropped in.
    fn battles_update(&mut self, ctx: &egui::Context) {
        if self.db.is_none() {
            return;
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        for p in dropped.iter().filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wotbreplay"))) {
            self.battles.drop_file(p);
            self.tab = Tab::Replays;
        }
        if matches!(self.tab, Tab::Replays | Tab::Maps) {
            self.battles.update(&PathBuf::from(self.path.trim()), ctx);
        }
    }

    fn ensure_voices(&mut self) {
        let install = PathBuf::from(self.path.trim());
        if self.voices.as_ref().is_none_or(|v| !v.for_install(&install)) {
            self.voices = Some(voices::Voices::load(&install));
        }
    }

    fn ensure_guide(&mut self) {
        let (Some(db), Some(i)) = (&self.db, self.selected) else { return };
        let l = self.loadout;
        let key = (i, [l.turret, l.gun, l.engine, l.chassis], self.guide.goal);
        if self.guide.key != Some(key) {
            let install = PathBuf::from(self.path.trim());
            self.guide.plan = make_plan(db, &install, &mut self.armor.raw, &mut self.guide.targets, i, l, self.guide.goal);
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
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        scroll::middle(ctx, raw);
        if self.wheel.smooth(raw, self.scrolling.speed) {
            ctx.request_repaint();
        }
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        storage.set_string("install_path", self.path.clone());
        storage.set_string("replay_folder", self.battles.folder.clone());
        storage.set_string("spotting", self.spot.saved());
        storage.set_string("ping_region", self.ping.region().to_string());
        storage.set_string("scrolling", self.scrolling.saved());
        storage.set_string("auto_fit", self.guide.auto_fit.to_string());
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        scroll::begin(ui.ctx(), self.scrolling);
        self.poll_load();
        self.run_tour(ui.ctx());
        let narrow = ui.available_width() < NARROW;
        self.top_bar(ui);
        self.battles_update(ui.ctx());
        if self.db.is_some() {
            if narrow {
                self.small_bar(ui);
                if self.list_open && matches!(self.tab, Tab::Tankopedia | Tab::Armor | Tab::Duel | Tab::Replays | Tab::Maps) {
                    egui::CentralPanel::default().show(ui, |ui| self.list(ui));
                    return;
                }
            } else {
                egui::Panel::left("list").default_size(300.0).show(ui, |ui| self.list(ui));
            }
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
            if !narrow {
                ui.horizontal_wrapped(|ui| self.tabs(ui));
                ui.separator();
            }
            match self.tab {
                Tab::Tankopedia => self.tankopedia(ui),
                Tab::Armor => self.armor_view(ui),
                Tab::Compare => self.compare_view(ui),
                Tab::Duel => self.duel_view(ui),
                Tab::Replays | Tab::Maps => {
                    let Some(db) = &self.db else { return };
                    if self.tab == Tab::Maps {
                        scroll::show(ui, "map", egui::ScrollArea::vertical().auto_shrink(false), |ui| self.battles.map_view(ui, db, &mut self.icons));
                    } else {
                        scroll::show(ui, "replay", egui::ScrollArea::vertical().auto_shrink(false), |ui| self.battles.replay_view(ui, db, &mut self.icons));
                    }
                }
                Tab::Ping => {
                    scroll::show(ui, "ping", egui::ScrollArea::vertical().auto_shrink(false), |ui| self.ping.show(ui, self.path.trim()));
                }
                Tab::Voices => {
                    self.ensure_voices();
                    let tank = self.db.as_ref().zip(self.selected).map(|(db, i)| &db.tanks[i]);
                    if let Some(v) = &mut self.voices {
                        v.show(ui, &mut self.icons, tank);
                    }
                }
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
                0 => self.filters.search = "s".into(),
                1 => self.filters.search = "sh".into(),
                2 => self.filters.search = "she".into(),
                3 => self.filters.search = "sher".into(),
                4 => {
                    if let Some(i) = sheridan {
                        self.select(i);
                    }
                    self.filters.search.clear();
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
                    scroll::show(ui, "warnings", egui::ScrollArea::vertical().max_height(120.0), |ui| {
                        for w in &db.warnings {
                            ui.label(RichText::new(w).small().weak());
                        }
                    });
                }
            }
        });
    }

    fn tabs(&mut self, ui: &mut egui::Ui) {
        ui.selectable_value(&mut self.tab, Tab::Tankopedia, "Tankopedia");
        ui.selectable_value(&mut self.tab, Tab::Armor, "Armor");
        ui.selectable_value(&mut self.tab, Tab::Compare, format!("Compare ({})", self.compare.len()));
        ui.selectable_value(&mut self.tab, Tab::Duel, "Duel");
        ui.selectable_value(&mut self.tab, Tab::Voices, "Crew voices");
        ui.selectable_value(&mut self.tab, Tab::Replays, "Replays");
        ui.selectable_value(&mut self.tab, Tab::Maps, "Maps");
        ui.selectable_value(&mut self.tab, Tab::Ping, if self.ping.running() { "Ping ●" } else { "Ping" });
        ui.separator();
        ui.menu_button("Scrolling", |ui| self.scrolling.show(ui));
    }

    /// Tabs in one scrolling line, and the way back to the list.
    fn small_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("small tabs").show(ui, |ui| {
            scroll::show(ui, "small tabs", egui::ScrollArea::horizontal(), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().button_padding = egui::vec2(8.0, 7.0);
                    let name = match self.tab {
                        Tab::Replays => "Replays",
                        Tab::Maps => "Maps",
                        Tab::Compare | Tab::Voices | Tab::Ping => "",
                        _ => "Tanks",
                    };
                    if !name.is_empty() && !self.list_open && ui.button(format!("⏴ {name}")).clicked() {
                        self.list_open = true;
                    }
                    let before = self.tab;
                    self.tabs(ui);
                    if self.tab != before {
                        // armor and tankopedia show the same tank; the others start at their list
                        let tank = |t| matches!(t, Tab::Tankopedia | Tab::Armor);
                        self.list_open = if tank(self.tab) { self.selected.is_none() } else { !tank(self.tab) };
                    }
                });
            });
        });
    }

    fn list(&mut self, ui: &mut egui::Ui) {
            let Some(db) = &self.db else { return };
            let picked = match self.tab {
                Tab::Replays => Some(self.battles.replay_list(ui, db)),
                Tab::Maps => Some(self.battles.map_list(ui, db)),
                _ => None,
            };
            if let Some(picked) = picked {
                self.list_open &= !picked;
                return;
            }
            let top = db.tanks.iter().filter(|t| !t.hidden).map(|t| t.tier).max().unwrap_or(10);
            let before = self.sort.by;
            let did = self.filters.show(ui, &mut self.icons, &db.catalog, &mut self.sort, top);
            self.sort.refresh(&db.tanks);
            let to_top = did.typed || did.sorted || self.sort.by != before;
            self.reveal |= did.cleared;
            ui.separator();

            let mut rows: Vec<usize> = self.filters.pick(&db.tanks, &db.catalog);
            self.sort.apply(&mut rows);
            ui.label(RichText::new(format!("{} {}", rows.len(), if rows.len() == 1 { "tank" } else { "tanks" })).weak());
            if rows.is_empty() {
                ui.label("No tank matches all of these filters.");
            }

            let duel = self.tab == Tab::Duel;
            let marked = if duel { self.duel.tank() } else { self.selected };
            let mut clicked = if did.enter { rows.first().copied() } else { None };
            const ROW: f32 = 24.0;
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut area = egui::ScrollArea::vertical().auto_shrink(false);
            if std::mem::take(&mut self.reveal) {
                if let Some(at) = rows.iter().position(|i| marked == Some(*i)) {
                    area = area.vertical_scroll_offset((at as f32 * ROW - 160.0).max(0.0));
                }
            }
            if to_top {
                // the best match is at the top
                area = area.vertical_scroll_offset(0.0);
            }
            scroll::show_rows(ui, "tanks", area, ROW, rows.len(), |ui, range| {
                for &i in &rows[range] {
                    if tank_row(ui, &mut self.icons, &db.tanks[i], marked == Some(i), self.sort.text(i)).clicked() {
                        clicked = Some(i);
                    }
                }
            });
            match clicked {
                Some(i) if duel => self.list_open = !self.duel.pick(db, i),
                Some(i) => self.select(i),
                None => {}
            }
    }

    fn duel_view(&mut self, ui: &mut egui::Ui) {
        let Some(db) = &self.db else { return };
        let install = PathBuf::from(self.path.trim());
        let page = self.selected.map(|i| (i, self.loadout, &self.setup));
        let models = std::cell::RefCell::new(&mut self.armor.raw);
        let targets = &mut self.guide.targets;
        let duel = &mut self.duel;
        scroll::show(ui, "duel", egui::ScrollArea::vertical().auto_shrink(false), |ui| {
            duel.show(
                ui,
                db,
                &install,
                &mut self.icons,
                page,
                &mut |i, l, armor_f| {
                    let t = &db.tanks[i];
                    let mut models = models.borrow_mut();
                    let raw = models.entry(i).or_insert_with(|| armor::load_raw(&install, t));
                    raw.as_ref().ok().map(|r| armor::assemble(r, t, l, armor_f))
                },
                &mut |i| make_plan(db, &install, &mut models.borrow_mut(), targets, i, db.tanks[i].top_loadout(), guide::Goal::AllRound).map(|p| p.setup),
            );
        });
    }

    fn tankopedia(&mut self, ui: &mut egui::Ui) {
        let Some(i) = self.selected else {
            ui.label("Pick a tank on the left.");
            return;
        };
        self.ensure_peers();
        self.ensure_guide();
        self.ensure_voices();
        let mut go_to = None;

        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if let Some(y) = self.tour.as_ref().and_then(|t| t.scroll) {
            area = area.vertical_scroll_offset(y);
        }
        scroll::show(ui, "tankopedia", area, |ui| {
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
                if let Some(v) = &mut self.voices {
                    v.button(ui, t);
                }
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing = egui::vec2(20.0, 4.0);
                // one two-line label each, so they wrap as whole items
                let kv = |ui: &mut egui::Ui, k: &str, v: String| {
                    let mut job = egui::text::LayoutJob::default();
                    let format = |size, color| egui::TextFormat::simple(egui::FontId::proportional(size), color);
                    job.append(&format!("{k}\n"), 0.0, format(12.0, ui.visuals().weak_text_color()));
                    job.append(&v, 0.0, format(14.0, ui.visuals().text_color()));
                    ui.label(ui.fonts_mut(|f| f.layout_job(job)))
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
                    let from = t.parent.filter(|_| t.parents.len() > 1).map(|p| format!(" from {}", db.tanks[p].name)).unwrap_or_default();
                    kv(ui, "Research XP", format!("{}{from}", thousands(xp)));
                }
                let c = Credits::of(t);
                kv(ui, "Credit coefficient", c.text()).on_hover_text(c.note());
                kv(ui, "ID", t.tank_id().map(|v| v.to_string()).unwrap_or_else(|| t.id.to_string()));
                kv(ui, "Game name", t.key.clone());
                kv(ui, "Crew", t.crew.join(", "));
            });

            // ------------------------------------------------ tech tree line
            if t.parent.is_some() || !t.children.is_empty() {
                ui.add_space(4.0);
                if self.routes.as_ref().is_none_or(|r| r.0 != i) {
                    let routes = db.research_routes(i);
                    let detours = db.detours(&routes);
                    self.routes = Some((i, routes, detours));
                }
                let routes = self.routes.as_ref().map(|r| &r.1[..]).unwrap_or_default();
                let detours = self.routes.as_ref().map(|r| &r.2[..]).unwrap_or_default();
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Tech tree");
                    if !t.children.is_empty() {
                        ui.label(RichText::new("leads to").weak());
                    }
                    for c in &t.children {
                        let ct = &db.tanks[*c];
                        // from this tank; it can cost something else from another one
                        let label = format!("{} {} ({} XP)", roman(ct.tier), ct.name, thousands(db.xp_from(i, *c).unwrap_or(0.0)));
                        if ui.link(label).clicked() {
                            go_to = Some(*c);
                        }
                    }
                });
                // tanks in a row; `from` is what the first one is researched from
                let mut steps = |ui: &mut egui::Ui, line: &[usize], from: Option<usize>| {
                    for (n, j) in line.iter().enumerate() {
                        let lt = &db.tanks[*j];
                        if n > 0 {
                            ui.label(RichText::new("›").weak());
                        }
                        let before = n.checked_sub(1).map(|k| line[k]).or(from);
                        let step = before.and_then(|b| db.xp_from(b, *j)).unwrap_or(0.0);
                        let tip = format!("{} XP • {} credits", thousands(step), thousands(lt.price));
                        if ui.selectable_label(*j == i, format!("{} {}", roman(lt.tier), lt.name)).on_hover_text(tip).clicked() && *j != i {
                            go_to = Some(*j);
                        }
                    }
                };
                if let Some(main) = routes.first() {
                    let (xp, credits) = db.line_cost(main);
                    ui.horizontal_wrapped(|ui| {
                        steps(ui, main, None);
                        ui.label(RichText::new(format!("{} XP, {} credits", thousands(xp), thousands(credits))).weak());
                        if detours.first().is_some_and(|d| d.xp > 0.0) {
                            ui.label(RichText::new("least XP").color(garage::ORANGE));
                        }
                    });
                    const SHOWN: usize = 6;
                    for d in detours.iter().take(SHOWN) {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("or").weak());
                            let from = d.instead.first().and_then(|f| main.iter().position(|x| x == f)).and_then(|p| p.checked_sub(1)).map(|p| main[p]);
                            steps(ui, &d.steps, from);
                            let name = |j: &usize| format!("{} {}", roman(db.tanks[*j].tier), db.tanks[*j].name);
                            let instead = match &d.instead[..] {
                                [] => "as an extra step".into(),
                                [one] => format!("instead of {}", name(one)),
                                [a, .., b] => format!("instead of {} to {}", name(a), name(b)),
                            };
                            ui.label(RichText::new(instead).weak());
                            if d.xp > 0.0 {
                                ui.label(RichText::new(format!("+{} XP", thousands(d.xp))).color(garage::ORANGE));
                            } else {
                                ui.label(RichText::new("same XP").color(garage::GREEN));
                            }
                        });
                    }
                    if detours.len() > SHOWN {
                        ui.weak(format!("and {} more, none of them cheaper", detours.len() - SHOWN));
                    }
                }
            }
            ui.separator();

            // ------------------------------------------------ modules
            let l = &mut self.loadout;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("MODULES").size(12.0).strong().color(Color32::WHITE));
                if ui.small_button("Stock").clicked() {
                    *l = t.stock_loadout();
                }
                if ui.small_button("Top").clicked() {
                    *l = t.top_loadout();
                }
                garage::mechanics(ui, db, t, *l, &mut self.icons);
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
            let mut skills_done = false;
            for row in cards.chunks_mut(per_row) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (kind, sel, items) in row {
                        module_card(ui, &mut self.icons, kind, width, sel, items);
                    }
                    if !skills_done && ui.available_width() >= 222.0 {
                        garage::skill_card(ui, db, t, &mut self.icons, 222.0);
                        skills_done = true;
                    }
                });
            }
            if !skills_done {
                garage::skill_card(ui, db, t, &mut self.icons, 222.0);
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

            ui.add_space(6.0);
            accel::show(ui, &s);

            ui.add_space(6.0);
            self.spot.show(ui, db, t, &s, &m, &mut self.icons);

            // ------------------------------------------------ shells
            ui.add_space(6.0);
            ui.strong("Shells");
            // wider than a narrow window: it slides sideways there
            scroll::show(ui, "shells", egui::ScrollArea::horizontal().id_salt("shells"), |ui| egui::Grid::new("shells").striped(true).spacing([18.0, 4.0]).show(ui, |ui| {
                for h in ["Type", "Name", "Damage", "Module", "Pen 50 m", "100 m", "200 m", "300 m", "Velocity", "Normal.", "Ricochet", "Range"] {
                    let l = ui.label(RichText::new(h).weak());
                    if h.ends_with("0 m") {
                        l.on_hover_text("The game's files have penetration up close and at 500 m. In between is worked out: full up to 100 m, then a straight line down.");
                    }
                }
                ui.end_row();
                for sh in &s.gun.shells {
                    ui.label(sh.kind_short());
                    ui.label(&sh.name);
                    ui.label(fmt0(sh.damage));
                    ui.label(fmt0(sh.module_damage));
                    for d in data::PEN_AT {
                        ui.label(format!("{} mm", fmt0(data::pen_at(sh.pen_near, sh.pen_far, d))));
                    }
                    ui.label(format!("{} m/s", fmt0(sh.speed)));
                    ui.label(format!("{}°", fmt0(sh.normalization)));
                    ui.label(format!("{}°", fmt0(sh.ricochet)));
                    ui.label(format!("{} m", fmt0(sh.max_distance)));
                    ui.end_row();
                }
            }));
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
        let mut clear = false;
        scroll::show(ui, "compare", egui::ScrollArea::both(), |ui| {
            egui::Grid::new("cmp").striped(true).min_col_width(120.0).spacing([24.0, 4.0]).show(ui, |ui| {
                clear = ui.button("Remove all").clicked();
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
                ui.label(RichText::new("Credit coefficient").weak());
                for t in &tanks {
                    let c = Credits::of(t);
                    ui.label(c.text()).on_hover_text(c.note());
                }
                ui.end_row();
                ui.label(RichText::new("Mechanics").weak());
                for t in &tanks {
                    let names: Vec<&str> =
                        db.catalog.mechanics.iter().filter(|m| t.mechanics.contains(&m.key)).map(|m| m.name.as_str()).collect();
                    ui.label(if names.is_empty() { "-".to_string() } else { names.join("\n") });
                }
                ui.end_row();
                for (id, label, better) in &order {
                    let label = if *id == "reload" { "Reload" } else { label.trim() };
                    ui.label(RichText::new(label).weak());
                    let vals: Vec<Option<&Row>> = per_tank.iter().map(|rs| rs.iter().find(|r| r.id == *id)).collect();
                    let nums: Vec<f64> = vals.iter().flatten().map(|r| r.value).collect();
                    let best = match better {
                        rows::Better::Higher => nums.iter().cloned().fold(f64::NAN, f64::max),
                        rows::Better::Lower => nums.iter().cloned().fold(f64::NAN, f64::min),
                        rows::Better::Neither => f64::NAN,
                    };
                    // nothing is best when they're all the same
                    let differ = nums.iter().any(|n| (n - nums[0]).abs() > 1e-9);
                    for v in vals {
                        match v {
                            Some(r) => {
                                let mut rt = RichText::new(r.text());
                                if differ && (best - r.value).abs() < 1e-9 {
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
        if clear {
            self.compare.clear();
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
        let own = armor::ShotShell::from(shell, stats.pen_near);

        // ---- the textured model and its camos, when this install has them
        if av.cam_for != Some(i) {
            av.camo = None;
            av.hung = None;
        }
        let there = match av.look.there {
            Some((tank, yes)) if tank == i => yes,
            _ => {
                let yes = skins::available(&install, t);
                av.look.there = Some((i, yes));
                yes
            }
        };
        let textured = av.textured && there;
        let id = format!("{}:{}", t.nation, t.key);
        let camos: Vec<usize> = if there { (0..db.camos.len()).filter(|&c| db.camos[c].tank == id).collect() } else { vec![] };

        // low tiers have none
        let gun_key = format!("{i}:{}:{}:{:?}", self.loadout.turret, self.loadout.gun, av.camo);
        let can_mark = match &av.look.marked {
            Some((k, yes)) if *k == gun_key => *yes,
            _ => {
                let yes = there && skins::has_marks(&install, t, self.loadout, av.camo.and_then(|c| db.camos.get(c)));
                av.look.marked = Some((gun_key, yes));
                yes
            }
        };

        #[cfg(debug_assertions)]
        if let (true, Ok(n)) = (av.cam_for != Some(i), std::env::var("BLITZKIT_DEMO_CAMO")) {
            av.camo = n.parse::<usize>().ok().and_then(|n| camos.get(n).copied());
        }

        // ---- controls
        let l = &mut self.loadout;
        let mut ss = own;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} {}", roman(t.tier), t.name));
            module_combo(ui, "Turret", "a_turret", &mut l.turret, t.turrets.iter().map(|m| (m.tier, m.name.as_str())));
            l.gun = l.gun.min(t.turrets[l.turret].guns.len() - 1);
            module_combo(ui, "Gun", "a_gun", &mut l.gun, t.turrets[l.turret].guns.iter().map(|m| (m.tier, m.name.as_str())));
        });
        ui.horizontal_wrapped(|ui| {
            if textured {
                ui.disable();
            }
            ui.label("Shot by");
            let tier = roman(t.tier);
            let one = |c: Class| match c {
                Class::Light => "light",
                Class::Medium => "medium",
                Class::Heavy => "heavy",
                _ => "TD",
            };
            let name = |s: Shooter| match s {
                Shooter::Own => "This tank's gun".to_string(),
                Shooter::Typical(c) => format!("Typical tier {tier} {}", one(c)),
            };
            egui::ComboBox::from_id_salt("a_shooter").width(170.0).selected_text(name(av.shooter)).show_ui(ui, |ui| {
                for s in std::iter::once(Shooter::Own).chain(Class::ALL.map(Shooter::Typical)) {
                    ui.selectable_value(&mut av.shooter, s, name(s));
                }
            });
            match av.shooter {
                Shooter::Own => {
                    let gun = &t.turrets[l.turret].guns[l.gun];
                    l.shell = l.shell.min(gun.shells.len().saturating_sub(1));
                    for (k, s) in gun.shells.iter().enumerate() {
                        let pen = s.pen_near * (1.0 + m.pen_pct(&s.kind) / 100.0);
                        ui.selectable_value(&mut l.shell, k, format!("{} {pen:.0} mm", s.kind_short())).on_hover_text(&s.name);
                    }
                }
                Shooter::Typical(c) => {
                    ui.selectable_value(&mut av.premium, false, "Standard ammo");
                    ui.selectable_value(&mut av.premium, true, "Premium ammo");
                    match guide::usual_shell(db, t.tier, Some(c), av.premium) {
                        Some(u) => {
                            ss = u;
                            ui.label(RichText::new(format!("{:.0} mm, the middle one of its class", u.pen)).weak());
                        }
                        None => {
                            ui.weak("No such tank at this tier, using this tank's gun.");
                        }
                    }
                }
            }
        });
        if av.cam_for != Some(i) {
            av.pose = Pose::None;
        }
        let mut new_pose = None;
        let mut best_angle = false;
        ui.horizontal_wrapped(|ui| {
            if there && ui.selectable_label(textured, "Textured").on_hover_text("The tank as the game draws it. Pick a camo on the right.").clicked() {
                av.textured = true;
            }
            for (mode, name, tip) in [
                (raster::ColorMode::Heat, "Heatmap", "Armor the shell has to beat at this angle"),
                (raster::ColorMode::Penetration, "Pen or bounce", "Whether the chosen shell goes in"),
                (raster::ColorMode::Thickness, "Thickness", "Plain plate thickness, no angles"),
            ] {
                if ui.selectable_label(!textured && av.mode == mode, name).on_hover_text(tip).clicked() {
                    av.mode = mode;
                    av.textured = false;
                }
            }
            if textured && can_mark {
                ui.separator();
                ui.toggle_value(&mut av.marks, "3 Gun Marks").on_hover_text("What you get for being in the top 5% of players on this tank. Same art and same spot on the barrel as in the game.");
            }
            if !textured {
                ui.separator();
                ui.weak("Show");
                ui.toggle_value(&mut av.layers.primary, "Primary armor");
                ui.toggle_value(&mut av.layers.spaced, "Spaced armor");
                ui.toggle_value(&mut av.show_gun, "Mantlet");
                ui.toggle_value(&mut av.show_barrel, "Barrel").on_hover_text("The barrel's real hitbox. Off = as if shells passed right through it.");
                ui.toggle_value(&mut av.show_tracks, "Tracks").on_hover_text("Tracks and wheels. A shell loses their armor once and flies on. Off = see the hull behind them.");
            }
            ui.separator();
            // the tank faces -Z, so "front" puts the camera at yaw 180
            for (label, yaw, pitch) in [("Front", 180.0f32, 0.05f32), ("Side", 90.0, 0.05), ("Rear", 0.0, 0.05), ("Top", 180.0, 1.45), ("3/4", 215.0, 0.35)] {
                if ui.button(label).clicked() {
                    new_pose = Some(Pose::None);
                    if let Some(c) = &mut av.cam {
                        c.yaw = yaw.to_radians();
                        c.pitch = pitch;
                    }
                }
            }
            for (p, label, tip) in [
                (Pose::HullDown, "Hull down", "On a ridge, gun all the way down, as the enemy sees you. Counts turret hits only."),
                (Pose::FaceHug, "Face hug", "Nose to nose, gun all the way up. Pick how tall the enemy is."),
                (Pose::GunBlock, "Gun block", "Move the gun and turret and see what the barrel stops"),
                (Pose::Wiggle, "Wiggle", "How far to swing the hull and turret in front of an enemy, and whether it helps"),
                (Pose::Bait, "Bait", "Roll out from behind a wall and back so he shoots at armor that holds. Shows if this tank can do it."),
            ] {
                if ui.selectable_label(av.pose == p, label).on_hover_text(tip).clicked() {
                    new_pose = Some(if av.pose == p { Pose::None } else { p });
                }
            }
            best_angle = !textured && ui.button("★ Best angle").on_hover_text("Turns the hull to where the fewest of these shots go in").clicked();
        });

        if best_angle {
            new_pose = Some(Pose::None);
        }
        if let Some(p) = new_pose {
            // Front, Side and so on only move the camera
            if p != Pose::None || av.pose != Pose::None {
                av.by_hand = false;
            }
            av.pose = p;
        }
        if av.cam_for != Some(i) {
            av.by_hand = false;
            av.grab = None;
        }

        // ---- geometry for this setup
        let pivot = armor::gun_pivot(t, self.loadout).unwrap_or([0.0, 2.0, 0.0]);
        // ---- gun block: the best position first, then sliders to try your own
        if av.pose == Pose::GunBlock {
            let l = self.loadout;
            let key = format!("{i} {l:?} {} {ss:?}", m.armor_f);
            if av.block.as_ref().is_none_or(|b| b.0 != key) {
                let b = guide::gun_block(raw, t, l, &ss, m.armor_f as f32);
                av.block = Some((key, b));
            }
            let best = av.block.as_ref().and_then(|b| b.1);
            if new_pose == Some(Pose::GunBlock) {
                av.show_barrel = true;
                av.aim = best.map(|b| (b.up, b.turn)).unwrap_or_default();
            }
            ui.horizontal_wrapped(|ui| {
                let Some(b) = best else {
                    ui.weak("No barrel model for this gun in the game files.");
                    return;
                };
                ui.add(egui::Slider::new(&mut av.aim.0, -stats.depression as f32..=stats.elevation as f32).fixed_decimals(0).suffix("°").text("gun up"));
                let (left, right) = t.turrets[l.turret].guns[l.gun].swing.unwrap_or((180.0, 180.0));
                ui.add(egui::Slider::new(&mut av.aim.1, -right as f32..=left as f32).fixed_decimals(0).suffix("°").text(if b.gun_only { "gun left" } else { "turret left" }));
                if ui.button("★ Best").on_hover_text("Where the barrel stops the most of these shells, with a level enemy straight ahead").clicked() {
                    av.aim = (b.up, b.turn);
                }
                if ui.button("Straight").on_hover_text("Gun level, pointing at the enemy").clicked() {
                    av.aim = (0.0, 0.0);
                }
                ui.add_space(8.0);
                ui.label(RichText::new(if b.works() {
                    let saves = b.saves().map(|w| format!(", mostly on the {w}")).unwrap_or_default();
                    format!("Best: {}. Stops {:.0}% of these shells{saves}.", b.pose(stats.depression, stats.elevation), b.what.stops * 100.0)
                } else {
                    "The barrel is too thin to stop this shell anywhere useful.".into()
                }).color(garage::ORANGE));
            });
        }
        // ---- wiggle: the swing that leaves the least open, played on the tank
        let mut swung = None;
        if av.pose == Pose::Wiggle {
            let l = self.loadout;
            let (hull, turret) = (stats.hull_traverse as f32, stats.turret_traverse as f32);
            let key = format!("{i} {l:?} {} {hull} {turret} {ss:?}", m.armor_f);
            if av.wiggle.as_ref().is_none_or(|b| b.0 != key) {
                av.wiggle = Some((key, guide::wiggle(raw, t, l, &ss, m.armor_f as f32, hull, turret)));
            }
            if new_pose == Some(Pose::Wiggle) {
                av.swing = (0.0, true);
            }
            if let Some(w) = av.wiggle.as_ref().and_then(|b| b.1) {
                let keep_up = if guide::gun_only(t, l) { hull } else { hull.min(turret) };
                ui.horizontal_wrapped(|ui| {
                    if w.helps() && ui.button(if av.swing.1 { "Pause" } else { "Play" }).clicked() {
                        av.swing.1 = !av.swing.1;
                        av.by_hand = false;
                    }
                    ui.label(RichText::new(w.say(keep_up)).color(garage::ORANGE));
                    ui.label(RichText::new(w.gain()).weak()).on_hover_text(
                        "Open = an aimed shot goes in there at least 3 times out of 4, landing within 15 cm of the aim.\nWorked out from the armor, with a level enemy straight ahead who shoots at a random moment.\nThe weakest spot stays weak. Swinging makes the open part smaller and harder to hold an aim on.",
                    );
                });
                if av.swing.1 {
                    if w.helps() {
                        av.swing.0 += ui.input(|i| i.stable_dt).min(0.05);
                        ui.ctx().request_repaint();
                    }
                    let (h, u) = w.at(av.swing.0, keep_up);
                    av.aim = (0.0, h + u);
                    swung = Some(h);
                }
            }
        }
        // ---- bait: out from behind a wall and back
        let mut baiting = None;
        if av.pose == Pose::Bait {
            let l = self.loadout;
            let key = format!("{i} {l:?} {} {ss:?}", m.armor_f);
            if av.bait.as_ref().is_none_or(|b| b.0 != key) {
                let b = bait::Bait::new(raw, t, l, &ss, m.armor_f as f32);
                av.bait_way = b.as_ref().and_then(|b| b.pick()).map(|b| b.way);
                av.bait = Some((key, b));
            }
            if new_pose == Some(Pose::Bait) {
                (av.swing, av.bait_view, av.by_hand) = ((0.0, true), true, false);
                (av.textured, av.mode) = (false, raster::ColorMode::Penetration);
            }
            if let Some(b) = av.bait.as_ref().and_then(|b| b.1.as_ref()) {
                let grade = |g: bait::Grade| match g {
                    bait::Grade::Yes => ("yes", garage::GREEN),
                    bait::Grade::Risky => ("risky", garage::ORANGE),
                    bait::Grade::No => ("no", garage::RED),
                };
                let before = av.bait_way;
                ui.horizontal_wrapped(|ui| {
                    if ui.button(if av.swing.1 { "Pause" } else { "Play" }).clicked() {
                        av.swing.1 = !av.swing.1;
                        (av.bait_view, av.by_hand) = (true, false);
                    }
                    for rear in [true, false] {
                        let Some(x) = b.best[rear as usize] else { continue };
                        let (word, color) = grade(x.grade);
                        let on = av.bait_way.is_some_and(|w| w.rear == rear);
                        let text = RichText::new(format!("{}: {word}", if rear { "Rear first" } else { "Nose first" })).color(if on { Color32::WHITE } else { color });
                        if ui.selectable_label(on, text).on_hover_text("Click for the best way to do it").clicked() {
                            av.bait_way = Some(x.way);
                            av.swing.0 = 0.0;
                        }
                    }
                    if let Some(w) = &mut av.bait_way {
                        let mut angle = w.angle as u32;
                        ui.add(egui::Slider::new(&mut angle, 10..=60).step_by(bait::STEP as f64).suffix("°").text("hull off him"));
                        w.angle = angle as usize;
                        ui.add(egui::Slider::new(&mut w.drive, 0.5..=bait::FAR).fixed_decimals(1).suffix(" m").text("roll out"));
                    }
                });
                if av.bait_way != before {
                    (av.bait_view, av.by_hand) = (true, false);
                }
                match av.bait_way {
                    Some(w) => {
                        let now = b.shown(w);
                        ui.horizontal_wrapped(|ui| {
                            let exact = now.grade() == bait::Grade::Yes && b.worst(w).grade() != bait::Grade::Yes;
                            let (text, color) = match now.grade() {
                                bait::Grade::Yes if exact => ("Only holds if you're exact.", garage::ORANGE),
                                bait::Grade::Yes => ("This holds.", garage::GREEN),
                                bait::Grade::Risky => ("Risky, some shots go in.", garage::ORANGE),
                                bait::Grade::No => ("Don't, he'll get through.", garage::RED),
                            };
                            ui.label(RichText::new(text).color(color).strong());
                            ui.label(format!("{}.", w.say()));
                            let far = b.limit(w).filter(|d| *d > 0.5 && now.grade() == bait::Grade::Yes).map(|d| format!(" Past {d:.1} m it opens up.")).unwrap_or_default();
                            let he = if ss.he { " HE still hurts without going in." } else { "" };
                            ui.label(RichText::new(format!("{:.1} m² shows, {:.0}% of hits on it go in.{far}{he}", now.seen, now.share * 100.0)).weak()).on_hover_text(
                                "Holds = at most 1 in 10 hits on what shows goes in, and there's no spot to aim at.\nFor \"Rear first\" and \"Nose first\" it also has to hold with the angle 5° off and 30 cm too far.\nWorked out from the armor, for a level enemy about 60 m away and a wall taller than your tank. Your turret looks at him.\nHe can still break a track, and then you're stuck out there.\nThe speed you see isn't the tank's own.",
                            );
                        });
                        if av.bait_view {
                            if av.swing.1 {
                                av.swing.0 += ui.input(|i| i.stable_dt).min(0.05);
                                ui.ctx().request_repaint();
                            }
                            let rolled = if av.swing.1 { bait::roll(av.swing.0, w.drive) } else { w.drive };
                            av.aim = (0.0, w.angle as f32);
                            baiting = Some((w, rolled));
                        }
                    }
                    None => {
                        ui.label("Nothing on this tank to bait with against this shell.");
                    }
                }
            }
        }
        let gun = &t.turrets[self.loadout.turret].guns[self.loadout.gun];
        let more = (stats.depression - gun.depression, stats.elevation - gun.elevation);
        let (up, turn) = match av.pose {
            _ if av.by_hand => av.aim,
            Pose::None => (0.0, 0.0),
            Pose::GunBlock | Pose::Wiggle | Pose::Bait => av.aim,
            Pose::HullDown => (-stats.depression as f32, 0.0),
            Pose::FaceHug => (stats.elevation as f32, 0.0),
        };
        let (up, turn) = gun.limit(up, turn, more);
        let gun_up = up.to_radians();
        let geo_key = format!("{i}:{}:{}:{}:{}:{}:{}:{}:{gun_up}:{turn}", self.loadout.turret, self.loadout.gun, self.loadout.chassis, m.armor_f, av.show_gun, av.show_barrel, av.show_tracks);
        if !av.drawn.starts_with(&format!("{geo_key}|")) {
            av.plates = armor::assemble(raw, t, self.loadout, m.armor_f as f32);
            guide::aim(&mut av.plates, t, self.loadout, gun_up.to_degrees(), turn);
            if !av.show_gun {
                av.plates.retain(|p| p.part != armor::Part::Gun);
            }
            if !av.show_barrel {
                av.plates.retain(|p| p.part != armor::Part::Barrel);
            }
            if !av.show_tracks {
                av.plates.retain(|p| p.part != armor::Part::Track);
            }
        }
        if av.plates.is_empty() {
            ui.label("No armor plates found for this module setup.");
            return;
        }
        // a view button also brings the camera back to the middle of the tank
        let recenter = new_pose == Some(Pose::None);
        if av.cam_for != Some(i) || av.cam.is_none() || recenter {
            let (mut lo, mut hi) = ([f32::MAX; 3], [f32::MIN; 3]);
            for p in av.plates.iter().filter(|p| p.part != armor::Part::Barrel) {
                for v in p.v {
                    for k in 0..3 {
                        lo[k] = lo[k].min(v[k]);
                        hi[k] = hi[k].max(v[k]);
                    }
                }
            }
            let center = armor::scale(armor::add(lo, hi), 0.5);
            let radius = armor::dot(armor::sub(hi, lo), armor::sub(hi, lo)).sqrt() / 2.0;
            let (yaw, pitch) = match av.cam {
                Some(c) if recenter => (c.yaw, c.pitch),
                _ => (215f32.to_radians(), 0.3),
            };
            av.cam = Some(raster::Camera { yaw, pitch, dist: radius * 2.6, target: center, fov: 0.6 });
            av.cam_for = Some(i);
        }

        match new_pose {
            Some(Pose::HullDown) => {
                // along the lowered barrel, so slightly from below
                av.cam = Some(raster::Camera { yaw: std::f32::consts::PI, pitch: gun_up, dist: 11.0, target: pivot, fov: 0.6 });
            }
            Some(Pose::GunBlock) => {
                // what a level enemy in front sees, far enough that the barrel isn't blown up
                av.cam = Some(raster::Camera { yaw: std::f32::consts::PI, pitch: 0.02, dist: 40.0, target: [0.0, pivot[1] * 0.68, 0.0], fov: 0.105 });
            }
            Some(Pose::FaceHug) => {
                // level with the gun, a bit over 2 m off the nose
                let nose = av.plates.iter().filter(|p| p.part == armor::Part::Hull).flat_map(|p| p.v).map(|v| v[2]).fold(0.0, f32::min);
                let dist = (pivot[2] - nose + 2.2).max(5.0);
                av.cam = Some(raster::Camera { yaw: std::f32::consts::PI, pitch: 0.0, dist, target: pivot, fov: 0.75 });
                av.hugger = None;
            }
            Some(Pose::Wiggle) => {
                // the whole tank stays in view as it turns
                let body = av.plates.iter().filter(|p| !matches!(p.part, armor::Part::Barrel | armor::Part::Track)).flat_map(|p| p.v);
                let (wide, top) = body.fold((0f32, 0f32), |(w, h), v| (w.max(v[0].hypot(v[2] * 0.6)), h.max(v[1])));
                let fov = 2.0 * (wide.max(top * 0.62) * 1.05 / 40.0).atan();
                av.cam = Some(raster::Camera { yaw: std::f32::consts::PI, pitch: 0.02, dist: 40.0, target: [0.0, top * 0.55, 0.0], fov });
            }
            _ => {}
        }
        // the hull swings by moving the enemy around it, the turret turns back to him
        if let (Some(h), Some(cam)) = (swung, &mut av.cam) {
            cam.yaw = (180.0 + h).to_radians();
        }
        // ---- face hug: how high the enemy's gun is
        if let (Pose::FaceHug, Some(cam)) = (av.pose, &mut av.cam) {
            let all = guide::gun_heights(db, i);
            let mut now = cam.eye()[1];
            // moved away from it by hand
            if av.hugger.is_some_and(|j| all.iter().all(|e| e.1 != j || (e.0 - now).abs() > 0.02)) {
                av.hugger = None;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Enemy gun height");
                let mut to = None;
                if ui.add(egui::Slider::new(&mut now, 1.2..=3.0).clamping(egui::SliderClamping::Never).fixed_decimals(2).suffix(" m")).changed() {
                    to = Some((now, None));
                }
                let mine = pivot[1];
                if ui.selectable_label(av.hugger.is_none() && (now - mine).abs() < 0.005, "Same as mine").on_hover_text(format!("{mine:.2} m")).clicked() {
                    to = Some((mine, None));
                }
                for (share, label, tip) in [(1, "Low", "1 in 10 sit this low or lower"), (5, "Middle", "The middle one"), (9, "Tall", "1 in 10 sit this high or higher")] {
                    let Some(&(h, j)) = all.get((all.len() * share / 10).min(all.len().saturating_sub(1))) else { continue };
                    let e = &db.tanks[j];
                    if ui.selectable_label(av.hugger == Some(j), label).on_hover_text(format!("{} {}, {h:.2} m\n{tip} of the tanks one tier up or down", roman(e.tier), e.name)).clicked() {
                        to = Some((h, Some(j)));
                    }
                }
                let name = av.hugger.map_or("Pick a tank".into(), |j| format!("{} {}", roman(db.tanks[j].tier), db.tanks[j].name));
                let list = egui::ComboBox::from_id_salt("hugger").width(190.0).height(400.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).selected_text(name);
                let open = list.show_ui(ui, |ui| {
                    let first = av.hug_search.is_none();
                    let typed = av.hug_search.get_or_insert_default();
                    let field = ui.add(egui::TextEdit::singleline(typed).hint_text("Search…").desired_width(240.0));
                    if first {
                        field.request_focus();
                    }
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    // lowest gun first, or the closest name while searching
                    let mut found = all.clone();
                    if !typed.trim().is_empty() {
                        let score = |j: usize| search::score(typed, &db.tanks[j].name, &db.tanks[j].key);
                        found.retain(|e| score(e.1).is_some());
                        found.sort_by_key(|e| score(e.1));
                    }
                    if found.is_empty() {
                        ui.weak("No such tank one tier up or down");
                    }
                    scroll::show(ui, "height", egui::ScrollArea::vertical().max_height(340.0), |ui| {
                        for (k, &(h, j)) in found.iter().enumerate() {
                            let e = &db.tanks[j];
                            if ui.selectable_label(av.hugger == Some(j), format!("{h:.2} m   {} {}", roman(e.tier), e.name)).clicked() || (enter && k == 0 && !typed.trim().is_empty()) {
                                to = Some((h, Some(j)));
                                ui.close();
                            }
                        }
                    });
                });
                if open.inner.is_none() {
                    av.hug_search = None;
                }
                if let Some((h, who)) = to {
                    cam.eye_at(h);
                    av.hugger = who;
                    now = h;
                }
                let d = now - mine;
                if d.abs() >= 0.05 {
                    ui.label(RichText::new(format!("{:.0} cm {} than yours", d.abs() * 100.0, if d > 0.0 { "higher" } else { "lower" })).weak());
                }
            });
        }
        if best_angle {
            let (a, _) = guide::bounce_angle(&av.plates, &ss);
            if let Some(c) = &mut av.cam {
                c.yaw = (180.0 + a as f32).to_radians();
                c.pitch = 0.05;
            }
        }

        // ---- everything this tank can wear, beside the painted model
        if textured {
            if av.wardrobe.as_ref().is_none_or(|w| w.0 != i) {
                av.wardrobe = Some((i, Wardrobe::new(&install, db, t)));
            }
            let wide = (ui.available_width() * 0.42).min(300.0);
            egui::Panel::right("wardrobe").frame(egui::Frame::new().inner_margin(egui::Margin { left: 14, ..Default::default() })).resizable(false).exact_size(wide).show(ui, |ui| {
                let Some((_, w)) = &av.wardrobe else { return };
                camo_list(ui, db, &mut self.icons, w, &mut av.camo, &mut av.hung, &mut av.camo_search, &mut av.play);
            });
        }

        // ---- modules and crew beside the model
        if !textured && ui.available_width() > 820.0 {
            egui::Panel::right("internals").frame(egui::Frame::new().inner_margin(egui::Margin { left: 14, ..Default::default() })).resizable(false).exact_size(345.0).show(ui, |ui| {
                scroll::show(ui, "modules", egui::ScrollArea::vertical(), |ui| garage::internals(ui, db, t, self.loadout));
            });
        }

        // ---- viewport
        let size = ui.available_size() - egui::vec2(0.0, 4.0);
        let (rect, resp) = ui.allocate_exact_size(size.max(egui::vec2(200.0, 150.0)), egui::Sense::click_and_drag());
        let bait_now = av.bait.as_ref().and_then(|b| b.1.as_ref());
        let mut wall = None;
        if let (Some((w, rolled)), Some(b), Some(cam)) = (baiting, bait_now, &mut av.cam) {
            let (c, edge) = b.view(w, rolled, rect.width() / rect.height());
            // zooming in by hand stays
            let zoom = if new_pose == Some(Pose::Bait) { c.dist } else { cam.dist };
            *cam = raster::Camera { dist: zoom, ..c };
            wall = Some((w, rolled, edge));
        }
        let cam = av.cam.as_mut().unwrap();
        let eye_cam = *cam;
        let (look_tris, plates) = (&av.look.tris, &av.plates);
        let pick = |at: egui::Pos2| -> Option<Grab> {
            let (dir, focal, right) = view_ray(&eye_cam, rect, at);
            let eye = eye_cam.eye();
            // the nearest thing under the mouse
            let near = |best: Option<(f32, armor::Part)>, v: &[[f32; 3]; 3], part: armor::Part| match armor::ray_hits(eye, dir, v) {
                Some(k) if best.is_none_or(|b| k < b.0) => Some((k, part)),
                _ => best,
            };
            let hit = if textured {
                look_tris.iter().fold(None, |b, t| near(b, &t.c.map(|c| c.at), t.part))
            } else {
                plates.iter().fold(None, |b, p| near(b, &p.v, p.part))
            };
            let (far, part) = hit?;
            let on_gun = matches!(part, armor::Part::Gun | armor::Part::Barrel);
            let fixed = guide::gun_only(t, self.loadout);
            // a TD's casemate is part of the hull
            if !on_gun && (part != armor::Part::Turret || fixed) {
                return None;
            }
            let ring = if fixed { pivot } else { armor::turret_pivot(t, self.loadout)? };
            let spot = armor::add(eye, armor::scale(dir, far));
            let r = armor::sub(spot, ring);
            // how far the spot moves on screen when the turret turns left. it should follow the
            // mouse, except where it comes straight at the camera and would spin like mad
            let reach = r[0].hypot(r[2]).max(0.8);
            let across = r[2] * right[0] - r[0] * right[2];
            let across = if across < -0.25 * reach { across.min(-0.6 * reach) } else { across.max(0.6 * reach) };
            let arm = armor::dot(armor::sub(spot, pivot), armor::sub(spot, pivot)).sqrt().max(1.5);
            let step = far / focal;
            Some(Grab { turn: (step / across).to_degrees().clamp(-0.35, 0.35), up: if on_gun { (step / arm).to_degrees() } else { 0.0 } })
        };
        let grabbed = if resp.drag_started() {
            ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).and_then(&pick)
        } else {
            av.grab.filter(|_| resp.dragged())
        };
        let over = grabbed.is_some() || (!resp.dragged() && resp.hover_pos().and_then(&pick).is_some());
        av.grab = grabbed;
        if resp.double_clicked() {
            av.by_hand = false;
            av.aim = (0.0, 0.0);
            if av.pose != Pose::GunBlock {
                av.pose = Pose::None;
            }
            ui.ctx().request_repaint();
        } else if resp.dragged() {
            (av.swing.1, av.bait_view) = (false, false);
            let d = resp.drag_delta();
            if let Some(g) = grabbed {
                av.aim = gun.limit(up - d.y * g.up, turn + d.x * g.turn, more);
                av.by_hand = av.pose != Pose::GunBlock;
                ui.ctx().request_repaint();
            } else {
                cam.yaw -= d.x * 0.01;
                cam.pitch = (cam.pitch + d.y * 0.01).clamp(-1.4, 1.5);
            }
        }
        if over {
            ui.ctx().set_cursor_icon(if resp.dragged() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab });
        }
        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            let height = cam.eye()[1];
            // two fingers on a touch screen
            let pinch = ui.input(|i| i.zoom_delta());
            if pinch != 1.0 {
                cam.dist = (cam.dist / pinch).clamp(1.0, 60.0);
            }
            if scroll != 0.0 {
                cam.dist = (cam.dist * (1.0 - scroll * 0.002)).clamp(1.0, 60.0);
            }
            // closer or further, but the enemy doesn't grow
            if av.pose == Pose::FaceHug && (pinch != 1.0 || scroll != 0.0) {
                cam.eye_at(height);
            }
        }
        let mut buttons = vec![];
        // a slow computer gets a coarser picture while the tank moves, sharp once it stops
        let now = [cam.yaw, cam.pitch, cam.dist, up, turn, cam.target[0] + cam.target[2] * 3.0];
        let moving = now != av.last_cam;
        av.last_cam = now;
        let coarse = moving && (if textured { av.look.took } else { av.took }) > 0.020;
        if coarse {
            ui.ctx().request_repaint();
        }
        let ppp = ui.ctx().pixels_per_point() * if coarse { 0.5 } else { 1.0 };

        // ---- camo buttons on the armor. The painted tank has its list
        if !camos.is_empty() && !textured && wall.is_none() {
            const D: f32 = 52.0;
            let step = D + 8.0;
            let rows = (((rect.height() - 40.0) / step) as usize).max(1);
            for (k, c) in std::iter::once(None).chain(camos.iter().copied().map(Some)).enumerate() {
                let at = rect.right_top() + egui::vec2(-10.0 - D / 2.0 - (k / rows) as f32 * step, 34.0 + D / 2.0 + (k % rows) as f32 * step);
                let r = egui::Rect::from_center_size(at, egui::Vec2::splat(D));
                let name = c.map_or("No camo", |c| &db.camos[c].name);
                let b = ui.interact(r, ui.scope_id().with(("camo", k)), egui::Sense::click()).on_hover_text_at_pointer(name).on_hover_cursor(egui::CursorIcon::PointingHand);
                if b.clicked() {
                    av.camo = c;
                    av.textured = true;
                }
                buttons.push((r, c, b.hovered()));
            }
        }
        // where it points, once it isn't straight ahead
        let aimed = (up.round() != 0.0 || turn.round() != 0.0).then(|| {
            let side = |v: f32, plus: &str, minus: &str| if v.round() == 0.0 { None } else { Some(format!("{:.0}° {}", v.abs(), if v > 0.0 { plus } else { minus })) };
            let what = if guide::gun_only(t, self.loadout) { "gun" } else { "turret" };
            let parts: Vec<String> = [side(turn, "left", "right").map(|s| format!("{what} {s}")), side(up, "up", "down").map(|s| format!("gun {s}"))].into_iter().flatten().collect();
            format!("{}   (double-click = straight)", parts.join(", "))
        });
        let show_aim = |p: &egui::Painter| {
            if let Some(a) = &aimed {
                p.text(rect.right_bottom() + egui::vec2(-10.0, -10.0), egui::Align2::RIGHT_BOTTOM, a, egui::FontId::proportional(13.0), Color32::from_gray(190));
            }
        };
        if textured {
            let (gun, turret) = (self.loadout.gun, self.loadout.turret);
            let (camo, hung) = (av.camo.and_then(|c| db.camos.get(c)), av.hung.and_then(|c| db.camos.get(c)));
            av.look.show(ui, rect, ppp, moving, av.cam.as_ref().unwrap(), &install, t, self.loadout, (camo, hung), av.marks, av.play, (gun_up.to_degrees(), turn), &format!("{i}:{turret}:{gun}:{:?}:{:?}:{}", av.camo, av.hung, av.marks));
            let p = ui.painter().with_clip_rect(rect);
            let name = camo.map(|c| &c.tank_name).filter(|n| !n.is_empty()).unwrap_or(&t.name);
            p.text(rect.min + egui::vec2(12.0, 8.0), egui::Align2::LEFT_TOP, name, egui::FontId::proportional(26.0), Color32::WHITE);
            p.text(rect.right_top() + egui::vec2(-10.0, 10.0), egui::Align2::RIGHT_TOP, "drag the turret or gun to aim, anywhere else to rotate", egui::FontId::proportional(12.0), Color32::from_gray(130));
            show_aim(&p);
            return;
        }
        let (w, h) = ((rect.width() * ppp) as usize, (rect.height() * ppp) as usize);
        let key = format!(
            "{geo_key}|{:?}|{:.4} {:.4} {:.3} {:.3?}|{w}x{h}|{:?}|{:?}|{} {} {} {}",
            av.pose, cam.yaw, cam.pitch, cam.dist, cam.target, av.mode, av.layers, ss.pen, ss.caliber, ss.damage, ss.normalization
        );
        if key != av.drawn || av.frame.is_none() {
            let began = std::time::Instant::now();
            let mut frame = raster::render(&av.plates, cam, w.max(1), h.max(1), &ss, av.mode, av.layers);
            let (all, turret) = frame.through(&av.plates, &ss);
            av.barrel = frame.block(&av.plates, &ss);
            av.share = if av.pose == Pose::HullDown { turret } else { all };
            let opts = egui::TextureOptions::LINEAR;
            match &mut av.texture {
                Some(tex) => tex.set(std::mem::take(&mut frame.image), opts),
                None => av.texture = Some(ui.ctx().load_texture("armor", std::mem::take(&mut frame.image), opts)),
            }
            if !coarse {
                av.took = began.elapsed().as_secs_f32();
            }
            av.frame = Some(frame);
            av.drawn = key;
        }
        if let Some(tex) = &av.texture {
            ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }

        // ---- how good this angle is, and what the colors mean
        let p = ui.painter().with_clip_rect(rect);
        let font = |s| egui::FontId::proportional(s);
        if let (Some((w, rolled, edge)), Some(b)) = (wall, bait_now) {
            let focal = rect.height() / 2.0 / (cam.fov / 2.0).tan();
            let x = (rect.center().x + edge * focal / cam.dist).clamp(rect.left(), rect.right());
            let side = if w.rear { rect.left() } else { rect.right() };
            p.rect_filled(egui::Rect::from_two_pos(egui::pos2(x, rect.top()), egui::pos2(side, rect.bottom())), 0.0, Color32::from_rgba_unmultiplied(74, 72, 68, 215));
            p.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], egui::Stroke::new(2.0, Color32::from_gray(150)));
            let at = rect.min + egui::vec2(12.0, 8.0);
            p.text(at, egui::Align2::LEFT_TOP, format!("{:.0}%", b.shown(w).share * 100.0), font(30.0), Color32::WHITE);
            p.text(at + egui::vec2(0.0, 36.0), egui::Align2::LEFT_TOP, "of hits on what shows go in", font(13.0), Color32::from_gray(190));
            // on the wall, out of the way
            let corner = if w.rear { rect.min + egui::vec2(12.0, 70.0) } else { rect.right_top() + egui::vec2(-182.0, 34.0) };
            b.map(&p, egui::Rect::from_min_size(corner, egui::vec2(170.0, 210.0)), w, rolled);
        } else if let Some(share) = av.share {
            let at = rect.min + egui::vec2(12.0, 8.0);
            p.text(at, egui::Align2::LEFT_TOP, format!("{:.0}%", share * 100.0), font(30.0), Color32::WHITE);
            p.text(at + egui::vec2(0.0, 36.0), egui::Align2::LEFT_TOP, if av.pose == Pose::HullDown { "of hits on the turret go in" } else { "of hits go in from here" }, font(13.0), Color32::from_gray(190));
            let mm = t.turrets[self.loadout.turret].guns[self.loadout.gun].barrel;
            if av.show_barrel && av.barrel.covers >= 0.005 {
                let mut lines = vec![format!("The barrel is {:.0}% of what they see", av.barrel.covers * 100.0)];
                lines.push(if av.barrel.stops > 0.005 {
                    format!("and stops {:.0}% of shots that would go in there", av.barrel.stops * 100.0)
                } else {
                    "but nothing would go in there, or it still does".into()
                });
                lines.push(match (ss.he, ss.explosive) {
                    (true, _) => "HE goes off on it".into(),
                    (_, true) => format!("-{mm:.0} mm pen, then HEAT loses half per meter"),
                    _ => format!("-{mm:.0} mm pen, then the shell flies on"),
                });
                for (k, line) in lines.into_iter().enumerate() {
                    let c = if k == 1 { Color32::from_rgb(236, 206, 130) } else { Color32::from_gray(190) };
                    p.text(at + egui::vec2(0.0, 60.0 + 17.0 * k as f32), egui::Align2::LEFT_TOP, line, font(13.0), c);
                }
            }
        }
        p.text(rect.right_top() + egui::vec2(-10.0, 10.0), egui::Align2::RIGHT_TOP, "drag the turret or gun to aim, anywhere else to rotate", font(12.0), Color32::from_gray(130));
        armor_legend(&p, rect, av.mode, ss.pen, av.plates.iter().filter(|p| !p.spaced).map(|p| p.thickness).fold(0.0, f32::max));

        if wall.is_none() {
            show_aim(&p);
        }
        camo_buttons(&p, ui.ctx(), &mut self.icons, &db.camos, &buttons);

        // ---- readout next to the mouse
        let (Some(pos), Some(frame)) = (resp.hover_pos(), &av.frame) else { return };
        let x = ((pos.x - rect.min.x) * ppp) as usize;
        let y = ((pos.y - rect.min.y) * ppp) as usize;
        if x >= frame.w || y >= frame.h {
            return;
        }
        let (barrel, track) = (frame.barrel_at(x, y), frame.track_at(x, y));
        let (hit_p, hit_s, gap) = match frame.pick(x, y) {
            Some(hit) => hit,
            None if barrel.is_some() || track.is_some() => (None, None, 0.0),
            None => return,
        };
        let mut lines: Vec<(String, Color32)> = vec![];
        if let Some((mm, _)) = barrel {
            let what = if ss.he { "HE goes off here".to_string() } else { format!("-{mm:.0} mm pen, flies on") };
            lines.push((format!("Barrel: {what}"), Color32::from_rgb(236, 206, 130)));
            if hit_p.is_none() {
                lines.insert(0, ("Only the barrel".into(), garage::GREEN));
                lines.push(("Nothing behind it here, no damage".into(), Color32::from_gray(170)));
            }
        }
        if let Some((mm, _)) = track {
            let what = if ss.he && hit_s.is_none() && barrel.is_none() { "HE goes off here".to_string() } else { format!("-{mm:.0} mm pen, flies on") };
            lines.push((format!("Track: {what}"), Color32::from_gray(200)));
            if hit_p.is_none() && barrel.is_none() {
                lines.insert(0, ("Only the track".into(), garage::ORANGE));
                lines.push(("Nothing behind it here, just track damage".into(), Color32::from_gray(170)));
            }
        }
        let spaced = hit_s.map(|j| (&av.plates[j], &frame.hits[j]));
        if let Some((pl, h)) = spaced {
            let what = if h.ricochet { "bounces".to_string() } else { format!("{:.0} mm effective", h.effective) };
            lines.push((format!("Spaced: {:.0} mm at {:.0}°, {what}", pl.thickness, h.angle.to_degrees()), Color32::from_rgb(170, 190, 230)));
        }
        if let Some(j) = hit_p {
            let (pl, h) = (&av.plates[j], &frame.hits[j]);
            let (chance, splash) = armor::shot_past_barrel(h, pl.thickness, spaced.map(|(_, h)| (h, gap)), frame.past(x, y), &ss);
            let bounce = h.ricochet && spaced.is_none() && barrel.is_none() && track.is_none();
            let head = if bounce { "Bounces".to_string() } else { format!("{:.0}% to pen", chance * 100.0) };
            let col = if chance > 0.66 { garage::GREEN } else if chance > 0.33 { garage::ORANGE } else { garage::RED };
            lines.insert(0, (head, col));
            let mut line = format!("{}: {:.0} mm at {:.0}°", pl.part.label(), pl.thickness, h.angle.to_degrees());
            if !bounce {
                line += &format!(", {:.0} mm effective", h.effective);
            }
            lines.push((line, Color32::WHITE));
            if h.three_cal {
                lines.push(("Shell is 3x the plate: can't bounce".into(), Color32::from_gray(170)));
            } else if h.two_cal {
                lines.push(("Shell is 2x the plate: extra normalization".into(), Color32::from_gray(170)));
            }
            if ss.he && splash > 0.0 {
                lines.push(("HE splash still does damage".into(), garage::ORANGE));
            }
        }
        let galleys: Vec<_> = lines
            .into_iter()
            .enumerate()
            .map(|(k, (t, c))| p.layout_no_wrap(t, font(if k == 0 { 16.0 } else { 13.0 }), c))
            .collect();
        let size = egui::vec2(
            galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 20.0,
            galleys.iter().map(|g| g.size().y + 2.0).sum::<f32>() + 14.0,
        );
        let mut at = pos + egui::vec2(18.0, 14.0);
        if at.x + size.x > rect.right() {
            at.x = pos.x - size.x - 12.0;
        }
        if at.y + size.y > rect.bottom() {
            at.y = pos.y - size.y - 12.0;
        }
        p.rect_filled(egui::Rect::from_min_size(at, size), 5.0, Color32::from_rgba_unmultiplied(14, 17, 21, 235));
        let mut y = at.y + 7.0;
        for g in galleys {
            let h = g.size().y;
            p.galley(egui::pos2(at.x + 10.0, y), g, Color32::WHITE);
            y += h + 2.0;
        }
    }
}

impl Look {
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        ui: &egui::Ui,
        rect: egui::Rect,
        ppp: f32,
        moving: bool,
        cam: &raster::Camera,
        install: &std::path::Path,
        t: &data::Tank,
        l: Loadout,
        (camo, hung): (Option<&skins::Camo>, Option<&skins::Camo>),
        marks: bool,
        play: bool,
        aim: (f32, f32),
        key: &str,
    ) {
        if self.key != key {
            self.key = key.to_string();
            let (tx, rx) = channel();
            let (install, t, camo, hung, ctx) = (install.to_path_buf(), t.clone(), camo.cloned(), hung.cloned(), ui.ctx().clone());
            std::thread::spawn(move || {
                let _ = tx.send(skins::load(&install, &t, l, camo.as_ref(), hung.as_ref(), marks));
                ctx.request_repaint();
            });
            self.loading = Some(rx);
        }
        // the old picture stays up until the new one is ready
        if let Some(m) = self.loading.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.loading = None;
            self.model = Some(m.map(Arc::new));
            self.posed.clear();
        }
        let center = |text: &str, c: Color32| ui.painter().with_clip_rect(rect).text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(15.0), c);
        let m = match &self.model {
            None => {
                center("Loading...", Color32::from_gray(150));
                return;
            }
            Some(Err(e)) => {
                center(&format!("Couldn't load this tank's model: {e}"), Color32::LIGHT_RED);
                return;
            }
            Some(Ok(m)) => m,
        };
        if self.loading.is_none() {
            let posed = format!("{key}|{aim:?}");
            if posed != self.posed {
                let mut tris = m.tris.clone();
                paint::pose(&mut tris, t, l, aim.0, aim.1);
                self.tris = Arc::new(tris);
                self.posed = posed;
            }
            // once it stands still, twice as sharp each way, so edges come out smooth
            let animated = play && m.paint.as_ref().is_some_and(|p| p.0.motion.is_some());
            // 30 pictures a second
            let time = if animated { (ui.input(|i| i.time) * 30.0).floor() / 30.0 } else { 0.0 };
            if animated {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(15));
            } else {
                self.next = None;
            }
            let sharp = !moving && !animated && self.took < 0.080;
            let k = ppp * if sharp { 2.0 } else if animated && !moving && self.took > 0.030 { 0.6 } else { 1.0 };
            let (w, h) = (((rect.width() * k) as usize).clamp(1, 7680), ((rect.height() * k) as usize).clamp(1, 4320));
            let drawn = format!("{}|{:.4} {:.4} {:.3} {:?}|{w}x{h}|{time:.3}", self.posed, cam.yaw, cam.pitch, cam.dist, cam.target);
            let mut ready = None;
            if let Some(rx) = &self.next {
                match rx.try_recv() {
                    Ok(done) => (ready, self.next) = (Some(done), None),
                    Err(TryRecvError::Disconnected) => self.next = None,
                    Err(TryRecvError::Empty) => {}
                }
            }
            if drawn != self.drawn && self.next.is_none() {
                let (model, tris, cam) = (m.clone(), self.tris.clone(), cam.clone());
                let px = (w * h) as f32 / (rect.area() * ui.ctx().pixels_per_point().powi(2)).max(1.0);
                let draw = move || {
                    let began = std::time::Instant::now();
                    let image = paint::render(&model, &tris, &cam, w, h, time as f32);
                    (image, began.elapsed().as_secs_f32() / px)
                };
                if animated {
                    let (tx, rx) = channel();
                    let ctx = ui.ctx().clone();
                    std::thread::spawn(move || {
                        let _ = tx.send(draw());
                        ctx.request_repaint();
                    });
                    self.next = Some(rx);
                } else {
                    ready = Some(draw());
                }
                self.drawn = drawn;
                if !sharp && !animated {
                    ui.ctx().request_repaint();
                }
            }
            if let Some((image, took)) = ready {
                self.took = took;
                match &mut self.texture {
                    Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                    None => self.texture = Some(ui.ctx().load_texture("textured tank", image, egui::TextureOptions::LINEAR)),
                }
            }
        }
        if let Some(tex) = &self.texture {
            ui.painter().image(tex.id(), rect, egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::WHITE);
        }
        if let (Some(Ok(m)), true) = (&self.model, self.loading.is_none()) {
            let bare = m.paint.is_none() || m.materials.iter().all(|m| m.cover.is_none());
            let what = match (camo, hung) {
                (Some(c), _) if c.kind == skins::Kind::Pattern && bare => "This camo's pictures aren't",
                (_, Some(_)) if m.unhung => "This attachment's model isn't",
                _ => return,
            };
            let at = rect.left_bottom() + egui::vec2(12.0, -10.0);
            ui.painter().with_clip_rect(rect).text(at, egui::Align2::LEFT_BOTTOM, format!("{what} in your game folder, so it can't be shown."), egui::FontId::proportional(13.0), garage::ORANGE);
        }
    }
}

/// The searchable list of camos and attachments. A click puts one on, another takes it off.
#[allow(clippy::too_many_arguments)]
fn camo_list(ui: &mut egui::Ui, db: &data::Db, icons: &mut Icons, w: &Wardrobe, camo: &mut Option<usize>, hung: &mut Option<usize>, typed: &mut String, play: &mut bool) {
    const ROW: f32 = 46.0;
    ui.label(RichText::new("CAMOS AND ATTACHMENTS").size(12.0).strong().color(Color32::WHITE));
    ui.add(egui::TextEdit::singleline(typed).hint_text("Name, or animated, special…").desired_width(f32::INFINITY));
    ui.horizontal(|ui| {
        if ui.add_enabled(camo.is_some() || hung.is_some(), egui::Button::new("Take all off")).clicked() {
            (*camo, *hung) = (None, None);
        }
        if camo.is_some_and(|c| w.animated.contains(&c)) {
            ui.checkbox(play, "Play animation");
        }
    });
    enum Row {
        Title(&'static str, usize),
        Camo(usize),
    }
    let mut rows = vec![];
    if typed.trim().is_empty() {
        for (title, list) in &w.groups {
            rows.push(Row::Title(title, list.len()));
            rows.extend(list.iter().map(|c| Row::Camo(*c)));
        }
    } else {
        let fits = |c: usize| {
            let it = &db.camos[c];
            search::labeled(typed, &it.name, &it.key, &w.labels(it, c))
        };
        let mut found: Vec<_> = w.groups.iter().flat_map(|g| &g.1).filter_map(|&c| Some((fits(c)?, c))).collect();
        found.sort_by_key(|f| f.0);
        rows.extend(found.into_iter().map(|f| Row::Camo(f.1)));
    }
    if rows.is_empty() {
        ui.weak("Nothing here fits this tank");
    }
    ui.spacing_mut().item_spacing.y = 2.0;
    scroll::show_rows(ui, "camos", egui::ScrollArea::vertical().auto_shrink([false, false]), ROW, rows.len(), |ui, range| {
        for row in &rows[range] {
            let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW), egui::Sense::click());
            let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            let c = match row {
                Row::Title(title, n) => {
                    p.text(rect.left_bottom() + egui::vec2(0.0, -6.0), egui::Align2::LEFT_BOTTOM, format!("{title} ({n})"), egui::FontId::proportional(13.0), Color32::from_gray(160));
                    continue;
                }
                Row::Camo(c) => *c,
            };
            let it = &db.camos[c];
            let slot = if it.kind == skins::Kind::Attachment { &mut *hung } else { &mut *camo };
            let on = *slot == Some(c);
            if resp.clicked() {
                *slot = (!on).then_some(c);
            }
            if on || resp.hovered() {
                p.rect_filled(rect, 5.0, if on { Color32::from_rgb(92, 58, 12) } else { Color32::from_rgb(44, 50, 59) });
            }
            let square = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 3.0), egui::Vec2::splat(ROW - 6.0));
            let pic = match w.swatches.get(&c) {
                Some(path) => icons.thumb(ui.ctx(), path, true, square.width()),
                None => icons.thumb(ui.ctx(), &it.icon, false, square.width()),
            };
            match pic {
                Thumb::Waiting => {
                    p.rect_filled(square, 5.0, Color32::from_rgb(38, 43, 51));
                }
                Thumb::Ready(tex) => {
                    let whole = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                    p.add(egui::epaint::RectShape::filled(square, 5.0, Color32::WHITE).with_texture(tex.id(), whole));
                }
                Thumb::Missing => {
                    p.rect_filled(square, 5.0, Color32::from_rgb(38, 43, 51));
                    p.text(square.center(), egui::Align2::CENTER_CENTER, it.name.chars().take(2).collect::<String>(), egui::FontId::proportional(13.0), Color32::from_gray(150));
                }
            }
            let mut job = egui::text::LayoutJob::simple(it.name.clone(), egui::FontId::proportional(14.0), Color32::from_gray(if on { 255 } else { 215 }), rect.right() - square.right() - 16.0);
            job.wrap.max_rows = if w.animated.contains(&c) { 1 } else { 2 };
            let g = p.layout_job(job);
            let mut at = egui::pos2(square.right() + 10.0, rect.center().y - g.size().y / 2.0);
            if w.animated.contains(&c) {
                at.y -= 8.0;
                p.text(at + egui::vec2(0.0, 18.0), egui::Align2::LEFT_TOP, "animated", egui::FontId::proportional(12.0), Color32::from_rgb(120, 180, 235));
            }
            p.galley(at, g, Color32::WHITE);
            resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(&it.name);
        }
    });
}

/// The direction from the camera through a point on screen, points per metre at
/// one metre away, and which way is right.
fn view_ray(cam: &raster::Camera, rect: egui::Rect, at: egui::Pos2) -> ([f32; 3], f32, [f32; 3]) {
    use armor::{add, cross, normalize, scale, sub};
    let fwd = normalize(sub(cam.target, cam.eye()));
    let right = normalize(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let focal = rect.height() / 2.0 / (cam.fov / 2.0).tan();
    let d = (at - rect.center()) / focal;
    (normalize(add(fwd, add(scale(right, d.x), scale(up, -d.y)))), focal, right)
}

/// The round camo buttons on the armor: (where, which camo, hovered).
fn camo_buttons(p: &egui::Painter, ctx: &egui::Context, icons: &mut Icons, camos: &[skins::Camo], buttons: &[(egui::Rect, Option<usize>, bool)]) {
    for &(r, c, hovered) in buttons {
        let round = r.width() / 2.0;
        p.circle_filled(r.center(), round, if hovered { Color32::from_rgb(58, 64, 74) } else { Color32::from_rgb(38, 43, 51) });
        let tex = c.and_then(|c| icons.picture(ctx, &camos[c].icon, r.width()));
        match (tex, c) {
            (Some(tex), _) => {
                let shape = egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(tex.id(), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)));
                p.add(shape);
            }
            (None, c) => {
                // a camo without a picture gets its first letters
                let text = c.map_or("Stock".to_string(), |c| camos[c].name.chars().take(3).collect());
                p.text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), Color32::from_gray(210));
            }
        }
        let line = egui::Stroke::new(1.0, Color32::from_gray(if hovered { 150 } else { 80 }));
        p.circle_stroke(r.center(), round, line);
    }
}

/// The color key in the bottom left of the armor view.
fn armor_legend(p: &egui::Painter, rect: egui::Rect, mode: raster::ColorMode, pen: f32, thickest: f32) {
    let rgb = |c: [f32; 3]| Color32::from_rgb((c[0] * 255.0) as u8, (c[1] * 255.0) as u8, (c[2] * 255.0) as u8);
    let font = egui::FontId::proportional(12.0);
    let grey = Color32::from_gray(200);
    let base = rect.left_bottom() + egui::vec2(12.0, -34.0);
    let swatches = |list: &[(Color32, &str)], mut x: f32| {
        for (c, name) in list {
            p.rect_filled(egui::Rect::from_min_size(egui::pos2(x, base.y), egui::vec2(12.0, 12.0)), 2.0, *c);
            let r = p.text(egui::pos2(x + 17.0, base.y + 6.0), egui::Align2::LEFT_CENTER, *name, font.clone(), grey);
            x = r.right() + 14.0;
        }
    };
    const W: f32 = 300.0;
    let bar = |color: &dyn Fn(f32) -> [f32; 3]| {
        for k in 0..W as usize {
            let r = egui::Rect::from_min_size(base + egui::vec2(k as f32, 0.0), egui::vec2(1.5, 12.0));
            p.rect_filled(r, 0.0, rgb(color(k as f32 / W)));
        }
    };
    let tick = |k: f32, text: String| {
        let at = base + egui::vec2(k * W, 15.0);
        let align = if k < 0.05 { egui::Align2::LEFT_TOP } else if k > 0.95 { egui::Align2::RIGHT_TOP } else { egui::Align2::CENTER_TOP };
        p.text(at, align, text, font.clone(), grey);
    };
    match mode {
        raster::ColorMode::Heat => {
            p.text(base - egui::vec2(0.0, 6.0), egui::Align2::LEFT_BOTTOM, "Armor to beat at this angle", font.clone(), grey);
            bar(&|k| raster::heat_color(k * 2.0));
            tick(0.0, "0".into());
            tick(0.5, format!("{pen:.0} mm = its pen"));
            tick(1.0, format!("{:.0}+", pen * 2.0));
            swatches(&[(rgb(raster::BOUNCE), "bounces")], base.x + W + 16.0);
        }
        raster::ColorMode::Thickness => {
            p.text(base - egui::vec2(0.0, 6.0), egui::Align2::LEFT_BOTTOM, "Plate thickness", font.clone(), grey);
            bar(&raster::heat);
            tick(0.0, "0".into());
            tick(1.0, format!("{thickest:.0} mm"));
        }
        raster::ColorMode::Penetration => swatches(
            &[
                (Color32::from_rgb(0, 216, 0), "pens"),
                (Color32::from_rgb(216, 0, 0), "doesn't"),
                (Color32::from_rgb(216, 0, 216), "bounces"),
                (Color32::from_rgb(216, 85, 0), "HE splash"),
                (Color32::from_rgb(158, 173, 209), "spaced armor in front"),
            ],
            base.x,
        ),
    }
}

// ------------------------------------------------------------------ widgets

/// One line of the tank list: flag, class, tier, name.
fn tank_row(ui: &mut egui::Ui, icons: &mut Icons, t: &Tank, selected: bool, stat: Option<&str>) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &t.name));
    let bg = if selected {
        Color32::from_rgb(150, 86, 0)
    } else if resp.hovered() {
        Color32::from_white_alpha(12)
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, 4.0, bg);
    let color = if selected { Color32::WHITE } else { filters::kind_color(t) };
    let slot = |x: f32, w: f32| egui::Rect::from_min_size(rect.min + egui::vec2(x, 0.0), egui::vec2(w, 24.0));
    filters::picture(ui, icons, &format!("Gfx/Lobby/flags/flag_filter_{}", t.nation), slot(4.0, 24.0), 22.0, Color32::WHITE, &nation_label(&t.nation));
    filters::picture(ui, icons, &filters::class_icon(t.class), slot(30.0, 18.0), 15.0, color, t.class.label());
    let font = egui::FontId::proportional(14.0);
    ui.painter().text(slot(48.0, 28.0).center(), egui::Align2::CENTER_CENTER, roman(t.tier), font.clone(), color);
    // the stat the list is sorted by, on the right
    let mut name_area = rect;
    if let Some(s) = stat {
        let r = ui.painter().text(rect.right_center() - egui::vec2(10.0, 0.0), egui::Align2::RIGHT_CENTER, s, font.clone(), Color32::from_rgb(170, 225, 160));
        name_area.max.x = r.left() - 6.0;
    }
    ui.painter().with_clip_rect(name_area).text(slot(80.0, 0.0).left_center(), egui::Align2::LEFT_CENTER, &t.name, font, color);
    resp.on_hover_text(format!("{} {} • {} • {}", nation_label(&t.nation), t.class.label(), t.type_label(), t.key))
}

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
    // Columns are as wide as their own text, so a wide one can use a narrow one's
    // room. What's left over goes between them, measured on the previous frame.
    let gaps = columns.len().saturating_sub(1).max(1) as f32;
    let id = egui::Id::new("stat columns");
    let text_width: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(ui.available_width() - 14.0 * gaps);
    let gap = ((ui.available_width() - text_width) / gaps).clamp(8.0, 40.0);
    let mut used = 0.0;
    let stacked = ui.ctx().content_rect().width() < NARROW;
    let body = |ui: &mut egui::Ui| {
        if !stacked {
            ui.spacing_mut().item_spacing.x = gap;
        }
        for (k, part, rows) in &columns {
            let column = ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // a blank heading keeps continued columns level with the first
                let title = if *part == 1 { names[*k] } else { "" };
                stat_section(ui, &format!("{}{part}", names[*k]), title, rows, peers);
            });
            used += column.response.rect.width();
        }
    };
    if stacked { ui.vertical(body) } else { ui.horizontal_top(body) };
    if (used - text_width).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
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
                    ui.label(RichText::new(format!("{rank}/{of}")).small().color(color));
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

/// The best setup for a tank, from its own armor and that of the heavies it meets.
fn make_plan(
    db: &Db,
    install: &std::path::Path,
    raw: &mut HashMap<usize, Result<armor::RawModel, String>>,
    targets: &mut Option<(u32, Vec<Vec<armor::Plate>>)>,
    i: usize,
    l: Loadout,
    goal: guide::Goal,
) -> Option<guide::Plan> {
    let t = &db.tanks[i];
    let own = raw.entry(i).or_insert_with(|| armor::load_raw(install, t));
    let front = own.as_ref().ok().zip(guide::usual_shell(db, t.tier, None, false)).and_then(|(r, s)| guide::front(r, t, l, &s));
    if targets.as_ref().is_none_or(|x| x.0 != t.tier) {
        let mut plates = vec![];
        for j in guide::target_tanks(db, t.tier, 10) {
            let o = &db.tanks[j];
            if let Ok(r) = raw.entry(j).or_insert_with(|| armor::load_raw(install, o)) {
                plates.push(armor::assemble(r, o, o.top_loadout(), 1.0));
            }
        }
        *targets = Some((t.tier, plates));
    }
    let gain = targets.as_ref().and_then(|x| guide::pen_gain(t, l, &x.1));
    guide::plan(db, i, l, goal, front, gain)
}
