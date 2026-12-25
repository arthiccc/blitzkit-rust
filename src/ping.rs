//! Ping: the game's servers, your router and the internet side by side, and a
//! plain answer to where lag comes from. Nothing is sent until you press Start.

use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Color32, FontId, RichText, Sense, Ui, vec2};

use crate::dvpl;
use crate::garage::{GREEN, ORANGE, RED};

/// Pings per target: one every half second, ten minutes back.
const EVERY: Duration = Duration::from_millis(500);
const KEEP: usize = 1200;
/// An answer later than this counts as lost.
const TIMEOUT_MS: u32 = 3000;
// if 1.1.1.1 is down, close the app and hug your family
/// Cloudflare's public DNS, which answers pings nearly everywhere.
const INTERNET: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);

#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub name: String,
    /// (cluster like C0, address)
    pub servers: Vec<(String, String)>,
}

// no matter which one you pick, the enemy light tank has 12 ping and a personal grudge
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
    // as small as it gets, for people on a bad line
    let data = [0u8; 1];
    // u64 so it's aligned for Reply, with room for the data and an error
    let mut buffer = [0u64; 32];
    let options = Options { ttl, tos: 0, flags: 0, size: 0, data: std::ptr::null_mut() };
    // here be dragons. two of them. they are both windows networking and they are both hungry.
    // the crab looked away. the crab does not want to know.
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

// blame the router. it can't fight back and it knows what it did.
/// The routers in this PC's network settings, best first. With a VPN on, the real one is still there.
#[cfg(windows)]
fn routers() -> Vec<Ipv4Addr> {
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetIpForwardTable(table: *mut u32, size: *mut u32, order: i32) -> u32;
    }
    // a row count, then rows of 14 numbers: 0 = where to, 1 = mask, 3 = next stop, 9 = cost
    const ROW: usize = 14;
    let mut table = vec![0u32; 1 + ROW * 1024];
    let mut size = (table.len() * 4) as u32;
    // SAFETY: the table is writable for the size passed along
    if unsafe { GetIpForwardTable(table.as_mut_ptr(), &mut size, 0) } != 0 {
        return vec![];
    }
    let mut out: Vec<(u32, Ipv4Addr)> = table[1..]
        .chunks_exact(ROW)
        .take(table[0] as usize)
        .filter(|r| r[0] == 0 && r[1] == 0 && r[3] != 0)
        .map(|r| (r[9], Ipv4Addr::from(r[3].to_ne_bytes())))
        .collect();
    out.sort();
    out.into_iter().map(|r| r.1).collect()
}

#[cfg(not(windows))]
fn routers() -> Vec<Ipv4Addr> {
    vec![]
}

#[cfg(not(windows))]
fn ping(to: Ipv4Addr, ttl: u8) -> Option<(Ipv4Addr, f32)> {
    let out = std::process::Command::new("ping").args(["-c1", "-W", &(TIMEOUT_MS / 1000).to_string(), "-t", &ttl.to_string(), &to.to_string()]).output().ok()?;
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
    Router,
    /// the VPN server, when one is on
    Vpn,
    Internet,
    Server(String),
}

/// The way out of this PC.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Way {
    router: Option<Ipv4Addr>,
    vpn: Option<Ipv4Addr>,
}

/// `first` is the first stop on the way out, `ms` how far it is.
fn way(first: Option<Ipv4Addr>, ms: Option<f32>, routers: &[Ipv4Addr]) -> Way {
    let Some(first) = first else { return Way { router: routers.first().copied(), vpn: None } };
    let other = routers.iter().copied().find(|r| *r != first);
    // a router answers in a few ms, a VPN server is further away. some VPNs list
    // themselves as a router, and a PC can have two real ones (cable and Wi-Fi)
    let far = ms.is_some_and(|ms| ms > 8.0);
    let vpn = if routers.is_empty() { far } else { !routers.contains(&first) || (far && other.is_some()) };
    if vpn { Way { router: other, vpn: Some(first) } } else { Way { router: Some(first), vpn: None } }
}

