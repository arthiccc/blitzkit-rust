//! Ping: the game's servers, your router and the internet side by side, and a
//! plain answer to where lag comes from. Nothing is sent until you press Start.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Ui, vec2};

use crate::dvpl;
use crate::garage::{GREEN, ORANGE, RED};

/// Pings per target: one every half second, ten minutes back.
const EVERY: Duration = Duration::from_millis(500);
const KEEP: usize = 1200;
/// An answer later than this counts as lost.
const TIMEOUT_MS: u32 = 1000;
/// Cloudflare's public DNS, which answers pings nearly everywhere.
const INTERNET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub name: String,
    /// (cluster like C0, address)
    pub servers: Vec<(String, String)>,
}

/// The servers the game itself connects to, from its region list.
pub fn regions(install: &Path) -> Vec<Region> {
    dvpl::read_string(&install.join("Data").join("regions_publish.yaml.dvpl")).map(|s| parse_regions(&s)).unwrap_or_default()
}

fn parse_regions(src: &str) -> Vec<Region> {
    let mut out: Vec<Region> = vec![];
    let (mut inside, mut hosts, mut cluster) = (false, false, String::new());
    for line in src.lines() {
        let text = line.trim();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let depth = line.len() - line.trim_start().len();
        match depth {
            0 => inside = text == "Regions:",
            4 if inside => {
                hosts = false;
                out.push(Region { name: text.trim_end_matches(':').to_string(), servers: vec![] });
            }
            8 if inside => hosts = text == "hosts:",
            // EU_C0:
            12 if hosts => cluster = text.trim_end_matches(':').rsplit('_').next().unwrap_or("").to_string(),
            _ if hosts => {
                if let (Some(url), Some(r)) = (text.strip_prefix("url:"), out.last_mut()) {
                    r.servers.push((cluster.clone(), url.trim().trim_matches('"').split(':').next().unwrap_or("").to_string()));
                }
            }
            _ => {}
        }
    }
    // some regions share another one's servers
    let mut seen: Vec<Vec<(String, String)>> = vec![];
    out.retain(|r| {
        let new = !r.servers.is_empty() && !seen.contains(&r.servers);
        seen.push(r.servers.clone());
        new
    });
    out.sort_by_key(|r| r.name.clone());
    out
}

// ------------------------------------------------------------------ one ping

/// Who answered and how long it took. `ttl` 1 makes the first stop answer.
#[cfg(windows)]
fn ping(to: Ipv4Addr, ttl: u8) -> Option<(Ipv4Addr, f32)> {
    use std::ffi::c_void;
    #[repr(C)]
    struct Options {
        ttl: u8,
        tos: u8,
        flags: u8,
        size: u8,
        data: *mut u8,
    }
    #[repr(C)]
    struct Reply {
        address: u32,
        status: u32,
        time: u32,
        size: u16,
        reserved: u16,
        data: *mut c_void,
        options: Options,
    }
    // the same call ping.exe uses, needs no admin rights
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn IcmpCreateFile() -> *mut c_void;
        fn IcmpCloseHandle(handle: *mut c_void) -> i32;
        fn IcmpSendEcho(handle: *mut c_void, to: u32, data: *const c_void, size: u16, options: *const Options, reply: *mut c_void, reply_size: u32, timeout: u32) -> u32;
    }
    const TTL_EXPIRED: u32 = 11013;
    let data = [0u8; 32];
    // u64 so it's aligned for Reply, with room for the data and an error
    let mut buffer = [0u64; 32];
    let options = Options { ttl, tos: 0, flags: 0, size: 0, data: std::ptr::null_mut() };
    // SAFETY: the buffers outlive the call and their real sizes are passed
    unsafe {
        let handle = IcmpCreateFile();
        if handle.is_null() || handle as isize == -1 {
            return None;
        }
        let began = Instant::now();
        let n = IcmpSendEcho(handle, u32::from_ne_bytes(to.octets()), data.as_ptr().cast(), data.len() as u16, &options, buffer.as_mut_ptr().cast(), size_of_val(&buffer) as u32, TIMEOUT_MS);
        let took = began.elapsed().as_secs_f32() * 1000.0;
        IcmpCloseHandle(handle);
        if n == 0 {
            return None;
        }
        let reply = &*buffer.as_ptr().cast::<Reply>();
        let ok = reply.status == 0 || (ttl == 1 && reply.status == TTL_EXPIRED);
        ok.then(|| (Ipv4Addr::from(reply.address.to_ne_bytes()), took))
    }
}

