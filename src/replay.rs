//! Reads `.wotbreplay` files: who played, where every tank was, who hit whom.
//!
//! A replay is a zip with `meta.json`, `data.wotreplay` (the recorded network
//! packets) and, after a finished battle, `battle_results.dat`. The game's own demo
//! replays are the same thing as a folder of `.dvpl` files.
//!
//! The packet layout was worked out from the game's demo replays (11.22). The
//! results layout follows the notes of eigenein's MIT `wotbreplay-parser`.

use std::collections::HashMap;
use std::path::Path;

use crate::dvpl;

/// Nothing in a replay is bigger than this unpacked.
pub const MAX: usize = 200 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub t: f32,
    /// metres east of the map center
    pub x: f32,
    /// metres north of the map center
    pub z: f32,
    /// hull heading, radians clockwise from north
    pub yaw: f32,
    /// turret heading relative to the hull
    pub turret: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Player {
    pub entity: u32,
    pub name: String,
    pub clan: String,
    pub team: u32,
    pub tank: u32,
    pub account: u64,
    pub max_hp: i32,
    pub path: Vec<Point>,
    /// (from, to) times the recorder's team could see this tank
    pub seen: Vec<(f32, f32)>,
    /// (time, hit points from then on)
    pub hp: Vec<(f32, i32)>,
    pub died: Option<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    Shell,
    Fire,
    Ram,
    Other,
}

impl Cause {
    pub fn label(self) -> &'static str {
        match self {
            Cause::Shell => "shot",
            Cause::Fire => "fire",
            Cause::Ram => "ram",
            Cause::Other => "other",
        }
    }
}

/// `by` and `to` are places in `Replay::players`.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub t: f32,
    pub by: usize,
    pub to: usize,
    pub damage: i32,
    pub cause: Cause,
}

#[derive(Clone, Copy, Debug)]
pub struct Shot {
    pub t: f32,
    pub by: usize,
    pub from: [f32; 2],
    /// where the shell landed, if the recorder saw it
    pub to: Option<[f32; 2]>,
}

#[derive(Clone, Copy, Debug)]
pub struct Kill {
    pub t: f32,
    pub by: Option<usize>,
    pub to: usize,
}

/// One player's line in `battle_results.dat`.
#[derive(Clone, Debug, Default)]
pub struct Score {
    pub account: u64,
    pub credits: u64,
    pub xp: u64,
    pub shots: u64,
    pub hits: u64,
    pub pens: u64,
    pub damage: u64,
    pub assist: u64,
    pub blocked: u64,
    pub hits_taken: u64,
    pub bounced: u64,
    pub kills: u64,
}

/// `battle_results.dat`: the server's own numbers.
#[derive(Clone, Debug, Default)]
pub struct Results {
    pub winner: Option<u32>,
    /// the recorder's payout, premium and bonuses included
    pub total_credits: u64,
    pub total_xp: u64,
    pub scores: Vec<Score>,
}

#[derive(Clone, Debug, Default)]
pub struct Replay {
    pub version: String,
    pub map: String,
    pub map_id: u32,
    /// unix time
    pub started: i64,
    pub players: Vec<Player>,
    /// whoever recorded it
    pub me: Option<usize>,
    /// battle time runs from `start` to `end`
    pub start: f32,
    pub end: f32,
    pub winner: Option<u32>,
    pub hits: Vec<Hit>,
    pub shots: Vec<Shot>,
    pub kills: Vec<Kill>,
    /// supremacy points: (time, team 1, team 2)
    pub points: Vec<(f32, u32, u32)>,
    pub results: Option<Results>,
}

/// What the recording itself shows for one player.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub damage: i32,
    pub taken: i32,
    pub kills: u32,
    pub shots: u32,
    pub hits: u32,
    pub hp_left: i32,
    pub driven: f32,
    pub alive: f32,
}

