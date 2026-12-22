//! Phones can't read the game's folder, so the desktop app packs the parts this app
//! needs into one zip, and the Android app unpacks it from its own folder.

use std::io::{Seek, Write};
use std::path::{Component, Path, PathBuf};

use crate::replay::MAX;

pub const PACK: &str = "blitzkit-phone.zip";
/// Bump when `WANTED` changes, so old packs get noticed.
const STAMP: &str = "blitzkit-pack.txt";

/// Files and folders under `Data`. No sounds, and no drawn tank models (several
/// hundred MB, only used for the barrel in gun blocking).
const WANTED: [&str; 19] = [
    "version.txt.dvpl",
    "maps.yaml.dvpl",
    "Strings/en.yaml.dvpl",
    "XML/item_defs/vehicles",
    "UI/Screens3/Lobby/Inventory/OptionalDevices/OptionalDevicesItemImage.style.yaml.dvpl",
    "UI/Styles/Lobby/Inventory/InventoryNormalStyles.yaml.dvpl",
    "UI/Styles/Lobby/Inventory/Event/InventoryBigStyles.yaml.dvpl",
    "UI/Styles/Lobby/Inventory/Event/InventoryNormalStyles.yaml.dvpl",
    "UI/Screens3/Lobby/Inventory/Equipment/EquipmentItemImage.style.yaml.dvpl",
    "UI/Screens/Battle/Styles/BattleEquipmentStyles.yaml.dvpl",
    "Gfx/Lobby/tank-supply",
    "Gfx/Lobby/icons",
    "Gfx/Lobby/flags",
    "Gfx/Shared/tank-supply",
    "Gfx/UI/ModulesTechTree",
    "Gfx/UI/InventoryIcons",
    "Gfx/UI/BattleScreenHUD/minimap",
    "3d/Tanks/CollisionMeshes",
    "3d/Tanks/Parameters",
];

fn list(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_file() {
        out.push(at.to_path_buf());
    } else {
        for f in std::fs::read_dir(at).into_iter().flatten().flatten() {
            list(&f.path(), out);
        }
    }
}

/// Writes the pack. `replays` go in as they are. Gives the number of files and bytes.
pub fn pack(install: &Path, replays: &[PathBuf], to: &Path) -> Result<(usize, u64), String> {
    let data = install.join("Data");
    let mut files = vec![];
    for w in WANTED {
        let mut found = vec![];
        list(&data.join(w), &mut found);
        found.sort();
        files.extend(found.into_iter().map(|f| {
            let name = f.strip_prefix(install).unwrap_or(&f).components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            (name, f)
        }));
    }
    for (n, r) in replays.iter().filter(|r| r.is_file()).enumerate() {
        files.push((format!("replays/{n:04}.wotbreplay"), r.clone()));
    }
    let part = to.with_extension("part");
    let result = write(&files, &part).map_err(|e| format!("Couldn't write {}: {e}", part.display()));
    match result {
        Ok(size) => {
            std::fs::rename(&part, to).map_err(|e| e.to_string())?;
            Ok((files.len(), size))
        }
        Err(e) => {
            let _ = std::fs::remove_file(&part);
            Err(e)
        }
    }
}