#[cfg(not(windows))]
fn ping(to: Ipv4Addr, ttl: u8) -> Option<(Ipv4Addr, f32)> {
    let out = std::process::Command::new("ping").args(["-c1", "-W1", "-t", &ttl.to_string(), &to.to_string()]).output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if ttl == 1 {
        let who = text.split_whitespace().filter_map(|w| w.trim_matches(|c| "():".contains(c)).parse().ok()).find(|a| *a != to);
        return who.map(|a| (a, 0.0));
    }
    let ms = text.split("time=").nth(1)?.split_whitespace().next()?.parse().ok()?;
    Some((to, ms))
}

// ------------------------------------------------------------------ measuring

#[derive(Clone, PartialEq)]
enum Target {
    /// the first stop on the way out
    First,
    Internet,
    Server(String),
}

#[derive(Default)]
struct Data {
    ip: Option<Ipv4Addr>,
    /// milliseconds, None = lost
    pings: VecDeque<Option<f32>>,
    /// why there's nothing to show
    problem: Option<&'static str>,
}

struct Line {
    name: String,
    target: Target,
    data: Arc<Mutex<Data>>,
}

struct Run {
    region: usize,
    lines: Vec<Line>,
    stop: Arc<AtomicBool>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn find(target: &Target) -> Option<Ipv4Addr> {
    match target {
        Target::First => (0..3).find_map(|_| ping(INTERNET, 1)).map(|r| r.0),
        Target::Internet => Some(INTERNET),
        Target::Server(host) => (host.as_str(), 0).to_socket_addrs().ok()?.find_map(|a| match a.ip() {
            IpAddr::V4(ip) => Some(ip),
            _ => None,
        }),
    }
}

fn measure(target: Target, data: &Mutex<Data>, stop: &AtomicBool) {
    let (mut ip, mut checks) = (None, 0u32);
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let Some(to) = ip else {
            ip = find(&target);
            let mut d = data.lock().unwrap();
            d.ip = ip;
            d.problem = match (ip, &target) {
                (Some(_), _) => None,
                (None, Target::First) => Some("doesn't answer pings"),
                (None, _) => Some("address not found, are you online?"),
            };
            drop(d);
            if ip.is_none() {
                std::thread::sleep(EVERY * 4);
            }
            continue;
        };
        // the first stop changes when a VPN goes on or off
        checks += 1;
        if target == Target::First && checks % 40 == 0 {
            if let Some(now) = find(&target).filter(|now| *now != to) {
                ip = Some(now);
                *data.lock().unwrap() = Data { ip, ..Data::default() };
                continue;
            }
        }
        let got = ping(to, 128).map(|r| r.1);
        let mut d = data.lock().unwrap();
        d.pings.push_back(got);
        if d.pings.len() > KEEP {
            d.pings.pop_front();
        }
        drop(d);
        std::thread::sleep(EVERY.saturating_sub(began.elapsed()));
    }
}

impl Run {
    fn start(regions: &[Region], region: usize) -> Run {
        let mut lines = vec![("Router".to_string(), Target::First), ("Internet".to_string(), Target::Internet)];
        if let Some(r) = regions.get(region) {
            lines.extend(r.servers.iter().map(|(c, host)| (format!("{} {c}", r.name), Target::Server(host.clone()))));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let lines = lines
            .into_iter()
            .map(|(name, target)| {
                let data = Arc::new(Mutex::new(Data::default()));
                let (d, s, t) = (data.clone(), stop.clone(), target.clone());
                std::thread::spawn(move || measure(t, &d, &s));
                Line { name, target, data }
            })
            .collect();
        Run { region, lines, stop }
    }
}

// ------------------------------------------------------------------ what it means

#[derive(Clone, Copy, Default, Debug, PartialEq)]
struct Numbers {
    count: usize,
    now: Option<f32>,
    avg: f32,
    min: f32,
    max: f32,
    /// 0..100
    loss: f32,
    /// average step from one ping to the next
    jitter: f32,
}

fn numbers<'a>(pings: impl Iterator<Item = &'a Option<f32>>) -> Numbers {
    let all: Vec<Option<f32>> = pings.copied().collect();
    let got: Vec<f32> = all.iter().flatten().copied().collect();
    let mean = |v: &mut dyn Iterator<Item = f32>, n: usize| if n > 0 { v.sum::<f32>() / n as f32 } else { 0.0 };
    Numbers {
        count: all.len(),
        now: all.last().copied().flatten(),
        avg: mean(&mut got.iter().copied(), got.len()),
        min: got.iter().copied().reduce(f32::min).unwrap_or(0.0),
        max: got.iter().copied().fold(0.0, f32::max),
        loss: if all.is_empty() { 0.0 } else { (all.len() - got.len()) as f32 * 100.0 / all.len() as f32 },
        jitter: mean(&mut got.windows(2).map(|w| (w[1] - w[0]).abs()), got.len().saturating_sub(1)),
    }
}

