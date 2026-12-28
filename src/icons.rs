//! The game's own item icons, read from the local install at runtime.
//! Nothing from the game is bundled with the app.
//!
//! An item's `icon` name is looked up in the UI style sheets, which point at a
//! sprite: either a standalone webp with an `extr` chunk holding its rectangle,
//! or a `.txt` descriptor next to a shared `texture0` atlas.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui::{self, Color32, ColorImage, TextureHandle};

use crate::dvpl;

const STYLES: [&str; 6] = [
    "UI/Screens3/Lobby/Inventory/OptionalDevices/OptionalDevicesItemImage.style.yaml",
    "UI/Styles/Lobby/Inventory/InventoryNormalStyles.yaml",
    "UI/Styles/Lobby/Inventory/Event/InventoryBigStyles.yaml",
    "UI/Styles/Lobby/Inventory/Event/InventoryNormalStyles.yaml",
    "UI/Screens3/Lobby/Inventory/Equipment/EquipmentItemImage.style.yaml",
    "UI/Screens/Battle/Styles/BattleEquipmentStyles.yaml",
];

struct Bitmap {
    w: usize,
    h: usize,
    /// RGBA, straight alpha
    px: Vec<u8>,
}

pub struct Icons {
    files: Files,
    sprites: HashMap<String, String>,
    textures: HashMap<(String, usize), Option<TextureHandle>>,
    thumbs: Option<Thumbs>,
}

/// Pictures from the game folder.
struct Files {
    data: PathBuf,
    atlases: HashMap<PathBuf, Option<Bitmap>>,
}

/// Reads pictures for long lists on another thread, so scrolling never waits for the disk.
struct Thumbs {
    ask: Sender<Job>,
    done: Receiver<(Key, Option<ColorImage>)>,
    asked: HashSet<Key>,
}

type Key = (String, usize);

struct Job {
    key: Key,
    kind: Kind,
}

#[derive(Clone, Copy)]
enum Kind {
    Icon,
    /// a camo's pattern
    Pattern,
    Minimap,
}

pub enum Thumb {
    Ready(TextureHandle),
    Waiting,
    Missing,
}

