//! Finds the World of Tanks Blitz install folder.

use std::path::PathBuf;

use crate::data::looks_like_install;

const GAME_DIR: &str = "World of Tanks Blitz";

// looks for the game in every steam library you own.
// it has seen your other games. it saw the hours. it says nothing.
pub fn find_install() -> Option<PathBuf> {
    candidates().into_iter().find(|p| looks_like_install(p))
}

fn candidates() -> Vec<PathBuf> {
    let mut out = vec![];

    // Steam libraries listed in libraryfolders.vdf
    let steam_roots = [
        r"C:\Program Files (x86)\Steam",
        r"C:\Program Files\Steam",
    ];
    for root in steam_roots {
        let vdf = PathBuf::from(root).join("steamapps").join("libraryfolders.vdf");
        if let Ok(src) = std::fs::read_to_string(&vdf) {
            for lib in library_paths(&src) {
                out.push(lib.join("steamapps").join("common").join(GAME_DIR));
            }
        }
        out.push(PathBuf::from(root).join("steamapps").join("common").join(GAME_DIR));
    }

    // common hand-made library spots on every drive letter
    for letter in b'C'..=b'Z' {
        let drive = format!("{}:\\", letter as char);
        for rel in [
            r"SteamLibrary\steamapps\common",
            r"Steam\steamapps\common",
            r"Games",
            r"Wargaming.net\Games",
        ] {
            out.push(PathBuf::from(&drive).join(rel).join(GAME_DIR));
        }
    }
    out
}

/// Pulls every `"path"  "D:\\SteamLibrary"` value out of libraryfolders.vdf.
fn library_paths(vdf: &str) -> Vec<PathBuf> {
    vdf.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split('"').collect();
            // ["\t\t", "path", "\t\t", "D:\\\\SteamLibrary", ""]
            if parts.len() >= 4 && parts[1] == "path" {
                Some(PathBuf::from(parts[3].replace("\\\\", "\\")))
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vdf() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(library_paths(vdf), vec![PathBuf::from("D:\\SteamLibrary")]);
    }
}
