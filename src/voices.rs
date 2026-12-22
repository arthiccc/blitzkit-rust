//! Crew voices: which language each nation's crew speaks, and playing their lines
//! from the game's own sound banks.

use std::collections::HashMap;
use std::io::Cursor;
use std::num::NonZero;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, RichText, Ui, Vec2, vec2};

use crate::data::{Tank, nation_label};
use crate::dvpl;
use crate::filters::picture;
use crate::garage::{GREEN, ORANGE};
use crate::icons::Icons;

/// (name in the files, what happens in battle)
const LINES: [(&str, &[(&str, &str)]); 5] = [
    (
        "Shooting",
        &[
            ("armor_pierced_by_player", "Penetration"),
            ("armor_pierced_crit_by_player", "Penetration and a module hit"),
            ("armor_not_pierced_by_player", "No penetration"),
            ("armor_ricochet_by_player", "Ricochet"),
            ("enemy_fire_started_by_player", "Enemy on fire"),
            ("enemy_killed_by_player", "Enemy destroyed"),
            ("ally_killed_by_player", "Ally destroyed by you"),
        ],
    ),
    ("Battle", &[("start_battle", "Battle starts"), ("fire_started", "You're on fire"), ("fire_stopped", "Fire is out"), ("vehicle_destroyed", "You're destroyed")]),
    (
        "Tracks and gun",
        &[
            ("track_damaged", "Track damaged"),
            ("track_destroyed", "Track destroyed"),
            ("track_cut", "Track cut off"),
            ("track_functional", "Track repaired"),
            ("track_functional_can_move", "Track repaired, can move"),
            ("gun_damaged", "Gun damaged"),
            ("gun_destroyed", "Gun destroyed"),
            ("gun_functional", "Gun repaired"),
            ("turret_rotator_damaged", "Turret ring damaged"),
            ("turret_rotator_destroyed", "Turret ring destroyed"),
            ("turret_rotator_functional", "Turret ring repaired"),
        ],
    ),
    (
        "Other modules",
        &[
            ("ammo_bay_damaged", "Ammo rack damaged"),
            ("engine_damaged", "Engine damaged"),
            ("engine_destroyed", "Engine destroyed"),
            ("engine_functional", "Engine repaired"),
            ("fuel_tank_damaged", "Fuel tank damaged"),
            ("radio_damaged", "Radio damaged"),
            ("surveying_devices_damaged", "Optics damaged"),
            ("surveying_devices_destroyed", "Optics destroyed"),
            ("surveying_devices_functional", "Optics repaired"),
        ],
    ),
    (
        "Crew",
        &[
            ("commander_killed", "Commander injured"),
            ("driver_killed", "Driver injured"),
            ("gunner_killed", "Gunner injured"),
            ("loader_killed", "Loader injured"),
            ("radioman_killed", "Radio operator injured"),
        ],
    ),
];

/// Sound folder -> language. Folders that aren't here show their own name.
const LANGUAGES: [(&str, &str); 21] = [
    ("en", "English"),
    ("en_gb", "British English"),
    ("ru", "Russian"),
    ("de", "German"),
    ("cn", "Chinese"),
    ("fr", "French"),
    ("ja", "Japanese"),
    ("it", "Italian"),
    ("pl", "Polish"),
    ("fi", "Finnish"),
    ("cs", "Czech"),
    ("sv", "Swedish"),
    ("gup", "Girls und Panzer"),
    ("arb", "Arabic"),
    ("es", "Spanish"),
    ("ko", "Korean"),
    ("pbr", "Brazilian Portuguese"),
    ("th", "Thai"),
    ("tr", "Turkish"),
    ("uk", "Ukrainian"),
    ("vi", "Vietnamese"),
];

fn language(folder: &str) -> String {
    match LANGUAGES.iter().find(|l| l.0 == folder) {
        Some(l) => l.1.into(),
        None => format!("Event crew ({folder})"),
    }
}

