//! Finds replays on this computer and keeps a short summary of each.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use eframe::egui;

use crate::replay::{self, Replay};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// a tank was here (one per second)
    Drive,
    /// fired from here
    Shot,
    /// did damage from here
    Dealt,
    /// lost hit points here
    Taken,
    Death,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Me,
    Ally,
    Enemy,
}

/// Something that happened somewhere on a map.
#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub kind: Kind,
    pub side: Side,
    pub tank: u32,
    pub at: [f32; 2],
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    /// one of the demo replays that come with the game
    pub demo: bool,
    pub map: String,
    pub map_id: u32,
    pub started: i64,
    pub player: String,
    pub tank: u32,
    pub won: Option<bool>,
    pub damage: u64,
    pub kills: u64,
    pub events: Vec<Event>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Library {
    pub entries: Vec<Entry>,
    rx: Option<Receiver<Entry>>,
    /// goes up when `entries` changes
    pub version: u64,
}

/// Where the game keeps replays, plus the folder the user added.
pub fn folders(extra: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    if !extra.trim().is_empty() {
        out.push(PathBuf::from(extra.trim().trim_matches('"')));
    }
    let var = |k: &str| std::env::var_os(k).map(PathBuf::from);
    if let Some(local) = var("LOCALAPPDATA") {
        out.push(local.join("wotblitz").join("DAVAProject").join("replays"));
    }
    for home in [var("USERPROFILE"), var("OneDrive")].into_iter().flatten() {
        out.push(home.join("Documents").join("DAVAProject").join("replays"));
    }
    out
}

fn is_replay(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wotbreplay"))
}

fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    if is_replay(dir) {
        out.push(dir.to_path_buf());
        return;
    }
    let Ok(list) = std::fs::read_dir(dir) else { return };
    for f in list.flatten().map(|f| f.path()) {
        if is_replay(&f) {
            out.push(f);
        } else if depth > 0 && f.is_dir() {
            walk(&f, depth - 1, out);
        }
    }
}

/// The user's replays, newest first.
pub fn own_replays(extra: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    folders(extra).iter().for_each(|f| walk(f, 3, &mut out));
    out.sort_by_cached_key(|p| std::cmp::Reverse(std::fs::metadata(p).and_then(|m| m.modified()).ok()));
    out.dedup();
    out
}

impl Library {
    /// Reads everything in the background, newest first.
    pub fn scan(&mut self, install: &Path, extra: &str, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let demos = install.join("Data").join("replays");
        let extra = extra.to_string();
        let ctx = ctx.clone();
        self.entries.clear();
        self.version += 1;
        self.rx = Some(rx);
        std::thread::spawn(move || {
            let mine = own_replays(&extra);
            let mut ours = vec![];
            walk(&demos, 0, &mut ours);
            ours.sort();
            let mut done = HashSet::new();
            for (p, demo) in mine.into_iter().map(|p| (p, false)).chain(ours.into_iter().map(|p| (p, true))) {
                let e = summary(&p, demo);
                // the same battle can sit in two folders
                if !demo && e.error.is_none() && !done.insert((e.started, e.map.clone(), e.player.clone())) {
                    continue;
                }
                if tx.send(e).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
    }

    /// Adds one file, for example one dropped on the window.
    pub fn add(&mut self, path: &Path) {
        self.entries.retain(|e| e.path != path);
        self.entries.insert(0, summary(path, false));
        self.version += 1;
    }

    pub fn poll(&mut self) {
        let Some(rx) = &self.rx else { return };
        loop {
            match rx.try_recv() {
                Ok(e) => {
                    self.entries.push(e);
                    self.version += 1;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => break,
            }
        }
        self.rx = None;
        self.entries.sort_by_key(|e| (e.demo, std::cmp::Reverse(e.started)));
        self.version += 1;
    }

    pub fn busy(&self) -> bool {
        self.rx.is_some()
    }
}

fn summary(path: &Path, demo: bool) -> Entry {
    let mut e = Entry {
        path: path.to_path_buf(),
        demo,
        map: String::new(),
        map_id: 0,
        started: 0,
        player: String::new(),
        tank: 0,
        won: None,
        damage: 0,
        kills: 0,
        events: vec![],
        error: None,
    };
    match replay::open(path) {
        Ok(r) => {
            e.map = r.map.clone();
            e.map_id = r.map_id;
            e.started = r.started;
            e.won = r.won();
            if let Some(i) = r.me {
                let (seen, score) = (r.seen(i), r.score(i));
                e.player = r.players[i].name.clone();
                e.tank = r.players[i].tank;
                e.damage = score.map_or(seen.damage as u64, |s| s.damage);
                e.kills = score.map_or(seen.kills as u64, |s| s.kills);
            }
            e.events = events(&r);
        }
        Err(why) => e.error = Some(why),
    }
    e
}

pub fn events(r: &Replay) -> Vec<Event> {
    let mut out = vec![];
    let team = r.my_team();
    let side = |i: usize| {
        if r.me == Some(i) {
            Side::Me
        } else if r.players[i].team == team {
            Side::Ally
        } else {
            Side::Enemy
        }
    };
    let mut push = |kind, i: usize, at, weight| out.push(Event { kind, side: side(i), tank: r.players[i].tank, at, weight });
    for i in 0..r.players.len() {
        let until = r.players[i].died.unwrap_or(r.end).min(r.end);
        let mut t = r.start;
        while t < until {
            if let Some((p, true)) = r.at(i, t) {
                push(Kind::Drive, i, [p.x, p.z], 1.0);
            }
            t += 1.0;
        }
    }
    for s in &r.shots {
        push(Kind::Shot, s.by, s.from, 1.0);
    }
    for h in r.hits.iter().filter(|h| r.players[h.by].team != r.players[h.to].team) {
        if let Some((p, _)) = r.at(h.by, h.t) {
            push(Kind::Dealt, h.by, [p.x, p.z], h.damage as f32);
        }
        if let Some((p, _)) = r.at(h.to, h.t) {
            push(Kind::Taken, h.to, [p.x, p.z], h.damage as f32);
        }
    }
    for k in &r.kills {
        if let Some((p, _)) = r.at(k.to, k.t) {
            push(Kind::Death, k.to, [p.x, p.z], 1.0);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_and_sums_up_the_demos() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let mut l = Library::default();
        l.scan(Path::new(&install), "", &egui::Context::default());
        let began = std::time::Instant::now();
        while l.busy() {
            l.poll();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        println!("{} replays in {:?}, {} events", l.entries.len(), began.elapsed(), l.entries.iter().map(|e| e.events.len()).sum::<usize>());
        assert_eq!(l.entries.len(), 32);
        assert!(l.entries.iter().all(|e| e.error.is_none() && e.demo && e.damage > 0));
        for k in [Kind::Drive, Kind::Shot, Kind::Dealt, Kind::Taken, Kind::Death] {
            for s in [Side::Me, Side::Ally, Side::Enemy] {
                assert!(l.entries.iter().flat_map(|e| &e.events).any(|e| e.kind == k && e.side == s), "{k:?} {s:?}");
            }
        }
    }

    #[test]
    fn looks_in_subfolders() {
        let dir = std::env::temp_dir().join(format!("bkr-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("recent")).unwrap();
        for f in ["recent/a.wotbreplay", "b.WOTBREPLAY", "c.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        let mut out = vec![];
        walk(&dir, 3, &mut out);
        assert_eq!(out.len(), 2);
        assert!(summary(&out[0], false).error.is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