/// A plain zip without compression: the game's files are compressed already.
fn write(files: &[(String, PathBuf)], to: &Path) -> std::io::Result<u64> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(to)?);
    let mut directory = vec![];
    let mut put = |out: &mut std::io::BufWriter<std::fs::File>, name: &str, body: &[u8]| -> std::io::Result<()> {
        let too_big = || std::io::Error::other("the pack got too big");
        let at = u32::try_from(out.stream_position()?).map_err(|_| too_big())?;
        let size = u32::try_from(body.len()).map_err(|_| too_big())?;
        let mut head = vec![];
        // version, flags (names are UTF-8), method, time, date (1 Jan 1980)
        for v in [20u16, 0x0800, 0, 0, 0x21] {
            head.extend(v.to_le_bytes());
        }
        for v in [crc32fast::hash(body), size, size] {
            head.extend(v.to_le_bytes());
        }
        head.extend((name.len() as u16).to_le_bytes());
        head.extend([0; 2]);
        out.write_all(b"PK\x03\x04")?;
        out.write_all(&head)?;
        out.write_all(name.as_bytes())?;
        out.write_all(body)?;
        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(&head);
        directory.extend([0; 10]);
        directory.extend(at.to_le_bytes());
        directory.extend(name.as_bytes());
        Ok(())
    };
    put(&mut out, STAMP, b"1")?;
    for (name, path) in files {
        put(&mut out, name, &std::fs::read(path)?)?;
    }
    let at = out.stream_position()?;
    let count = u16::try_from(files.len() + 1).map_err(|_| std::io::Error::other("too many files"))?;
    out.write_all(&directory)?;
    out.write_all(b"PK\x05\x06\0\0\0\0")?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&count.to_le_bytes())?;
    out.write_all(&(directory.len() as u32).to_le_bytes())?;
    out.write_all(&u32::try_from(at).map_err(|_| std::io::Error::other("the pack got too big"))?.to_le_bytes())?;
    out.write_all(&[0; 2])?;
    let size = out.stream_position()?;
    out.flush()?;
    Ok(size)
}

/// Unpacks a pack from `dir` into `home/game`, if there's a new one. The pack is
/// deleted afterwards. Gives the game folder once there is one.
pub fn unpack(dir: &Path, home: &Path) -> Result<Option<PathBuf>, String> {
    let game = home.join("game");
    let zip = dir.join(PACK);
    if zip.is_file() {
        let bytes = std::fs::read(&zip).map_err(|e| e.to_string())?;
        let fresh = home.join("game-new");
        let _ = std::fs::remove_dir_all(&fresh);
        let files = crate::replay::zip_files(&bytes).ok_or("The pack is damaged. Copy it to the phone again.")?;
        if !files.iter().any(|f| f.0 == STAMP) {
            return Err("That zip wasn't made by BlitzKit Rust.".into());
        }
        let mut total = 0;
        for (name, body) in files {
            let rel = Path::new(&name);
            // stay inside the folder
            if name.ends_with('/') || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
                continue;
            }
            total += body.len();
            if total > MAX * 10 {
                return Err("The pack is too big.".into());
            }
            let to = fresh.join(rel);
            let put = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::write(&to, body));
            put.map_err(|e| format!("Not enough space on the phone? {e}"))?;
        }
        let _ = std::fs::remove_dir_all(&game);
        std::fs::rename(&fresh, &game).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(&zip);
    }
    Ok(crate::data::looks_like_install(&game).then_some(game))
}

/// Where the desktop app puts the pack.
pub fn target() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or(std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads.join(PACK) } else { home.join(PACK) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_works_like_the_install() {
        let Ok(install) = std::env::var("BLITZ_PATH") else { return };
        let install = Path::new(&install);
        let tmp = std::env::temp_dir().join(format!("bkp-{}", std::process::id()));
        let (dir, home) = (tmp.join("ext"), tmp.join("home"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&home).unwrap();
        assert_eq!(unpack(&dir, &home), Ok(None));
        let (n, size) = pack(install, &[], &dir.join(PACK)).unwrap();
        println!("{n} files, {size} bytes");
        let game = unpack(&dir, &home).unwrap().unwrap();
        assert!(!dir.join(PACK).exists());
        let (a, b) = (crate::data::load(install).unwrap(), crate::data::load(&game).unwrap());
        assert_eq!((a.tanks.len(), a.maps.len(), &a.version), (b.tanks.len(), b.maps.len(), &b.version));
        let armored = b.tanks.iter().filter(|t| crate::armor::load_raw(&game, t).is_ok()).count();
        println!("{armored} armor models");
        assert_eq!(armored, a.tanks.iter().filter(|t| crate::armor::load_raw(install, t).is_ok()).count());
        // still there the next time
        assert_eq!(unpack(&dir, &home), Ok(Some(game)));
        // some other zip
        std::fs::write(dir.join(PACK), b"nope").unwrap();
        assert!(unpack(&dir, &home).is_err());
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