impl Replay {
    pub fn my_team(&self) -> u32 {
        self.me.map(|i| self.players[i].team).unwrap_or(1)
    }

    pub fn duration(&self) -> f32 {
        (self.end - self.start).max(0.0)
    }

    pub fn won(&self) -> Option<bool> {
        self.winner.map(|w| w == self.my_team())
    }

    pub fn score(&self, i: usize) -> Option<&Score> {
        let id = self.players[i].account;
        self.results.as_ref()?.scores.iter().find(|s| s.account == id)
    }

    pub fn seen(&self, i: usize) -> Seen {
        let p = &self.players[i];
        let mut s = Seen::default();
        for h in &self.hits {
            if h.by == i && self.players[h.to].team != p.team {
                s.damage += h.damage;
                s.hits += (h.cause == Cause::Shell) as u32;
            }
            if h.to == i {
                s.taken += h.damage;
            }
        }
        s.kills = self.kills.iter().filter(|k| k.by == Some(i) && self.players[k.to].team != p.team).count() as u32;
        // guided missiles leave no shot record, only the hit
        s.shots = (self.shots.iter().filter(|x| x.by == i).count() as u32).max(s.hits);
        s.hp_left = if p.died.is_some() { 0 } else { p.hp.last().map_or(p.max_hp, |h| h.1) };
        s.alive = (p.died.unwrap_or(self.end) - self.start).max(0.0);
        for w in p.path.windows(2) {
            // no distance across a gap where the tank was hidden
            if w[1].t - w[0].t < 1.5 && w[1].t <= p.died.unwrap_or(f32::MAX) {
                s.driven += (w[1].x - w[0].x).hypot(w[1].z - w[0].z);
            }
        }
        s
    }

    pub fn seen_kills(&self, i: usize) -> u64 {
        self.score(i).map_or(self.seen(i).kills as u64, |s| s.kills)
    }

    /// The battle as if it had stopped at `t`, for the numbers up to then.
    pub fn clone_until(&self, t: f32) -> Replay {
        let mut r = Replay { me: self.me, start: self.start, end: self.end.min(t), players: self.players.clone(), ..Default::default() };
        r.hits = self.hits.iter().filter(|h| h.t <= t).copied().collect();
        r.shots = self.shots.iter().filter(|h| h.t <= t).copied().collect();
        r.kills = self.kills.iter().filter(|h| h.t <= t).copied().collect();
        for p in &mut r.players {
            p.path.truncate(p.path.partition_point(|q| q.t <= t));
            p.hp.retain(|h| h.0 <= t);
            p.died = p.died.filter(|d| *d <= t);
        }
        r
    }

    /// Where a tank is at `t`, and whether it's visible right then.
    pub fn at(&self, i: usize, t: f32) -> Option<(Point, bool)> {
        let p = &self.players[i];
        let n = p.path.partition_point(|q| q.t <= t);
        let a = *p.path.get(n.checked_sub(1)?)?;
        let visible = p.seen.iter().any(|s| t >= s.0 && t <= s.1);
        let Some(b) = p.path.get(n).filter(|b| b.t - a.t < 1.5) else { return Some((a, visible)) };
        let k = (t - a.t) / (b.t - a.t).max(1e-4);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        Some((
            Point { t, x: mix(a.x, b.x), z: mix(a.z, b.z), yaw: a.yaw + turn(b.yaw - a.yaw) * k, turret: a.turret + turn(b.turret - a.turret) * k },
            visible,
        ))
    }

    pub fn hp_at(&self, i: usize, t: f32) -> i32 {
        let p = &self.players[i];
        if p.died.is_some_and(|d| t >= d) {
            return 0;
        }
        p.hp.iter().rev().find(|h| h.0 <= t).map_or(p.max_hp, |h| h.1)
    }
}

/// Shortest way round, in -π..π.
fn turn(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (a + PI).rem_euclid(TAU) - PI
}

// ---------------------------------------------------------------- files