impl Numbers {
    fn lossy(&self) -> bool {
        self.loss >= 2.0
    }
    /// far above its own best, so something on the way is full
    fn slow(&self) -> bool {
        self.avg > (self.min * 2.5).max(self.min + 40.0)
    }
    fn bad(&self) -> bool {
        self.lossy() || self.slow()
    }
    /// a router answers in a few ms, a VPN server is further away
    fn vpn(&self) -> bool {
        self.count > 0 && self.min > 8.0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Measuring,
    Offline,
    Fine,
    /// between this PC and the router
    Home,
    /// between the router and the internet
    Provider,
    /// some of the servers are fine
    SomeServers,
    /// the internet is fine, all of the servers aren't
    Servers,
}

fn place(first: Option<Numbers>, net: Numbers, servers: &[Numbers]) -> Place {
    const ENOUGH: usize = 20;
    if net.count < ENOUGH || servers.iter().any(|s| s.count < ENOUGH) || servers.is_empty() {
        return Place::Measuring;
    }
    if net.loss >= 99.0 && servers.iter().all(|s| s.loss >= 99.0) {
        return Place::Offline;
    }
    let bad = servers.iter().filter(|s| s.bad()).count();
    if net.bad() && bad > 0 {
        // many routers ignore part of the pings to themselves. what gets through them can't
        // lose less than they do, so then their own loss says nothing
        let home = first.is_some_and(|f| {
            let passes = servers.iter().map(|s| s.loss).fold(net.loss, f32::min);
            !f.vpn() && ((f.lossy() && f.loss <= passes + 3.0) || f.avg > 30.0)
        });
        return if home { Place::Home } else { Place::Provider };
    }
    match bad {
        0 => Place::Fine,
        n if n < servers.len() => Place::SomeServers,
        _ => Place::Servers,
    }
}

impl Place {
    fn text(self, vpn: bool) -> (Color32, &'static str, &'static str) {
        match self {
            Place::Measuring => (Color32::from_gray(200), "Measuring...", "Give it 10 seconds. It keeps going while you play, so leave it on and look after the battle."),
            Place::Offline => (RED, "Nothing answers", "You're offline, or something blocks pings."),
            Place::Fine => (GREEN, "Connection looks good", "If the game still lags, look at the FPS instead."),
            Place::Home => (RED, "The problem is at home", "Between this PC and your router: weak Wi-Fi or a bad cable. Try a cable, or sit closer. A VPN won't fix it."),
            Place::Provider if vpn => (RED, "The problem is before the game's servers", "Between this PC and the internet, with a VPN on. Turn the VPN off and compare."),
            Place::Provider => (RED, "The problem is your internet line", "It goes wrong between your router and the internet. Stop downloads and uploads first. Still bad? It's the signal (4G/5G) or your provider. A VPN rarely fixes it."),
            Place::SomeServers => (ORANGE, "Only some servers have trouble", "Your line is fine. The game picks a server by ping and load when you log in, so logging in again can help."),
            Place::Servers => (ORANGE, "Only the game's servers have trouble", "Your line is fine. It's the servers or the route to them. A VPN server close to them can help here."),
        }
    }
}

// ------------------------------------------------------------------ the page

pub struct Ping {
    /// (install folder, its servers)
    regions: Option<(String, Vec<Region>)>,
    region: usize,
    /// the region picked last time
    remembered: String,
    run: Option<Run>,
    /// look back ten minutes instead of one
    long: bool,
}

impl Ping {
    pub fn new(region: String) -> Ping {
        Ping { regions: None, region: 0, remembered: region, run: None, long: false }
    }