/// Who speaks what, from `crew_voices.yaml`.
#[derive(Default)]
struct Speakers {
    /// nation, "european/poland" style subnation or "nation:tank" -> folder
    map: Vec<(String, String)>,
}

impl Speakers {
    fn parse(src: &str) -> Self {
        let (mut map, mut section) = (vec![], "");
        for line in src.lines() {
            let Some((k, v)) = line.trim().rsplit_once(':') else { continue };
            let (k, v) = (k.trim().trim_matches('"'), v.trim().trim_matches('"'));
            if v.is_empty() {
                section = match k {
                    "nations" => "",
                    "subnations" => "sub/",
                    _ => "tank/",
                };
            } else {
                map.push((format!("{section}{k}"), v.to_string()));
            }
        }
        Speakers { map }
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.map.iter().find(|m| m.0 == key).map(|m| m.1.as_str())
    }

    fn of(&self, t: &Tank) -> &str {
        self.get(&format!("tank/{}:{}", t.nation, t.key))
            .or_else(|| t.subnation.as_ref().and_then(|s| self.get(&format!("sub/{s}"))))
            .or_else(|| self.get(&t.nation))
            .unwrap_or("en")
    }

    /// The nations and countries that use a folder.
    fn who(&self, folder: &str) -> Vec<&str> {
        self.map.iter().filter(|m| m.1 == folder && !m.0.starts_with("tank/")).map(|m| m.0.trim_start_matches("sub/")).collect()
    }
}

/// One language's sound bank: the clips inside, by id.
struct Bank {
    bytes: Vec<u8>,
    clips: HashMap<u32, (usize, usize)>,
}

impl Bank {
    fn open(path: &Path) -> Result<Self, String> {
        let bytes = dvpl::read(path)?;
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize);
        let (mut index, mut data, mut at) = (None, None, 0);
        while let (Some(tag), Some(len)) = (bytes.get(at..at + 4), word(at + 4)) {
            match tag {
                b"DIDX" => index = Some((at + 8, len)),
                b"DATA" => data = Some(at + 8),
                _ => {}
            }
            at += 8 + len;
        }
        let ((start, len), data) = index.zip(data).ok_or("no sounds in the bank")?;
        let mut clips = HashMap::new();
        for at in (start..start + len).step_by(12) {
            let (id, from, size) = word(at).zip(word(at + 4)).zip(word(at + 8)).map(|((a, b), c)| (a, b, c)).ok_or("broken sound index")?;
            clips.insert(id as u32, (data + from, size));
        }
        Ok(Bank { bytes, clips })
    }

    /// (samples, sample rate) of a mono clip.
    fn decode(&self, id: u32) -> Result<(Vec<f32>, u32), String> {
        let (at, size) = *self.clips.get(&id).ok_or("the clip isn't in the bank")?;
        let clip = self.bytes.get(at..at + size).ok_or("broken sound index")?;
        let books = ww2ogg::CodebookLibrary::aotuv_codebooks().map_err(|e| e.to_string())?;
        let mut ogg = vec![];
        ww2ogg::WwiseRiffVorbis::new(Cursor::new(clip), books).and_then(|mut c| c.generate_ogg(&mut ogg)).map_err(|e| e.to_string())?;
        let mut reader = lewton::inside_ogg::OggStreamReader::new(Cursor::new(ogg)).map_err(|e| e.to_string())?;
        let mut out = vec![];
        while let Some(packet) = reader.read_dec_packet_itl().map_err(|e| e.to_string())? {
            out.extend(packet.iter().map(|s| *s as f32 / 32768.0));
        }
        Ok((out, reader.ident_hdr.audio_sample_rate))
    }
}

struct Output {
    /// closing this stops the sound
    _device: rodio::MixerDeviceSink,
    player: rodio::Player,
}