/// Opens a `.wotbreplay`, zipped or as a folder.
pub fn open(path: &Path) -> Result<Replay, String> {
    let (meta, data, results);
    if path.is_dir() {
        let file = |n: &str| dvpl::read(&path.join(format!("{n}.dvpl"))).or_else(|_| std::fs::read(path.join(n)).map_err(|e| e.to_string()));
        meta = file("meta.json")?;
        data = file("data.wotreplay")?;
        results = file("battle_results.dat").ok();
    } else {
        let zip = std::fs::read(path).map_err(|e| e.to_string())?;
        meta = unzip(&zip, "meta.json").ok_or("no meta.json inside")?;
        data = unzip(&zip, "data.wotreplay").ok_or("no battle data inside")?;
        results = unzip(&zip, "battle_results.dat");
    }
    parse(&meta, &data, results.as_deref())
}

/// One file out of a zip archive.
fn unzip(zip: &[u8], name: &str) -> Option<Vec<u8>> {
    let e = directory(zip)?.into_iter().find(|e| e.name == name.as_bytes())?;
    match e.method {
        0 => Some(e.body.to_vec()),
        8 => miniz_oxide::inflate::decompress_to_vec_with_limit(e.body, e.size.min(MAX)).ok(),
        _ => None,
    }
}

/// Every uncompressed file in a zip archive.
pub fn zip_files(zip: &[u8]) -> Option<Vec<(String, &[u8])>> {
    directory(zip)?.into_iter().map(|e| (e.method == 0).then(|| (String::from_utf8_lossy(e.name).into_owned(), e.body))).collect()
}

struct Packed<'a> {
    name: &'a [u8],
    method: usize,
    size: usize,
    body: &'a [u8],
}

fn directory(zip: &[u8]) -> Option<Vec<Packed<'_>>> {
    let u16_at = |p: usize| Some(u16::from_le_bytes(zip.get(p..p.checked_add(2)?)?.try_into().ok()?) as usize);
    let u32_at = |p: usize| Some(u32::from_le_bytes(zip.get(p..p.checked_add(4)?)?.try_into().ok()?) as usize);
    // the directory is found from the end record, which sits in the last 64 KiB
    let floor = zip.len().saturating_sub(65_557);
    let end = (floor..zip.len().saturating_sub(21)).rev().find(|p| zip[*p..].starts_with(b"PK\x05\x06"))?;
    let (count, mut p) = (u16_at(end + 10)?, u32_at(end + 16)?);
    let mut out = vec![];
    for _ in 0..count {
        if !zip.get(p..)?.starts_with(b"PK\x01\x02") {
            return None;
        }
        let (method, packed, size) = (u16_at(p + 10)?, u32_at(p + 20)?, u32_at(p + 24)?);
        let (n, extra, comment, local) = (u16_at(p + 28)?, u16_at(p + 30)?, u16_at(p + 32)?, u32_at(p + 42)?);
        let at = local.checked_add(30)?.checked_add(u16_at(local.checked_add(26)?)?)?.checked_add(u16_at(local.checked_add(28)?)?)?;
        out.push(Packed { name: zip.get(p + 46..p + 46 + n)?, method, size, body: zip.get(at..at.checked_add(packed)?)? });
        p += 46 + n + extra + comment;
    }
    Some(out)
}

// ---------------------------------------------------------------- bytes

struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }
    fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f32(&mut self) -> Option<f32> {
        self.u32().map(f32::from_bits).filter(|v| v.is_finite())
    }
    fn vec3(&mut self) -> Option<[f32; 3]> {
        Some([self.f32()?, self.f32()?, self.f32()?])
    }
    /// One byte, or `FF` and three bytes.
    fn len(&mut self) -> Option<usize> {
        match self.u8()? {
            0xFF => self.take(3).map(|b| b[0] as usize | (b[1] as usize) << 8 | (b[2] as usize) << 16),
            n => Some(n as usize),
        }
    }
    fn varint(&mut self) -> Option<u64> {
        let mut v = 0;
        for shift in (0..64).step_by(7) {
            let b = self.u8()?;
            v |= ((b & 127) as u64) << shift;
            if b < 128 {
                return Some(v);
            }
        }
        None
    }
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

