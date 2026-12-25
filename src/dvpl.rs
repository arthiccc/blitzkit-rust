//! Decoder for Wargaming's `.dvpl` file wrapper.
//!
//! Layout: `[body][footer: 20 bytes]`
//! footer = original_size u32 LE, compressed_size u32 LE, crc32(body) u32 LE,
//!          compression type u32 LE (0 = none, 1 = lz4, 2 = lz4hc), magic "DVPL".

use std::path::Path;

// wargaming took lz4, taped 20 bytes to its butt and called it a file format.
// i respect it. i also undid it in 25 lines.
pub fn decode(bytes: &[u8]) -> Result<Vec<u8>, String> {
    if bytes.len() < 20 {
        return Err("file too small to be dvpl".into());
    }
    let (body, footer) = bytes.split_at(bytes.len() - 20);
    // say the magic word
    if &footer[16..20] != b"DVPL" {
        return Err("missing DVPL magic".into());
    }
    let u32_at = |i: usize| u32::from_le_bytes(footer[i..i + 4].try_into().unwrap());
    let original = u32_at(0) as usize;
    let compressed = u32_at(4) as usize;
    let crc = u32_at(8);
    let kind = u32_at(12);

    if body.len() != compressed {
        return Err(format!("size mismatch: body {} vs footer {}", body.len(), compressed));
    }
    if crc32fast::hash(body) != crc {
        return Err("crc32 mismatch".into());
    }
    match kind {
        0 => Ok(body.to_vec()),
        1 | 2 => lz4_flex::block::decompress(body, original).map_err(|e| format!("lz4: {e}")),
        other => Err(format!("unknown compression type {other}")),
    }
}

/// Reads `path`, decoding it if it ends in `.dvpl`. If only the plain file
/// exists (some installs ship unpacked data), that is read instead.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    let s = path.to_string_lossy();
    if s.ends_with(".dvpl") {
        match std::fs::read(path) {
            Ok(b) => decode(&b).map_err(|e| format!("{}: {e}", path.display())),
            Err(_) => {
                let plain = Path::new(s.trim_end_matches(".dvpl"));
                std::fs::read(plain).map_err(|e| format!("{}: {e}", path.display()))
            }
        }
    } else {
        std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))
    }
}

pub fn read_string(path: &Path) -> Result<String, String> {
    read(path).map(|b| String::from_utf8_lossy(&b).into_owned())
}