#[derive(Default)]
pub struct Voices {
    root: PathBuf,
    speakers: Speakers,
    /// folders that are really installed
    folders: Vec<String>,
    /// (folder, line) -> clip ids
    takes: HashMap<(String, String), Vec<u32>>,
    banks: HashMap<String, Result<Bank, String>>,
    output: Option<Output>,
    folder: String,
    /// the tank the open language was picked for
    shown_for: Option<String>,
    /// what's playing, for the highlight
    now: Option<(String, String, usize)>,
    volume: f32,
    error: Option<String>,
    turn: usize,
}

impl Voices {
    pub fn load(install: &Path) -> Self {
        let root = install.join("Data").join("WwiseSound");
        let mut v = Voices { root: root.clone(), volume: 0.7, ..Default::default() };
        v.speakers = dvpl::read_string(&install.join("Data").join("crew_voices.yaml.dvpl")).map(|s| Speakers::parse(&s)).unwrap_or_default();
        v.folders = std::fs::read_dir(&root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().join("voiceover_crew.bnk.dvpl").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        // nations first, then the rest
        v.folders.sort_by_key(|f| {
            let place = v.speakers.map.iter().position(|m| &m.1 == f && !m.0.starts_with("tank/"));
            (place.is_none(), place, LANGUAGES.iter().position(|l| l.0 == f).unwrap_or(99), f.clone())
        });
        match dvpl::read_string(&root.join("SoundbanksInfo.json.dvpl")).map(|s| takes(&s)) {
            Ok(t) => v.takes = t,
            Err(e) => v.error = Some(e),
        }
        v
    }

    pub fn for_install(&self, install: &Path) -> bool {
        self.root.starts_with(install) && !self.root.as_os_str().is_empty()
    }

    fn play(&mut self, folder: &str, line: &str, take: usize) {
        self.error = self.try_play(folder, line, take).err();
    }

    fn try_play(&mut self, folder: &str, line: &str, take: usize) -> Result<(), String> {
        let id = *self.takes.get(&(folder.into(), line.into())).and_then(|t| t.get(take)).ok_or("no such clip")?;
        let path = self.root.join(folder).join("voiceover_crew.bnk.dvpl");
        let bank = self.banks.entry(folder.into()).or_insert_with(|| Bank::open(&path));
        let (samples, rate) = bank.as_ref().map_err(|e| e.clone())?.decode(id)?;
        if self.output.is_none() {
            let mut device = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| format!("Couldn't open your speakers: {e}"))?;
            device.log_on_drop(false);
            let player = rodio::Player::connect_new(device.mixer());
            self.output = Some(Output { _device: device, player });
        }
        let out = self.output.as_ref().unwrap();
        // a new line cuts off the last one
        out.player.stop();
        out.player.set_volume(self.volume);
        let rate = NonZero::new(rate).ok_or("broken clip")?;
        out.player.append(rodio::buffer::SamplesBuffer::new(NonZero::<u16>::MIN, rate, samples));
        out.player.play();
        self.now = Some((folder.into(), line.into(), take));
        Ok(())
    }

    fn playing(&self) -> bool {
        self.output.as_ref().is_some_and(|o| !o.player.empty())
    }

    fn stop(&mut self) {
        if let Some(o) = &self.output {
            o.player.stop();
        }
    }

    /// A small button that plays the tank's crew, a different line each time.
    pub fn button(&mut self, ui: &mut Ui, t: &Tank) {
        let folder = self.speakers.of(t).to_string();
        if !self.folders.contains(&folder) {
            return;
        }
        let r = ui.button("▶ Crew").on_hover_text(format!("{} crew. All lines are in the Crew voices tab.", language(&folder)));
        if r.clicked() {
            const SAMPLE: [&str; 5] = ["start_battle", "armor_pierced_by_player", "enemy_killed_by_player", "armor_ricochet_by_player", "armor_not_pierced_by_player"];
            let line = SAMPLE[self.turn % SAMPLE.len()];
            let n = self.takes.get(&(folder.clone(), line.into())).map_or(1, |t| t.len().max(1));
            self.play(&folder, line, self.turn / SAMPLE.len() % n);
            self.turn += 1;
        }
        if let Some(e) = &self.error {
            ui.colored_label(Color32::LIGHT_RED, "!").on_hover_text(e);
        }
    }