/// A protobuf message as (field, value) pairs.
struct Message<'a>(Vec<(u64, Value<'a>)>);

impl<'a> Message<'a> {
    fn parse(b: &'a [u8]) -> Option<Self> {
        let mut b = Bytes(b);
        let mut out = vec![];
        while !b.0.is_empty() {
            let key = b.varint()?;
            let value = match key & 7 {
                0 => Value::Int(b.varint()?),
                1 => Value::Bytes(b.take(8)?),
                5 => Value::Bytes(b.take(4)?),
                2 => {
                    let n = b.varint()? as usize;
                    Value::Bytes(b.take(n)?)
                }
                _ => return None,
            };
            out.push((key >> 3, value));
        }
        Some(Message(out))
    }
    fn int(&self, field: u64) -> u64 {
        self.0.iter().find_map(|(f, v)| if let (true, Value::Int(n)) = (*f == field, v) { Some(*n) } else { None }).unwrap_or(0)
    }
    fn all(&self, field: u64) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0.iter().filter_map(move |(f, v)| if let (true, Value::Bytes(b)) = (*f == field, *v) { Some(b) } else { None })
    }
    fn bytes(&self, field: u64) -> Option<&'a [u8]> {
        self.all(field).next()
    }
    fn text(&self, field: u64) -> String {
        self.bytes(field).map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default()
    }
    fn message(&self, field: u64) -> Option<Message<'a>> {
        Message::parse(self.bytes(field)?)
    }
}

// ---------------------------------------------------------------- packets

pub fn parse(meta: &[u8], data: &[u8], results: Option<&[u8]>) -> Result<Replay, String> {
    let meta: serde_json::Value = serde_json::from_slice(meta).map_err(|e| format!("meta.json: {e}"))?;
    let text = |k: &str| meta[k].as_str().unwrap_or("").to_string();
    let mut r = Replay {
        version: text("version"),
        map: text("mapName"),
        map_id: meta["mapId"].as_u64().unwrap_or(0) as u32,
        started: text("battleStartTime").parse().unwrap_or(0),
        results: results.and_then(battle_results),
        ..Default::default()
    };
    packets(data, &mut r).ok_or("the battle data doesn't look like a replay")?;
    if r.players.is_empty() {
        return Err(format!("no tanks found in this recording (game {})", r.version));
    }
    let name = text("playerName");
    r.me = r.me.or_else(|| r.players.iter().position(|p| p.name == name && !name.is_empty()));
    if let Some(res) = &r.results {
        r.winner = res.winner.or(r.winner);
    }
    Ok(r)
}