    /// The picked region's name, to remember for next time.
    pub fn region(&self) -> &str {
        self.regions.as_ref().and_then(|r| r.1.get(self.region)).map_or(&self.remembered, |r| &r.name)
    }

    pub fn running(&self) -> bool {
        self.run.is_some()
    }

    pub fn show(&mut self, ui: &mut Ui, install: &str) {
        if self.regions.as_ref().is_none_or(|r| r.0 != install) {
            let list = regions(Path::new(install));
            self.region = list.iter().position(|r| r.name == self.remembered).unwrap_or(0);
            self.regions = Some((install.to_string(), list));
            self.run = None;
        }
        let regions = &self.regions.as_ref().unwrap().1;
        if regions.is_empty() {
            ui.label("The server list (regions_publish.yaml) isn't in this game folder.");
            return;
        }
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            for (k, r) in regions.iter().enumerate() {
                if ui.selectable_label(self.region == k, &r.name).clicked() {
                    self.region = k;
                }
            }
            ui.separator();
            let text = if self.run.is_some() { "■ Stop" } else { "▶ Start" };
            if ui.add(egui::Button::new(RichText::new(text).color(Color32::BLACK)).fill(ORANGE)).clicked() {
                self.run = if self.run.is_some() { None } else { Some(Run::start(regions, self.region)) };
            }
            if self.run.is_some() {
                ui.separator();
                for (long, name) in [(false, "Last minute"), (true, "Last 10 minutes")] {
                    ui.selectable_value(&mut self.long, long, name);
                }
            }
        });
        // another region while it runs
        if self.run.as_ref().is_some_and(|r| r.region != self.region) {
            self.run = Some(Run::start(regions, self.region));
        }
        ui.add_space(10.0);
        let Some(run) = &self.run else {
            ui.label("Finds out if lag comes from your home, your internet or the game's servers.");
            ui.weak("Press Start, play a battle, then look here. This is the only part of the app that uses the internet: it sends 2 empty pings a second to your router, to 1.1.1.1 and to each server above.");
            return;
        };
        ui.ctx().request_repaint_after(EVERY);