impl Thumbs {
    fn start(data: PathBuf, ctx: egui::Context) -> Thumbs {
        let ((ask, jobs), (tx, done)) = (channel::<Job>(), channel());
        std::thread::spawn(move || {
            let mut files = Files { data, atlases: HashMap::new() };
            let mut list = vec![];
            loop {
                if list.is_empty() {
                    let Ok(job) = jobs.recv() else { return };
                    list.push(job);
                }
                list.extend(jobs.try_iter());
                // what came into view last goes first
                let Some(Job { key, kind }) = list.pop() else { continue };
                let bitmap = match kind {
                    Kind::Icon => files.find(&key.0),
                    Kind::Pattern => files.pattern(&key.0, key.1),
                    Kind::Minimap => files.minimap(key.0.trim_start_matches("minimap/")),
                };
                // 0 is as big as the file has it
                let image = bitmap.map(|b| if key.1 == 0 { ColorImage::from_rgba_unmultiplied([b.w, b.h], &b.px) } else { fit(&b, key.1) });
                if tx.send((key, image)).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Thumbs { ask, done, asked: HashSet::new() }
    }
}

/// Where a sprite sits in its texture and on its own canvas.
#[derive(Debug, PartialEq)]
struct Sprite {
    canvas: [usize; 2],
    rect: [usize; 4],
    offset: [usize; 2],
}

impl Icons {
    pub fn new(install: &Path) -> Self {
        let data = install.join("Data");
        let mut sprites = HashMap::new();
        for s in STYLES {
            if let Ok(src) = dvpl::read_string(&data.join(format!("{s}.dvpl"))) {
                parse_styles(&src, &mut sprites);
            }
        }
        Icons { files: Files { data, atlases: HashMap::new() }, sprites, textures: HashMap::new(), thumbs: None }
    }

    /// Icon of an equipment, provision or consumable.
    pub fn item(&mut self, ctx: &egui::Context, icon: &str, points: f32) -> Option<TextureHandle> {
        // one skill is only listed by its battle marker
        let path = self.sprites.get(icon).or_else(|| self.sprites.get(&format!("{icon}Mark")))?.clone();
        self.sprite(ctx, &path, points)
    }

    pub fn shell(&mut self, ctx: &egui::Context, icon: &str, points: f32) -> Option<TextureHandle> {
        self.sprite(ctx, &format!("Gfx/Shared/tank-supply/ammunition/normal/{icon}_m"), points)
    }

    /// `name` is Turret, Gun, Engine or Chassis.
    pub fn module(&mut self, ctx: &egui::Context, name: &str, points: f32) -> Option<TextureHandle> {
        self.sprite(ctx, &format!("Gfx/UI/ModulesTechTree/vehicle{name}"), points)
    }

    /// Any sprite by its path under `Data`, without the extension.
    pub fn picture(&mut self, ctx: &egui::Context, path: &str, points: f32) -> Option<TextureHandle> {
        self.sprite(ctx, path, points)
    }

    /// The same or a camo's pattern, by its path under `Data`, without the extension.
    /// Read on another thread.
    pub fn thumb(&mut self, ctx: &egui::Context, path: &str, pattern: bool, points: f32) -> Thumb {
        let size = (points * ctx.pixels_per_point()).round().max(1.0) as usize;
        self.ask(ctx, (path.to_string(), size), if pattern { Kind::Pattern } else { Kind::Icon })
    }

    fn ask(&mut self, ctx: &egui::Context, key: Key, kind: Kind) -> Thumb {
        let thumbs = self.thumbs.get_or_insert_with(|| Thumbs::start(self.files.data.clone(), ctx.clone()));
        for (key, image) in thumbs.done.try_iter() {
            thumbs.asked.remove(&key);
            let tex = image.map(|i| ctx.load_texture(format!("{}#{}", key.0, key.1), i, egui::TextureOptions::LINEAR));
            self.textures.insert(key, tex);
        }
        match self.textures.get(&key) {
            Some(Some(t)) => return Thumb::Ready(t.clone()),
            Some(None) => return Thumb::Missing,
            None => {}
        }
        if !thumbs.asked.contains(&key) {
            if thumbs.ask.send(Job { key: key.clone(), kind }).is_err() {
                return Thumb::Missing;
            }
            thumbs.asked.insert(key);
        }
        Thumb::Waiting
    }

    /// The in-battle minimap, read on another thread. `points` is the side of a small
    /// one, None gives the full size.
    pub fn minimap(&mut self, ctx: &egui::Context, map: &str, points: Option<f32>) -> Thumb {
        let size = points.map_or(0, |p| (p * ctx.pixels_per_point()).round().max(1.0) as usize);
        self.ask(ctx, (format!("minimap/{map}"), size), Kind::Minimap)
    }

    /// Whether the game folder has a minimap for it.
    pub fn has_minimap(&self, map: &str) -> bool {
        self.files.minimaps(map).iter().any(|m| !m.is_empty())
    }

    fn sprite(&mut self, ctx: &egui::Context, path: &str, points: f32) -> Option<TextureHandle> {
        let size = (points * ctx.pixels_per_point()).round().max(1.0) as usize;
        let key = (path.to_string(), size);
        if let Some(t) = self.textures.get(&key) {
            return t.clone();
        }
        let tex = self
            .files
            .find(path)
            .map(|b| ctx.load_texture(format!("{path}#{size}"), fit(&b, size), egui::TextureOptions::LINEAR));
        self.textures.insert(key, tex.clone());
        tex
    }

}

impl Files {
    /// A map's minimap files, without extensions, then the ones it may share: "rudniki_02"
    /// is a part of "rudniki". Their names aren't fixed.
    fn minimaps(&self, map: &str) -> [Vec<String>; 2] {
        const ROOT: &str = "Gfx/UI/BattleScreenHUD/minimap";
        [map, map.trim_end_matches(char::is_numeric).trim_end_matches('_')].map(|m| {
            let names = std::fs::read_dir(self.data.join(ROOT).join(m)).into_iter().flatten().flatten().map(|f| f.file_name().to_string_lossy().into_owned());
            names.filter_map(|n| Some(format!("{ROOT}/{m}/{}", n.strip_suffix(".packed.webp.dvpl").or(n.strip_suffix(".txt.dvpl"))?))).collect()
        })
    }

    /// The biggest square picture of a map.
    fn minimap(&mut self, map: &str) -> Option<Bitmap> {
        let mut found: Option<Bitmap> = None;
        for paths in self.minimaps(map) {
            for b in paths.iter().filter_map(|p| self.load(p)) {
                let square = b.w.min(b.h) * 10 >= b.w.max(b.h) * 9;
                if square && b.w >= 64 && found.as_ref().is_none_or(|o| b.w > o.w) {
                    found = Some(b);
                }
            }
            if found.is_some() {
                break;
            }
        }
        found
    }

    /// A camo's pattern, at least `size` big.
    fn pattern(&self, path: &str, size: usize) -> Option<Bitmap> {
        let l = crate::texture::small(&self.data.join(path), size).ok()?;
        // its alpha says where it moves, not where it's see-through
        Some(Bitmap { w: l.w, h: l.h, px: l.px.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect() })
    }

    /// Prefers the large, double-resolution version of a sprite.
    fn find(&mut self, path: &str) -> Option<Bitmap> {
        let big = path.replace("/Normal/", "/Big/").replace("/normal/", "/big/");
        // "_s" and "_xs" sprites often have a sharper "_m" twin, in the same or the big folder
        let stem = path.strip_suffix("_xs").or(path.strip_suffix("_s")).map(|b| format!("{b}_m"));
        let mut names: Vec<String> = stem.iter().flat_map(|m| [m.replace("/small/", "/big/").replace("/normal/", "/big/").replace("/Normal/", "/Big/"), m.clone()]).collect();
        names.extend([big, path.to_string()]);
        for p in names.iter().map(|n| format!("{n}@2x")).chain(names.iter().cloned()) {
            if let Some(b) = self.load(&p) {
                return Some(b);
            }
        }
        None
    }

    fn load(&mut self, path: &str) -> Option<Bitmap> {
        if let Ok(bytes) = dvpl::read(&self.data.join(format!("{path}.packed.webp.dvpl"))) {
            let tex = decode(&bytes)?;
            let sprite = extr_chunk(&bytes).and_then(|s| parse_sprite(&s)).unwrap_or(Sprite {
                canvas: [tex.w, tex.h],
                rect: [0, 0, tex.w, tex.h],
                offset: [0, 0],
            });
            return cut(&tex, &sprite);
        }
        let txt = self.data.join(format!("{path}.txt.dvpl"));
        let desc = dvpl::read_string(&txt).ok()?;
        let atlas = txt.with_file_name(format!("{}.dvpl", desc.lines().nth(1)?.trim()));
        let tex = self
            .atlases
            .entry(atlas.clone())
            .or_insert_with(|| dvpl::read(&atlas).ok().and_then(|b| decode(&b)))
            .as_ref()?;
        cut(tex, &parse_sprite(&desc)?)
    }
}

/// Style sheets are a flat list of `selectors:` followed by a `bg-sprite:`.
/// The first sheet that names an icon wins.
fn parse_styles(src: &str, out: &mut HashMap<String, String>) {
    let mut names: Vec<String> = vec![];
    for line in src.lines().map(str::trim) {
        if line.contains("selectors:") {
            names.clear();
        } else if let Some(sel) = line.strip_prefix("- \".") {
            let class = sel.split([' ', '"']).next().unwrap_or("");
            if let Some(n) = class.rsplit('.').next() {
                names.push(n.to_string());
            }
        } else if let Some(v) = line.strip_prefix("bg-sprite:") {
            let p = v.trim().trim_matches('"').trim_start_matches("~res:").trim_start_matches('/');
            let p = p.trim_end_matches(".txt").trim_end_matches(".psd");
            for n in names.drain(..) {
                out.entry(n).or_insert_with(|| p.to_string());
            }
        }
    }
}

/// Lines: version, texture name, canvas size, frame count, `x y w h offx offy …`
fn parse_sprite(desc: &str) -> Option<Sprite> {
    let line = |n: usize| -> Vec<usize> {
        desc.lines().nth(n).unwrap_or("").split_whitespace().map_while(|v| v.parse().ok()).collect()
    };
    let (canvas, r) = (line(2), line(4));
    if r.len() < 4 || r[2] == 0 || r[3] == 0 {
        return None;
    }
    let offset = [r.get(4).copied().unwrap_or(0), r.get(5).copied().unwrap_or(0)];
    // never smaller than the sprite itself, never absurdly large
    let side = |i: usize| canvas.get(i).copied().unwrap_or(0).max(offset[i] + r[i + 2]);
    let canvas = [side(0), side(1)];
    (canvas[0] <= 4096 && canvas[1] <= 4096).then_some(Sprite { canvas, rect: [r[0], r[1], r[2], r[3]], offset })
}

fn extr_chunk(b: &[u8]) -> Option<String> {
    let mut i = 12;
    while i + 8 <= b.len() {
        let n = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let body = b.get(i + 8..(i + 8).checked_add(n)?)?;
        if &b[i..i + 4] == b"extr" {
            return Some(String::from_utf8_lossy(body).replace('\0', ""));
        }
        i += 8 + n + n % 2;
    }
    None
}

fn decode(bytes: &[u8]) -> Option<Bitmap> {
    let mut d = image_webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = d.dimensions();
    let mut buf = vec![0; d.output_buffer_size()?];
    d.read_image(&mut buf).ok()?;
    let px = if d.has_alpha() {
        buf
    } else {
        buf.chunks_exact(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect()
    };
    Some(Bitmap { w: w as usize, h: h as usize, px })
}

fn cut(tex: &Bitmap, s: &Sprite) -> Option<Bitmap> {
    let [x, y, w, h] = s.rect;
    if x + w > tex.w || y + h > tex.h {
        return None;
    }
    let [cw, ch] = s.canvas;
    let mut px = vec![0; cw * ch * 4];
    for row in 0..h {
        let from = ((y + row) * tex.w + x) * 4;
        let to = ((s.offset[1] + row) * cw + s.offset[0]) * 4;
        px[to..to + w * 4].copy_from_slice(&tex.px[from..from + w * 4]);
    }
    Some(Bitmap { w: cw, h: ch, px })
}

/// Scales into a `size` square, averaging every source pixel each target pixel
/// covers, so detailed icons stay crisp instead of shimmering.
fn fit(b: &Bitmap, size: usize) -> ColorImage {
    let k = b.w.max(b.h) as f32 / size as f32;
    let (padx, pady) = ((size as f32 - b.w as f32 / k) / 2.0, (size as f32 - b.h as f32 / k) / 2.0);
    let mut out = Vec::with_capacity(size * size);
    // [start, end) in source pixels for one target pixel
    let span = |t: usize, pad: f32, len: usize| -> (f32, f32) {
        let a = ((t as f32 - pad) * k).clamp(0.0, len as f32);
        (a, ((t as f32 + 1.0 - pad) * k).clamp(0.0, len as f32))
    };
    for ty in 0..size {
        let (y0, y1) = span(ty, pady, b.h);
        for tx in 0..size {
            let (x0, x1) = span(tx, padx, b.w);
            let mut sum = [0f32; 4];
            for sy in y0 as usize..(y1.ceil() as usize).min(b.h) {
                let wy = (y1.min(sy as f32 + 1.0) - y0.max(sy as f32)).max(0.0);
                for sx in x0 as usize..(x1.ceil() as usize).min(b.w) {
                    let wt = wy * (x1.min(sx as f32 + 1.0) - x0.max(sx as f32)).max(0.0);
                    let p = &b.px[(sy * b.w + sx) * 4..][..4];
                    let a = p[3] as f32 * wt;
                    for c in 0..3 {
                        sum[c] += p[c] as f32 * a;
                    }
                    sum[3] += a;
                }
            }
            let alpha = (sum[3] / (k * k)).min(255.0);
            let rgb = |c: usize| if sum[3] > 0.0 { (sum[c] / sum[3]).round() as u8 } else { 0 };
            out.push(Color32::from_rgba_unmultiplied(rgb(0), rgb(1), rgb(2), alpha.round() as u8));
        }
    }
    ColorImage::new([size, size], out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sprite_descriptor() {
        let s = parse_sprite("1\ntexture0@2x.packed.webp\n128 128\n1\n615 0 95 94 16 15 0 frame0\n").unwrap();
        assert_eq!(s, Sprite { canvas: [128, 128], rect: [615, 0, 95, 94], offset: [16, 15] });
        assert!(parse_sprite("1\n\n").is_none());
    }

    #[test]
    fn style_sheet() {
        let src = "Header:\nImportedPackages:\n- \"~res:/x.yaml\"\nStyleSheets:\n-   selectors:\n    - \".equipment_item.tea ? #icon.small\"\n    - \".equipment_item.tea #icon.small\"\n    properties:\n        bg-sprite: \"~res:/Gfx/UI/Normal/tea.txt\"\n";
        let mut m = HashMap::new();
        parse_styles(src, &mut m);
        assert_eq!(m.get("tea").unwrap(), "Gfx/UI/Normal/tea");
        assert_eq!(m.len(), 1);
    }

    /// Every icon the catalog uses should resolve on a real install.
    #[test]
    fn real_icons() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let db = crate::data::load(Path::new(&p)).unwrap();
        let mut icons = Icons::new(Path::new(&p));
        let c = &db.catalog;
        for it in c.devices.values().chain(&c.provisions).chain(&c.consumables) {
            let path = icons.sprites.get(&it.icon).cloned();
            let ok = path.as_ref().is_some_and(|p| icons.files.find(p).is_some());
            println!("{} {} -> {path:?}", if ok { "ok  " } else { "MISS" }, it.icon);
        }
    }
}