    pub fn show(&mut self, ui: &mut Ui, icons: &mut Icons, tank: Option<&Tank>) {
        if self.folders.is_empty() {
            ui.label("No crew voices in this game folder. The game downloads them when you turn on National crew voice in its settings.");
            return;
        }
        // follow the open tank, until another language is picked by hand
        let key = tank.map(|t| t.key.clone());
        if self.shown_for != key || self.folder.is_empty() {
            let own = tank.map(|t| self.speakers.of(t).to_string()).filter(|f| self.folders.contains(f));
            self.folder = own.unwrap_or_else(|| self.folders[0].clone());
            self.shown_for = key;
        }
        ui.horizontal(|ui| {
            if let Some(t) = tank {
                ui.label(format!("{}'s crew speaks", t.name));
                ui.label(RichText::new(language(self.speakers.of(t))).color(ORANGE));
                ui.add_space(12.0);
            }
            let r = ui.add(egui::Slider::new(&mut self.volume, 0.0..=1.0).show_value(false).text("Volume"));
            if let Some(o) = self.output.as_ref().filter(|_| r.changed()) {
                o.player.set_volume(self.volume);
            }
            if ui.add_enabled(self.playing(), egui::Button::new("Stop")).clicked() {
                self.stop();
            }
            if let Some(e) = &self.error {
                ui.colored_label(Color32::LIGHT_RED, e);
            }
        });
        ui.add_space(4.0);

        let mut play = None;
        egui::Panel::left("languages").resizable(false).exact_size(250.0).show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let mut nations = true;
                ui.weak("Nations");
                for f in &self.folders {
                    let who = self.speakers.who(f);
                    if nations && who.is_empty() {
                        nations = false;
                        ui.add_space(6.0);
                        ui.weak("Other voices in the game");
                    }
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(26.0, 22.0), egui::Sense::hover());
                        if let Some(n) = who.iter().find(|n| NATIONS.contains(n)) {
                            picture(ui, icons, &format!("Gfx/Lobby/flags/flag_filter_{n}"), r, 22.0, Color32::WHITE, n);
                        }
                        let names: Vec<String> = who.iter().map(|w| if NATIONS.contains(w) { nation_label(w) } else { capital(w) }).collect();
                        let text = if names.is_empty() { language(f) } else { format!("{}  ({})", language(f), names.join(", ")) };
                        if ui.selectable_label(&self.folder == f, text).clicked() {
                            self.folder = f.clone();
                        }
                    });
                }
            });
        });
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let playing = self.playing();
            let wide = ui.available_width() >= 1000.0;
            let mut groups: Vec<Vec<usize>> = if wide { vec![vec![0, 1, 4], vec![2, 3]] } else { vec![vec![0, 1, 2, 3, 4]] };
            ui.horizontal_top(|ui| {
                for side in groups.drain(..) {
                    ui.vertical(|ui| {
                        ui.set_width(if wide { 540.0 } else { ui.available_width() });
                        for g in side {
                            let (title, lines) = LINES[g];
                            ui.add_space(6.0);
                            ui.label(RichText::new(title).color(ORANGE));
                            egui::Grid::new(title).num_columns(2).striped(true).min_col_width(210.0).spacing([10.0, 4.0]).show(ui, |ui| {
                                for (line, name) in lines {
                                    ui.label(*name);
                                    let n = self.takes.get(&(self.folder.clone(), line.to_string())).map_or(0, Vec::len);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 3.0;
                                        for k in 0..n {
                                            let on = playing && self.now.as_ref().is_some_and(|w| w.0 == self.folder && w.1 == *line && w.2 == k);
                                            let mut b = egui::Button::new(RichText::new(format!("{}", k + 1)).size(12.5)).min_size(Vec2::splat(23.0));
                                            if on {
                                                b = b.stroke(egui::Stroke::new(1.5, GREEN));
                                            }
                                            if ui.add(b).clicked() {
                                                play = Some((*line, k));
                                            }
                                        }
                                        if n == 0 {
                                            ui.weak("-");
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                        }
                    });
                }
            });
        });
        if let Some((line, k)) = play {
            let f = self.folder.clone();
            self.play(&f, line, k);
        }
        if self.playing() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}

const NATIONS: [&str; 9] = ["usa", "germany", "ussr", "uk", "japan", "china", "france", "european", "other"];

fn capital(s: &str) -> String {
    s.chars().enumerate().map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c }).collect()
}