        let window = if self.long { KEEP } else { 120 };
        let rows: Vec<(&Line, Numbers, Vec<Option<f32>>, Option<Ipv4Addr>, Option<&'static str>)> = run
            .lines
            .iter()
            .map(|l| {
                let d = l.data.lock().unwrap();
                let pings: Vec<Option<f32>> = d.pings.iter().skip(d.pings.len().saturating_sub(window)).copied().collect();
                (l, numbers(pings.iter()), pings, d.ip, d.problem)
            })
            .collect();
        let of = |t: Target| rows.iter().find(|r| r.0.target == t).filter(|r| r.4.is_none()).map(|r| r.1);
        let servers: Vec<Numbers> = rows.iter().filter(|r| matches!(r.0.target, Target::Server(_))).map(|r| r.1).collect();
        let first = of(Target::First).filter(|n| n.count > 0 && n.loss < 100.0);
        let vpn = first.is_some_and(|f| f.vpn());
        let no_address = rows.iter().any(|r| r.0.target != Target::First && r.4.is_some());
        let place = if no_address { Place::Offline } else { place(first, of(Target::Internet).unwrap_or_default(), &servers) };
        let (color, title, more) = place.text(vpn);
        egui::Frame::new().fill(Color32::from_rgb(24, 28, 33)).corner_radius(8.0).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(20.0).color(color));
            ui.label(more);
        });
        ui.add_space(10.0);

        // ---- one line per target
        const COLUMNS: [(&str, &str); 6] = [
            ("Now", ""),
            ("Average", ""),
            ("Best", ""),
            ("Worst", ""),
            ("Loss", "Pings that never came back. Over 2% is felt in battle."),
            ("Jitter", "How much the ping jumps from one to the next. Low = smooth."),
        ];
        let (name_w, w) = (190.0, 66.0);
        let top = ui.available_rect_before_wrap().left_top();
        for (k, (name, tip)) in COLUMNS.iter().enumerate() {
            let r = egui::Rect::from_min_size(top + vec2(name_w + k as f32 * w, 0.0), vec2(w, 20.0));
            ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, name, FontId::proportional(12.5), Color32::from_gray(150));
            if !tip.is_empty() {
                ui.interact(r, ui.scope_id().with(name), Sense::hover()).on_hover_text(*tip);
            }
        }
        ui.add_space(22.0);
        // the same scale everywhere, so the graphs compare
        let tall = rows.iter().map(|r| r.1.max).fold(100.0, f32::max).min(TIMEOUT_MS as f32);
        for (line, n, pings, ip, problem) in &rows {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
            let p = ui.painter().with_clip_rect(rect);
            p.rect_filled(rect.shrink2(vec2(0.0, 2.0)), 5.0, Color32::from_rgb(24, 28, 33));
            let name = if line.target == Target::First && vpn { "VPN" } else { &line.name };
            let mid = rect.center().y;
            let text = |x: f32, y: f32, align, t: String, size: f32, c: Color32| p.text(egui::pos2(rect.left() + x, y), align, t, FontId::proportional(size), c);
            text(12.0, mid - 9.0, Align2::LEFT_CENTER, name.to_string(), 15.0, Color32::WHITE);
            let under = match (problem, ip, &line.target) {
                (Some(p), _, _) => p.to_string(),
                (_, _, Target::Server(host)) => host.clone(),
                (_, Some(ip), _) => ip.to_string(),
                _ => "looking for it...".into(),
            };
            text(12.0, mid + 10.0, Align2::LEFT_CENTER, under, 12.0, Color32::from_gray(150));
            if n.count == 0 {
                continue;
            }
            let ping_color = |v: f32| if v < 100.0 { GREEN } else if v < 200.0 { ORANGE } else { RED };
            let ms = |v: f32| (format!("{v:.0} ms"), ping_color(v));
            let none = n.loss >= 100.0;
            let grey = |t: (String, Color32)| if none { ("-".to_string(), Color32::from_gray(150)) } else { t };
            let cells = [
                n.now.map_or(("lost".into(), RED), ms),
                grey(ms(n.avg)),
                grey(ms(n.min)),
                grey(ms(n.max)),
                (format!("{:.0}%", n.loss), if n.loss < 2.0 { GREEN } else if n.loss < 5.0 { ORANGE } else { RED }),
                grey((format!("{:.0} ms", n.jitter), if n.jitter < 15.0 { GREEN } else if n.jitter < 40.0 { ORANGE } else { RED })),
            ];
            for (k, (t, c)) in cells.into_iter().enumerate() {
                text(name_w + (k + 1) as f32 * w - 12.0, mid, Align2::RIGHT_CENTER, t, 14.0, c);
            }
            // ---- graph, newest on the right, red where a ping got lost
            let area = egui::Rect::from_min_max(egui::pos2(rect.left() + name_w + 6.0 * w + 10.0, rect.top() + 8.0), rect.right_bottom() - vec2(12.0, 8.0));
            if area.width() < 60.0 {
                continue;
            }
            let step = area.width() / window as f32;
            let x = |k: usize| area.right() - (pings.len() - 1 - k) as f32 * step;
            let y = |v: f32| area.bottom() - (v / tall).min(1.0) * area.height();
            for (k, v) in pings.iter().enumerate() {
                if v.is_none() {
                    p.rect_filled(egui::Rect::from_min_max(egui::pos2(x(k) - step.max(1.0), area.top()), egui::pos2(x(k), area.bottom())), 0.0, Color32::from_rgb(150, 40, 34));
                }
            }
            for k in 1..pings.len() {
                if let (Some(a), Some(b)) = (pings[k - 1], pings[k]) {
                    p.line_segment([egui::pos2(x(k - 1), y(a)), egui::pos2(x(k), y(b))], egui::Stroke::new(1.5, ping_color(b)));
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy as text").on_hover_text("For your provider, support or Discord. Your router's local address is left out.").clicked() {
                let mut s = format!("{title}\n");
                for (line, n, _, _, problem) in &rows {
                    let who = if line.target == Target::First && vpn { "VPN" } else { &line.name };
                    s += &match problem {
                        Some(p) => format!("{who}: {p}\n"),
                        None => format!("{who}: {:.0} ms average, {:.0} best, {:.0} worst, {:.1}% loss, {:.0} ms jitter ({} pings)\n", n.avg, n.min, n.max, n.loss, n.jitter, n.count),
                    };
                }
                ui.ctx().copy_text(s);
            }
            ui.weak("Many routers skip some pings to themselves. If the lines below it are clean, ignore its loss.");
        });
    }

    /// Made-up numbers, to look at the page without a network.
    pub fn demo(&mut self, install: &str) {
        let list = regions(Path::new(install));
        self.region = list.iter().position(|r| r.name == "Asia").unwrap_or(0);
        let mut seed = 7u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as f32 % 1000.0 / 1000.0
        };
        let mut lines = vec![("Router".to_string(), Target::First, 1.0, 0.0), ("Internet".to_string(), Target::Internet, 20.0, 0.12)];
        lines.extend(list[self.region].servers.iter().map(|(c, h)| (format!("Asia {c}"), Target::Server(h.clone()), 29.0, 0.14)));
        let lines = lines
            .into_iter()
            .map(|(name, target, base, loss)| {
                let pings = (0..130).map(|_| (rnd() >= loss).then(|| base + rnd().powi(3) * base * 14.0)).collect();
                Line { name, target, data: Arc::new(Mutex::new(Data { ip: Some(Ipv4Addr::new(192, 168, 8, 1)), pings, problem: None })) }
            })
            .collect();
        self.run = Some(Run { region: self.region, lines, stop: Arc::new(AtomicBool::new(false)) });
        self.regions = Some((install.to_string(), list));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(avg: f32, min: f32, loss: f32) -> Numbers {
        Numbers { count: 100, now: Some(avg), avg, min, max: avg * 3.0, loss, jitter: 5.0 }
    }

    #[test]
    fn finds_where_it_goes_wrong() {
        let (router, net, server) = (n(1.0, 0.5, 0.0), n(20.0, 15.0, 0.0), n(35.0, 29.0, 0.0));
        assert_eq!(place(Some(router), net, &[server; 3]), Place::Fine);
        assert_eq!(place(Some(router), Numbers { count: 3, ..net }, &[server; 3]), Place::Measuring);
        // the router drops pings to itself, but everything behind it is clean
        assert_eq!(place(Some(n(2.0, 0.5, 40.0)), net, &[server; 3]), Place::Fine);
        assert_eq!(place(Some(n(2.0, 0.5, 10.0)), n(20.0, 15.0, 11.0), &[n(35.0, 29.0, 12.0)]), Place::Home);
        assert_eq!(place(Some(n(90.0, 1.0, 0.0)), n(120.0, 15.0, 0.0), &[n(130.0, 29.0, 0.0)]), Place::Home);
        // a real trace of a bad 5G evening: 49% at the router, but only 19% at the end
        assert_eq!(place(Some(n(3.5, 0.1, 49.0)), n(180.0, 16.0, 17.0), &[n(200.9, 29.0, 19.0)]), Place::Provider);
        assert_eq!(place(Some(router), net, &[server, n(35.0, 29.0, 9.0)]), Place::SomeServers);
        assert_eq!(place(Some(router), net, &[n(35.0, 29.0, 9.0); 2]), Place::Servers);
        assert_eq!(place(None, n(0.0, 0.0, 100.0), &[n(0.0, 0.0, 100.0)]), Place::Offline);
    }

    #[test]
    fn counts_loss_and_jitter() {
        let v = [Some(10.0), None, Some(20.0), Some(12.0)];
        let n = numbers(v.iter());
        assert_eq!((n.avg, n.min, n.max, n.loss, n.jitter), (14.0, 10.0, 20.0, 25.0, 9.0));
        assert_eq!(numbers([].iter()), Numbers::default());
    }

    #[test]
    fn reads_the_games_server_list() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let list = regions(Path::new(&p));
        for r in &list {
            println!("{}: {:?}", r.name, r.servers);
        }
        assert_eq!(list.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Asia", "Europe", "North America"]);
        assert_eq!(list[0].servers[0], ("C0".to_string(), "login0.wotblitz.asia".to_string()));
        assert!(list.iter().flat_map(|r| &r.servers).all(|(c, h)| c.starts_with('C') && h.contains(".wotblitz.")));
    }

    /// Runs on the Windows build machine: this PC always answers itself.
    #[cfg(windows)]
    #[test]
    fn windows_ping_works() {
        let me = Ipv4Addr::LOCALHOST;
        let (who, ms) = ping(me, 128).expect("no answer from 127.0.0.1");
        assert!(who == me && ms < 500.0);
        // kept for documentation use, nobody is there
        assert!(ping(Ipv4Addr::new(192, 0, 2, 1), 128).is_none());
    }
}