/// The way out, and whether the first stop answered: without that a VPN can't be told.
fn find_way() -> Option<(Way, bool)> {
    let first = (0..5).find_map(|_| ping(INTERNET, 1)).map(|r| r.0);
    let routers = routers();
    if first.is_none() && routers.is_empty() {
        return None;
    }
    let ms = first.and_then(|f| (0..4).filter_map(|_| ping(f, 128)).map(|r| r.1).reduce(f32::min));
    Some((way(first, ms, &routers), first.is_some()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Ping1 {
    Waiting,
    Lost,
    Took(f32),
}

#[derive(Default)]
struct Data {
    ip: Option<Ipv4Addr>,
    pings: VecDeque<Ping1>,
    /// number of the first ping still in the list
    first: usize,
    /// goes up when the list starts over, so late answers don't land in it
    round: u32,
    /// why there's nothing to show
    problem: Option<&'static str>,
}

impl Data {
    fn restart(&mut self, ip: Option<Ipv4Addr>) {
        *self = Data { ip, round: self.round + 1, ..Data::default() };
    }
}

struct Line {
    name: String,
    target: Target,
    data: Arc<Mutex<Data>>,
}

struct Run {
    region: usize,
    lines: Vec<Line>,
    changes: mpsc::Receiver<Way>,
    /// how the servers did before a VPN went on or off: (VPN was on, numbers)
    before: Option<(bool, Numbers)>,
    vpn: Option<Ipv4Addr>,
    stop: Arc<AtomicBool>,
}

impl Drop for Run {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn find(target: &Target, way: &Mutex<Option<Way>>) -> Result<Ipv4Addr, &'static str> {
    let way = *way.lock().unwrap();
    match target {
        Target::Router => way.and_then(|w| w.router).ok_or("doesn't answer pings"),
        Target::Vpn => way.and_then(|w| w.vpn).ok_or("off"),
        Target::Internet => Ok(INTERNET),
        Target::Server(host) => (host.as_str(), 0)
            .to_socket_addrs()
            .ok()
            .and_then(|mut a| {
                a.find_map(|a| match a.ip() {
                    IpAddr::V4(ip) => Some(ip),
                    _ => None,
                })
            })
            .ok_or("address not found yet, trying again"),
    }
}

fn measure(target: Target, data: &Arc<Mutex<Data>>, way: &Mutex<Option<Way>>, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        let began = Instant::now();
        let local = matches!(target, Target::Router | Target::Vpn);
        let known = data.lock().unwrap().ip;
        // the router and the VPN can change along the way, looking them up costs nothing
        let found = match known {
            Some(ip) if !local => Ok(ip),
            _ => find(&target, way),
        };
        let mut d = data.lock().unwrap();
        d.problem = found.err();
        if found.ok() != d.ip {
            d.restart(found.ok());
            d.problem = found.err();
        }
        if let Ok(ip) = found {
            d.pings.push_back(Ping1::Waiting);
            if d.pings.len() > KEEP {
                d.pings.pop_front();
                d.first += 1;
            }
            let (number, round) = (d.first + d.pings.len() - 1, d.round);
            let data = data.clone();
            // its own thread, so a slow answer doesn't hold up the next ping
            std::thread::spawn(move || {
                let got = ping(ip, 128).map_or(Ping1::Lost, |r| Ping1::Took(r.1));
                let mut d = data.lock().unwrap();
                if let (true, Some(k)) = (d.round == round, number.checked_sub(d.first)) {
                    if let Some(p) = d.pings.get_mut(k) {
                        *p = got;
                    }
                }
            });
        }
        drop(d);
        std::thread::sleep(EVERY.saturating_sub(began.elapsed()));
    }
}

impl Run {
    fn start(regions: &[Region], region: usize) -> Run {
        let mut lines = vec![("Router".to_string(), Target::Router), ("VPN".to_string(), Target::Vpn), ("Internet".to_string(), Target::Internet)];
        if let Some(r) = regions.get(region) {
            lines.extend(r.servers.iter().map(|(c, host)| (format!("{} {c}", r.name), Target::Server(host.clone()))));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let way = Arc::new(Mutex::new(None));
        let (tell, changes) = mpsc::channel();
        let (w, s) = (way.clone(), stop.clone());
        std::thread::spawn(move || {
            while !s.load(Ordering::Relaxed) {
                let known = w.lock().unwrap().is_some();
                if let Some((now, _)) = find_way().filter(|f| f.1 || !known) {
                    let old = w.lock().unwrap().replace(now);
                    if old != Some(now) && tell.send(now).is_err() {
                        return;
                    }
                }
                std::thread::sleep(EVERY * 10);
            }
        });
        let lines = lines
            .into_iter()
            .map(|(name, target)| {
                let data = Arc::new(Mutex::new(Data::default()));
                let (d, s, t, w) = (data.clone(), stop.clone(), target.clone(), way.clone());
                std::thread::spawn(move || measure(t, &d, &w, &s));
                Line { name, target, data }
            })
            .collect();
        Run { region, lines, changes, before: None, vpn: None, stop }
    }

    /// Starts the numbers over when a VPN goes on or off, and keeps the old ones to compare.
    fn follow_vpn(&mut self) {
        while let Ok(now) = self.changes.try_recv() {
            if now.vpn == self.vpn {
                continue;
            }
            let servers: Vec<Numbers> = self.lines.iter().filter(|l| matches!(l.target, Target::Server(_))).map(|l| numbers(l.data.lock().unwrap().pings.iter())).collect();
            if let Some(n) = together(&servers).filter(|n| n.count >= ENOUGH) {
                self.before = Some((self.vpn.is_some(), n));
            }
            self.vpn = now.vpn;
            for l in self.lines.iter().filter(|l| matches!(l.target, Target::Internet | Target::Server(_))) {
                let mut d = l.data.lock().unwrap();
                let ip = d.ip;
                d.restart(ip);
            }
        }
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

fn numbers<'a>(pings: impl Iterator<Item = &'a Ping1>) -> Numbers {
    let all: Vec<Option<f32>> = pings
        .filter_map(|p| match p {
            Ping1::Waiting => None,
            Ping1::Lost => Some(None),
            Ping1::Took(ms) => Some(Some(*ms)),
        })
        .collect();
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

/// The servers as one: the average of those that were measured.
fn together(servers: &[Numbers]) -> Option<Numbers> {
    let v: Vec<&Numbers> = servers.iter().filter(|s| s.count > 0).collect();
    let mean = |f: fn(&Numbers) -> f32| v.iter().map(|n| f(n)).sum::<f32>() / v.len() as f32;
    (!v.is_empty()).then(|| Numbers { count: v.iter().map(|n| n.count).min().unwrap_or(0), avg: mean(|n| n.avg), loss: mean(|n| n.loss), jitter: mean(|n| n.jitter), ..Numbers::default() })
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
    // me after one (1) game on 40% packet loss
    /// next to nothing comes back
    fn dead(&self) -> bool {
        self.loss >= 80.0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Place {
    Measuring,
    Offline,
    /// next to nothing gets through the VPN
    VpnDead,
    Fine,
    /// between this PC and the router
    Home,
    /// between the router and the internet
    Provider,
    /// between this PC and the VPN server: the line or the VPN
    Vpn,
    /// the way to the VPN server is fine, what comes after isn't
    PastVpn,
    /// some of the servers are fine
    SomeServers,
    /// the internet is fine, all of the servers aren't
    Servers,
}

/// Pings needed before saying anything.
const ENOUGH: usize = 20;

/// `servers` are the ones whose address was found.
fn place(router: Option<Numbers>, vpn: Option<Numbers>, net: Numbers, servers: &[Numbers]) -> Place {
    if net.count < ENOUGH {
        return Place::Measuring;
    }
    if net.dead() && servers.iter().all(|s| s.dead()) {
        return if vpn.is_some() { Place::VpnDead } else { Place::Offline };
    }
    if servers.is_empty() || servers.iter().any(|s| s.count < ENOUGH) {
        return Place::Measuring;
    }
    let bad = servers.iter().filter(|s| s.bad()).count();
    if net.bad() && bad > 0 {
        // routers and VPN servers may ignore part of the pings to themselves. what gets through
        // them can't lose less than they do, so then their own loss says nothing
        let passes = servers.iter().map(|s| s.loss).fold(net.loss, f32::min);
        let real_loss = |n: &Numbers| n.lossy() && n.loss <= passes + 3.0;
        if router.is_some_and(|r| r.count >= ENOUGH && (real_loss(&r) || r.avg > 30.0)) {
            return Place::Home;
        }
        return match vpn {
            None => Place::Provider,
            Some(v) if v.count < ENOUGH || v.slow() || real_loss(&v) => Place::Vpn,
            Some(_) => Place::PastVpn,
        };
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
            Place::Offline => (RED, "Almost nothing comes back", "You're offline, your line is overloaded, or something blocks pings."),
            Place::VpnDead => (RED, "Almost nothing gets through the VPN", "Turn the VPN off and leave this running, it then compares both. If it's fine without, pick another VPN server or protocol (WireGuard)."),
            Place::Fine => (GREEN, "Connection looks good", "If the game still lags, look at the FPS instead."),
            Place::Home => (RED, "The problem is at home", "Between this PC and your router: weak Wi-Fi or a bad cable. Try a cable, or sit closer. A VPN won't fix it."),
            Place::Provider => (RED, "The problem is your internet line", "It goes wrong between your router and the internet. Stop downloads and uploads first. Still bad? It's the signal (4G/5G) or your provider. A VPN rarely fixes it."),
            Place::Vpn => (RED, "The problem is on the way to the VPN server", "Either your internet line or the VPN. Turn the VPN off and leave this running, it then compares both."),
            Place::PastVpn => (ORANGE, "The problem is behind the VPN server", "Your line is fine up to the VPN. Pick another VPN server, or turn it off."),
            Place::SomeServers => (ORANGE, "Only some servers have trouble", "Your line is fine. The game picks a server by ping and load when you log in, so logging in again can help."),
            Place::Servers if vpn => (ORANGE, "Only the game's servers have trouble", "Your line and the VPN are fine. Try a VPN server closer to them, or without the VPN."),
            Place::Servers => (ORANGE, "Only the game's servers have trouble", "Your line is fine. It's the servers or the route to them. A VPN server close to them can help here."),
        }
    }
}

/// What turning the VPN on or off did, once there's enough of both.
fn compare(before: Option<(bool, Numbers)>, vpn: bool, now: Option<Numbers>) -> Option<(Color32, String)> {
    let ((was, old), now) = (before?, now.filter(|n| n.count >= ENOUGH)?);
    let (on, off) = if vpn { (now, old) } else { (old, now) };
    if was == vpn {
        return None;
    }
    // a lost ping hurts far more than a slow one
    let cost = |n: Numbers| n.avg + n.jitter + n.loss * 25.0;
    let (a, b) = (cost(on), cost(off));
    let (color, word) = if a < b * 0.85 { (GREEN, "better") } else if b < a * 0.85 { (ORANGE, "worse") } else { (Color32::from_gray(200), "about the same") };
    let show = |n: Numbers| if n.loss >= 99.5 { "nothing came back".to_string() } else { format!("{:.0} ms, {:.0}% loss", n.avg, n.loss) };
    Some((color, format!("With the VPN it's {word}: {} with, {} without.", show(on), show(off))))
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
        let Some(run) = &mut self.run else {
            ui.label("Finds out if lag comes from your home, your internet or the game's servers.");
            ui.weak("Press Start, play a battle, then look here. This is the only part of the app that uses the internet: it sends 2 pings of 1 byte a second to your router, your VPN if one is on, 1.1.1.1 and each server of that region. That's about 20 KB a minute, far less than the game uses.");
            return;
        };
        ui.ctx().request_repaint_after(EVERY);
        run.follow_vpn();
        let run = &*run;

        let window = if self.long { KEEP } else { 120 };
        let vpn = run.vpn.is_some();
        let rows: Vec<(&Line, Numbers, Vec<Ping1>, Option<Ipv4Addr>, Option<&'static str>)> = run
            .lines
            .iter()
            .filter(|l| vpn || l.target != Target::Vpn)
            .map(|l| {
                let d = l.data.lock().unwrap();
                let pings: Vec<Ping1> = d.pings.iter().skip(d.pings.len().saturating_sub(window)).copied().collect();
                (l, numbers(pings.iter()), pings, d.ip, d.problem)
            })
            .collect();
        let of = |t: Target| rows.iter().find(|r| r.0.target == t).filter(|r| r.4.is_none()).map(|r| r.1);
        let servers: Vec<Numbers> = rows.iter().filter(|r| matches!(r.0.target, Target::Server(_)) && r.4.is_none() && r.3.is_some()).map(|r| r.1).collect();
        // a router that never answers is just quiet
        let router = of(Target::Router).filter(|n| n.loss < 100.0);
        let place = place(router, of(Target::Vpn).or(vpn.then(Numbers::default)), of(Target::Internet).unwrap_or_default(), &servers);
        let (color, title, more) = place.text(vpn);
        let compared = compare(run.before, vpn, together(&servers));
        egui::Frame::new().fill(Color32::from_rgb(24, 28, 33)).corner_radius(8.0).inner_margin(14.0).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(title).size(20.0).color(color));
            ui.label(more);
            if let Some((c, text)) = &compared {
                ui.label(RichText::new(text).size(15.0).color(*c));
            }
        });
        ui.add_space(10.0);

        // ---- one line per target
        const COLUMNS: [(&str, &str); 6] = [
            ("Now", ""),
            ("Average", ""),
            ("Best", ""),
            ("Worst", ""),
            ("Loss", "Pings that never came back, or took over 3 seconds. Over 2% is felt in battle."),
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
        let tall = rows.iter().map(|r| r.1.max).fold(100.0, f32::max).min(1000.0);
        for (line, n, pings, ip, problem) in &rows {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
            let p = ui.painter().with_clip_rect(rect);
            p.rect_filled(rect.shrink2(vec2(0.0, 2.0)), 5.0, Color32::from_rgb(24, 28, 33));
            let mid = rect.center().y;
            let text = |x: f32, y: f32, align, t: String, size: f32, c: Color32| p.text(egui::pos2(rect.left() + x, y), align, t, FontId::proportional(size), c);
            text(12.0, mid - 9.0, Align2::LEFT_CENTER, line.name.clone(), 15.0, Color32::WHITE);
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
                if *v == Ping1::Lost {
                    p.rect_filled(egui::Rect::from_min_max(egui::pos2(x(k) - step.max(1.0), area.top()), egui::pos2(x(k), area.bottom())), 0.0, Color32::from_rgb(150, 40, 34));
                }
            }
            for k in 1..pings.len() {
                if let (Ping1::Took(a), Ping1::Took(b)) = (pings[k - 1], pings[k]) {
                    p.line_segment([egui::pos2(x(k - 1), y(a)), egui::pos2(x(k), y(b))], egui::Stroke::new(1.5, ping_color(b)));
                }
            }
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Copy as text").on_hover_text("For your provider, support or Discord. Your router's local address is left out.").clicked() {
                let mut s = format!("{title}\n");
                if let Some((_, text)) = &compared {
                    s += &format!("{text}\n");
                }
                for (line, n, _, _, problem) in &rows {
                    let who = &line.name;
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
        let mut lines = vec![("Router".to_string(), Target::Router, 1.0, 0.0), ("VPN".to_string(), Target::Vpn, 25.0, 0.1), ("Internet".to_string(), Target::Internet, 27.0, 0.12)];
        lines.extend(list[self.region].servers.iter().map(|(c, h)| (format!("Asia {c}"), Target::Server(h.clone()), 29.0, 0.14)));
        let lines = lines
            .into_iter()
            .map(|(name, target, base, loss)| {
                let pings = (0..130).map(|_| if rnd() >= loss { Ping1::Took(base + rnd().powi(3) * base * 14.0) } else { Ping1::Lost }).collect();
                Line { name, target, data: Arc::new(Mutex::new(Data { ip: Some(Ipv4Addr::new(10, 2, 0, 1)), pings, ..Data::default() })) }
            })
            .collect();
        let before = Some((false, Numbers { count: 100, avg: 95.0, loss: 6.0, jitter: 40.0, ..Numbers::default() }));
        self.run = Some(Run { region: self.region, lines, changes: mpsc::channel().1, before, vpn: Some(Ipv4Addr::new(10, 2, 0, 1)), stop: Arc::new(AtomicBool::new(false)) });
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
        let far = n(35.0, 29.0, 9.0);
        assert_eq!(place(Some(router), None, net, &[server; 3]), Place::Fine);
        assert_eq!(place(Some(router), None, Numbers { count: 3, ..net }, &[server; 3]), Place::Measuring);
        // the router drops pings to itself, but everything behind it is clean
        assert_eq!(place(Some(n(2.0, 0.5, 40.0)), None, net, &[server; 3]), Place::Fine);
        assert_eq!(place(Some(n(2.0, 0.5, 10.0)), None, n(20.0, 15.0, 11.0), &[n(35.0, 29.0, 12.0)]), Place::Home);
        assert_eq!(place(Some(n(90.0, 1.0, 0.0)), None, n(120.0, 15.0, 0.0), &[n(130.0, 29.0, 0.0)]), Place::Home);
        // a real trace of a bad 5G evening: 49% at the router, but only 19% at the end
        assert_eq!(place(Some(n(3.5, 0.1, 49.0)), None, n(180.0, 16.0, 17.0), &[n(200.9, 29.0, 19.0)]), Place::Provider);
        assert_eq!(place(Some(router), None, net, &[server, far]), Place::SomeServers);
        assert_eq!(place(Some(router), None, net, &[far; 2]), Place::Servers);
        assert_eq!(place(None, None, n(0.0, 0.0, 100.0), &[n(0.0, 0.0, 100.0)]), Place::Offline);
    }

    #[test]
    fn knows_about_vpns() {
        let (router, net, server) = (n(1.0, 0.5, 0.0), n(40.0, 35.0, 0.0), n(45.0, 40.0, 0.0));
        // a real screenshot: Proton VPN on, one server's address not even found
        assert_eq!(place(None, Some(n(234.0, 54.0, 95.0)), n(317.0, 103.0, 98.0), &[n(278.0, 80.0, 98.0), n(200.0, 200.0, 99.0)]), Place::VpnDead);
        assert_eq!(place(Some(router), Some(n(30.0, 25.0, 0.0)), net, &[server; 3]), Place::Fine);
        assert_eq!(place(Some(router), Some(n(30.0, 25.0, 10.0)), n(40.0, 35.0, 11.0), &[n(45.0, 40.0, 12.0)]), Place::Vpn);
        assert_eq!(place(Some(router), Some(n(30.0, 25.0, 0.0)), n(40.0, 35.0, 11.0), &[n(45.0, 40.0, 12.0)]), Place::PastVpn);
        assert_eq!(place(Some(n(2.0, 0.5, 10.0)), Some(n(30.0, 25.0, 10.0)), n(40.0, 35.0, 11.0), &[n(45.0, 40.0, 12.0)]), Place::Home);

        let ip = |a, b, c, d| Ipv4Addr::new(a, b, c, d);
        let (home, wifi, proton) = (ip(192, 168, 8, 1), ip(192, 168, 1, 1), ip(10, 2, 0, 1));
        let is = |router, vpn| Way { router, vpn };
        assert_eq!(way(Some(home), Some(0.5), &[home]), is(Some(home), None));
        assert_eq!(way(Some(proton), Some(30.0), &[home]), is(Some(home), Some(proton)));
        assert_eq!(way(Some(proton), None, &[home]), is(Some(home), Some(proton)));
        assert_eq!(way(Some(proton), Some(30.0), &[proton, home]), is(Some(home), Some(proton)));
        // cable and Wi-Fi at once is not a VPN, and neither is a slow router
        assert_eq!(way(Some(home), Some(0.5), &[home, wifi]), is(Some(home), None));
        assert_eq!(way(Some(home), Some(60.0), &[home]), is(Some(home), None));
        assert_eq!(way(None, None, &[home]), is(Some(home), None));

        let says = |vpn, was, old, now| compare(Some((was, old)), vpn, Some(now)).map(|c| c.1);
        assert_eq!(says(true, false, n(200.0, 29.0, 19.0), n(278.0, 80.0, 98.0)).unwrap(), "With the VPN it's worse: 278 ms, 98% loss with, 200 ms, 19% loss without.");
        assert!(says(false, true, n(50.0, 29.0, 0.0), n(200.0, 29.0, 19.0)).unwrap().contains("better"));
        assert!(says(true, false, n(50.0, 29.0, 1.0), n(52.0, 29.0, 1.0)).unwrap().contains("the same"));
        assert_eq!(compare(None, true, Some(server)), None);
    }

    #[test]
    fn counts_loss_and_jitter() {
        let v = [Ping1::Took(10.0), Ping1::Lost, Ping1::Took(20.0), Ping1::Took(12.0), Ping1::Waiting];
        let n = numbers(v.iter());
        assert_eq!((n.count, n.now, n.avg, n.min, n.max, n.loss, n.jitter), (4, Some(12.0), 14.0, 10.0, 20.0, 25.0, 9.0));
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
        println!("routers {:?}, way {:?}", routers(), find_way());
        assert!(!routers().is_empty());
        // kept for documentation use, nobody is there
        assert!(ping(Ipv4Addr::new(192, 0, 2, 1), 128).is_none());
    }
}