fn packets(data: &[u8], r: &mut Replay) -> Option<()> {
    let mut b = Bytes(data);
    if b.u32()? != 0x1234_5678 {
        return None;
    }
    b.take(8)?;
    for _ in 0..2 {
        // client hash, then the version
        let n = b.u8()? as usize;
        b.take(n)?;
    }
    b.u8()?;

    let mut who: HashMap<u32, usize> = HashMap::new();
    // tanks can show up before the player list does
    let mut early: Vec<(f32, &[u8])> = vec![];
    let mut landed: HashMap<u32, usize> = HashMap::new();
    let mut turret: HashMap<u32, f32> = HashMap::new();
    let mut own = None;
    let mut last = 0.0f32;
    let (mut start, mut end) = (None, None);

    while !b.0.is_empty() {
        // a crashed game leaves a cut-off last packet
        let Some((n, kind, t)) = (|| Some((b.u32()? as usize, b.u32()?, b.f32()?)))() else { break };
        let Some(body) = b.take(n) else { break };
        // the closing packets have no real time
        if kind < 100 && t > last {
            last = t;
        }
        let mut p = Bytes(body);
        match kind {
            5 if body.get(4) == Some(&2) => {
                if r.players.is_empty() { early.push((t, body)) } else { enter(r, &who, t, body); }
            }
            4 => {
                if let Some(&i) = p.u32().and_then(|e| who.get(&e)) {
                    if let Some(s) = r.players[i].seen.last_mut() {
                        s.1 = t;
                    }
                }
            }
            10 => {
                let Some(e) = p.u32() else { continue };
                let parent = p.take(8).map_or(0, |b| u32::from_le_bytes([b[4], b[5], b[6], b[7]]));
                if parent != 0 {
                    // the camera riding on the recorder's tank
                    own = own.or(Some(parent));
                    continue;
                }
                let (Some(&i), Some(pos), Some(_), Some(rot)) = (who.get(&e), p.vec3(), p.vec3(), p.vec3()) else { continue };
                let path = &mut r.players[i].path;
                if path.last().is_none_or(|q| t - q.t >= 0.19) {
                    path.push(Point { t, x: pos[0], z: pos[2], yaw: rot[0], turret: turret.get(&e).copied().unwrap_or(0.0) });
                }
            }
            7 => {
                let (Some(e), Some(2), Some(_)) = (p.u32(), p.u32(), p.u32()) else { continue };
                if let Some(v) = p.u16() {
                    turret.insert(e, (v >> 6) as f32 / 1024.0 * std::f32::consts::TAU - std::f32::consts::PI);
                }
            }
            8 => {
                let (Some(e), Some(sub), Some(_)) = (p.u32(), p.u32(), p.u32()) else { continue };
                match sub {
                    1 => {
                        // health changed: what's left, who did it, how
                        let (Some(&to), Some(hp), Some(by), Some(cause)) = (who.get(&e), p.u16(), p.u32(), p.u8()) else { continue };
                        let hp = (hp as i16).max(0) as i32;
                        let tank = &mut r.players[to];
                        let damage = tank.hp.last().map_or(tank.max_hp, |h| h.1) - hp;
                        tank.hp.push((t, hp));
                        if let (Some(&by), true) = (who.get(&by), damage > 0) {
                            let cause = match cause {
                                0 => Cause::Shell,
                                1 => Cause::Fire,
                                2 => Cause::Ram,
                                _ => Cause::Other,
                            };
                            r.hits.push(Hit { t, by, to, damage, cause });
                        }
                    }
                    29 => {
                        let (Some(e), Some(shot), Some(_), Some(from)) = (p.u32(), p.u32(), p.u8(), p.vec3()) else { continue };
                        if let Some(&by) = who.get(&e) {
                            landed.insert(shot, r.shots.len());
                            r.shots.push(Shot { t, by, from: [from[0], from[2]], to: None });
                        }
                    }
                    20 => {
                        let (Some(shot), Some(to)) = (p.u32(), p.vec3()) else { continue };
                        if let Some(s) = landed.get(&shot) {
                            r.shots[*s].to = Some([to[0], to[2]]);
                        }
                    }
                    48 => {
                        let Some((field, m)) = (|| {
                            let field = p.varint()?;
                            let n = p.len()?;
                            Some((field, Message::parse(p.take(n)?)?))
                        })() else { continue };
                        match field {
                            1 if r.players.is_empty() => {
                                roster(r, &m);
                                who = r.players.iter().enumerate().map(|(i, p)| (p.entity, i)).collect();
                                for (t, body) in early.drain(..) {
                                    enter(r, &who, t, body);
                                }
                            }
                            3 => {
                                let Some(m) = m.message(3) else { continue };
                                match m.int(1) {
                                    3 => start = start.or(Some(t)),
                                    4 => {
                                        end = end.or(Some(t));
                                        r.winner = Some(m.int(5) as u32).filter(|w| *w > 0);
                                    }
                                    _ => {}
                                }
                            }
                            6 => {
                                let Some(m) = m.message(6) else { continue };
                                if let Some(&to) = who.get(&(m.int(1) as u32)) {
                                    r.players[to].died.get_or_insert(t);
                                    r.kills.push(Kill { t, by: who.get(&(m.int(2) as u32)).copied(), to });
                                }
                            }
                            13 => {
                                let Some(m) = m.message(12) else { continue };
                                let mut now = r.points.last().copied().unwrap_or((t, 0, 0));
                                now.0 = t;
                                if m.int(1) == 1 { now.1 = m.int(2) as u32 } else { now.2 = m.int(2) as u32 }
                                r.points.push(now);
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    r.start = start.unwrap_or(0.0);
    r.end = end.unwrap_or(last).max(r.start);
    r.me = own.and_then(|e| who.get(&e).copied());
    Some(())
}

/// A tank comes into view.
fn enter(r: &mut Replay, who: &HashMap<u32, usize>, t: f32, body: &[u8]) -> Option<()> {
    let mut p = Bytes(body);
    let tank = &mut r.players[*who.get(&p.u32()?)?];
    // open until a packet says it left
    tank.seen.push((t, f32::MAX));
    p.take(10)?;
    let (pos, rot) = (p.vec3()?, p.vec3()?);
    tank.path.push(Point { t, x: pos[0], z: pos[2], yaw: rot[0], turret: 0.0 });
    p.take(4)?;
    // numbered fields: count, 00 _, 01 _, 02 aa aa, 03 hp hp, ... 0D max max, then
    // nothing or 0E (how many fields there are changes between versions)
    let state = p.0;
    if state.first().is_some_and(|n| (12..40).contains(n)) && state.get(8) == Some(&3) {
        let hp = i16::from_le_bytes([*state.get(9)?, *state.get(10)?]).max(0) as i32;
        let at = (11..state.len().saturating_sub(2)).rev().find(|k| state[*k] == 13 && state.get(k + 3).is_none_or(|b| *b == 14));
        let max = at.map_or(0, |k| u16::from_le_bytes([state[k + 1], state[k + 2]]) as i32).max(hp);
        tank.max_hp = tank.max_hp.max(max);
        if tank.hp.last().is_none_or(|h| h.1 != hp) {
            tank.hp.push((t, hp));
        }
    }
    Some(())
}

fn roster(r: &mut Replay, m: &Message) {
    let Some(list) = m.message(1) else { return };
    for p in list.all(1).filter_map(Message::parse) {
        r.players.push(Player {
            entity: p.int(1) as u32,
            name: p.text(3),
            clan: p.text(8),
            team: p.int(4) as u32,
            tank: p.bytes(2).filter(|b| b.len() >= 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]) as u32),
            account: p.int(7),
            ..Default::default()
        });
    }
}

// ---------------------------------------------------------------- results

/// The file is a pickled pair: battle id and a protobuf message as a string.
fn battle_results(b: &[u8]) -> Option<Results> {
    let m = Message::parse(pickled_string(b)?)?;
    let me = m.message(8)?;
    let mut scores = vec![];
    for p in m.all(301).filter_map(Message::parse) {
        let Some(i) = p.message(2) else { continue };
        scores.push(Score {
            account: i.int(101),
            credits: i.int(2),
            xp: i.int(3),
            shots: i.int(4),
            hits: i.int(5),
            pens: i.int(7),
            damage: i.int(8),
            assist: i.int(9) + i.int(10),
            blocked: i.int(117),
            hits_taken: i.int(12),
            bounced: i.int(13),
            kills: i.int(18),
        });
    }
    Some(Results { winner: Some(m.int(3) as u32).filter(|w| *w > 0), total_credits: me.int(2), total_xp: me.int(3), scores })
}

/// First string in a pickle, stepping over the number in front of it. Nothing in
/// the pickle is run.
fn pickled_string(b: &[u8]) -> Option<&[u8]> {
    let mut p = Bytes(b);
    loop {
        match p.u8()? {
            0x80 | b'K' | b'q' => drop(p.take(1)?),
            b'(' => {}
            b'M' => drop(p.take(2)?),
            b'J' | b'r' => drop(p.take(4)?),
            0x95 => drop(p.take(8)?),
            // numbers written as text
            b'L' | b'I' => while p.u8()? != b'\n' {},
            0x8a => {
                let n = p.u8()? as usize;
                p.take(n)?;
            }
            b'U' | b'C' => {
                let n = p.u8()? as usize;
                return p.take(n);
            }
            b'T' | b'B' => {
                let n = p.u32()? as usize;
                return p.take(n);
            }
            _ => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(n: u64, v: Value) -> Vec<u8> {
        fn varint(mut v: u64, out: &mut Vec<u8>) {
            while v > 127 {
                out.push(v as u8 | 128);
                v >>= 7;
            }
            out.push(v as u8);
        }
        let mut out = vec![];
        match v {
            Value::Int(i) => {
                varint(n << 3, &mut out);
                varint(i, &mut out);
            }
            Value::Bytes(b) => {
                varint(n << 3 | 2, &mut out);
                varint(b.len() as u64, &mut out);
                out.extend(b);
            }
        }
        out
    }
    fn ints(v: &[(u64, u64)]) -> Vec<u8> {
        v.iter().flat_map(|(n, i)| field(*n, Value::Int(*i))).collect()
    }

    #[test]
    fn reads_battle_results() {
        let info = ints(&[(2, 37037), (3, 1833), (4, 24), (5, 20), (7, 20), (8, 7142), (9, 1000), (10, 406), (18, 3), (101, 77), (117, 850)]);
        let row = [ints(&[(1, 5)]), field(2, Value::Bytes(&info))].concat();
        let body = [ints(&[(3, 2)]), field(8, Value::Bytes(&ints(&[(2, 214814), (3, 2749)]))), field(301, Value::Bytes(&row))].concat();
        let mut file = b"\x80\x02\x8a\x06\x01\x02\x03\x04\x05\x06T".to_vec();
        file.extend((body.len() as u32).to_le_bytes());
        file.extend(&body);
        file.extend(b"q\x01\x86.");
        let r = battle_results(&file).unwrap();
        assert_eq!((r.winner, r.total_credits, r.total_xp), (Some(2), 214814, 2749));
        let s = &r.scores[0];
        assert_eq!((s.account, s.damage, s.assist, s.blocked, s.kills, s.credits), (77, 7142, 1406, 850, 3, 37037));
        // cut off anywhere: no result, no crash
        for n in 0..file.len() {
            battle_results(&file[..n]);
        }
    }

    #[test]
    fn reads_the_demo_replays() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let dir = Path::new(&install).join("Data/replays");
        let mut n = 0;
        for f in std::fs::read_dir(dir).unwrap().flatten().filter(|f| f.path().is_dir()) {
            let r = open(&f.path()).unwrap_or_else(|e| panic!("{:?}: {e}", f.path()));
            let me = r.me.expect("recorder");
            assert!(r.players.len() >= 14, "{:?}", f.path());
            assert!(r.duration() > 60.0 && r.duration() < 430.0, "{:?} {}", f.path(), r.duration());
            assert!(r.hits.len() > 30 && r.shots.len() > 50 && r.kills.len() > 5);
            for (i, p) in r.players.iter().enumerate() {
                assert!(p.path.iter().all(|q| q.x.abs() < 320.0 && q.z.abs() < 320.0), "{:?} {}", f.path(), p.name);
                assert!(p.path.windows(2).all(|w| w[0].t <= w[1].t));
                let s = r.seen(i);
                // hit points can also go up: healing, and the modes with a second life
                let healed: i32 = p.hp.windows(2).map(|w| (w[1].1 - w[0].1).max(0)).sum();
                assert!(s.taken <= p.max_hp + healed, "{:?} {} lost {} of {}", f.path(), p.name, s.taken, p.max_hp);
                assert!(s.hits <= s.shots);
                assert_eq!(r.clone_until(f32::MAX).seen(i), s);
            }
            let s = r.seen(me);
            println!("{:<30} {:>4.0}s {:<14} {:?} won {:?} {:?}", f.file_name().to_string_lossy(), r.duration(), r.players[me].name, r.map, r.won(), s);
            n += 1;
        }
        println!("{n} replays");
    }

    /// The hull points where the tank is going (or straight back).
    #[test]
    fn heading_matches_movement() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let r = open(&Path::new(&install).join("Data/replays/faust.wotbreplay")).unwrap();
        let (mut ahead, mut n) = (0.0, 0);
        for w in r.players.iter().flat_map(|p| p.path.windows(2)) {
            let (dx, dz) = (w[1].x - w[0].x, w[1].z - w[0].z);
            let d = dx.hypot(dz);
            if d > 1.0 && w[1].t - w[0].t < 0.5 {
                ahead += ((dx * w[0].yaw.sin() + dz * w[0].yaw.cos()) / d).abs();
                n += 1;
            }
        }
        println!("{n} steps, {:.3} along the hull", ahead / n as f32);
        assert!(n > 500 && ahead / n as f32 > 0.95);
    }

    #[test]
    fn broken_files_dont_crash() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let dir = Path::new(&install).join("Data/replays/faust.wotbreplay");
        let Ok(data) = dvpl::read(&dir.join("data.wotreplay.dvpl")) else { return };
        let meta = br#"{"version":"x","mapName":"faust","mapId":39}"#;
        let cut = &data[..200_000];
        let mut seed = 7u32;
        for _ in 0..60 {
            let mut d = cut.to_vec();
            for _ in 0..200 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let at = seed as usize % d.len();
                d[at] = (seed >> 24) as u8;
            }
            if let Ok(r) = parse(meta, &d, None) {
                for i in 0..r.players.len() {
                    r.seen(i);
                    r.at(i, 50.0);
                }
            }
        }
        assert!(unzip(b"PK\x05\x06", "a").is_none());
        assert!(unzip(&[0; 100], "a").is_none());
    }

    #[test]
    fn unzips() {
        // a.txt deflated, b.txt stored
        let raw = b"hello hello hello hello";
        let packed = miniz_oxide::deflate::compress_to_vec(raw, 6);
        let (mut zip, mut dir) = (vec![], vec![]);
        for (name, method, body) in [("a.txt", 8u16, packed.as_slice()), ("b.txt", 0, raw.as_slice())] {
            let at = zip.len() as u32;
            zip.extend(b"PK\x03\x04");
            zip.extend([0; 22]);
            zip.extend((name.len() as u16).to_le_bytes());
            zip.extend([0; 2]);
            zip.extend(name.as_bytes());
            zip.extend(body);
            dir.extend(b"PK\x01\x02");
            dir.extend([0; 6]);
            dir.extend(method.to_le_bytes());
            dir.extend([0; 8]);
            dir.extend((body.len() as u32).to_le_bytes());
            dir.extend((raw.len() as u32).to_le_bytes());
            dir.extend((name.len() as u16).to_le_bytes());
            dir.extend([0; 12]);
            dir.extend(at.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let at = zip.len() as u32;
        zip.extend(&dir);
        zip.extend(b"PK\x05\x06");
        zip.extend([0; 6]);
        zip.extend(2u16.to_le_bytes());
        zip.extend((dir.len() as u32).to_le_bytes());
        zip.extend(at.to_le_bytes());
        zip.extend([0; 2]);
        assert_eq!(unzip(&zip, "a.txt").unwrap(), raw);
        assert_eq!(unzip(&zip, "b.txt").unwrap(), raw);
        assert!(unzip(&zip, "c.txt").is_none());
    }
}