/// Reads which clips belong to which line out of the game's sound index.
fn takes(index: &str) -> HashMap<(String, String), Vec<u32>> {
    let mut out = HashMap::new();
    let json: serde_json::Value = serde_json::from_str(index).unwrap_or_default();
    let list = |v: &serde_json::Value, k: &str| v[k].as_array().cloned().unwrap_or_default();
    for bank in list(&json["SoundBanksInfo"], "SoundBanks") {
        let path = bank["Path"].as_str().unwrap_or("");
        let Some((folder, _)) = path.split_once(['\\', '/']).filter(|p| p.1 == "voiceover_crew.bnk") else { continue };
        for event in list(&bank, "IncludedEvents") {
            let Some(line) = event["Name"].as_str().and_then(|n| n.split_once("_VO_")).map(|n| n.1) else { continue };
            // the clips under "SFX" are only radio noise
            let mut clips: Vec<(String, u32)> = list(&event, "IncludedMemoryFiles")
                .iter()
                .filter(|f| f["Language"] != "SFX")
                .filter_map(|f| Some((f["ShortName"].as_str()?.to_string(), f["Id"].as_str()?.parse().ok()?)))
                .collect();
            clips.sort();
            out.insert((folder.to_string(), line.to_string()), clips.into_iter().map(|c| c.1).collect());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speakers() {
        let s = Speakers::parse("nations:\n    usa: \"en\"\n    european: \"en\"\nsubnations:\n    poland: \"pl\"\ntanks:\n    \"japan:PzVI_GuP\": \"gup\"");
        assert_eq!(s.get("usa"), Some("en"));
        assert_eq!(s.get("sub/poland"), Some("pl"));
        assert_eq!(s.get("tank/japan:PzVI_GuP"), Some("gup"));
        assert_eq!(s.who("en"), ["usa", "european"]);
    }

    #[test]
    fn every_line_decodes() {
        let Ok(p) = std::env::var("BLITZ_PATH") else { return };
        let v = Voices::load(Path::new(&p));
        let all: Vec<&str> = LINES.iter().flat_map(|g| g.1).map(|l| l.0).collect();
        for f in &v.folders {
            let bank = Bank::open(&v.root.join(f).join("voiceover_crew.bnk.dvpl")).unwrap();
            let mine: Vec<_> = v.takes.iter().filter(|t| &t.0.0 == f).collect();
            assert_eq!(mine.len(), all.len(), "{f}");
            let (mut clips, mut seconds) = (0, 0.0);
            for ((_, line), ids) in mine {
                assert!(all.contains(&line.as_str()) && !ids.is_empty(), "{f} {line}");
                for id in ids {
                    let (s, rate) = bank.decode(*id).unwrap();
                    assert!(s.iter().any(|x| x.abs() > 0.05), "{f} {line} is silent");
                    clips += 1;
                    seconds += s.len() as f32 / rate as f32;
                }
            }
            println!("{f} ({}) {:?}: {clips} clips, {seconds:.0} s", language(f), v.speakers.who(f));
        }
        let db = crate::data::load(Path::new(&p)).unwrap();
        for (key, want) in [("Pl15_60TP", "pl"), ("S16_Kranvagn", "sv"), ("IS-7", "ru"), ("It08_Progetto_M40_mod65", "it"), ("GB91_Super_Conqueror", "en_gb")] {
            if let Some(t) = db.tanks.iter().find(|t| t.key == key) {
                assert_eq!(v.speakers.of(t), want, "{key}");
            }
        }
    }
}
