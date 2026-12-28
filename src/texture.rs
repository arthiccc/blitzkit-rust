//! Tank textures: `.dds` (DXT1/3/5) and the few `.pvr` ones, with their smaller copies.

use std::path::Path;

use crate::dvpl;

pub struct Level {
    pub w: usize,
    pub h: usize,
    pub px: Vec<[u8; 4]>,
}

/// The same picture at full size, half, quarter and so on. Never empty.
pub struct Texture {
    pub levels: Vec<Level>,
}

const MAX_SIDE: usize = 8192;

/// `path` ends in `.tex`, the name the game's models use.
pub fn load(path: &Path) -> Result<Texture, String> {
    let name = |ext: &str| {
        let s = path.to_string_lossy();
        std::path::PathBuf::from(format!("{}.dx11.{ext}.dvpl", s.strip_suffix(".tex").unwrap_or(&s)))
    };
    if name("dds").is_file() {
        return dds(&dvpl::read(&name("dds"))?);
    }
    pvr(&dvpl::read(&name("pvr"))?)
}

fn u32_at(b: &[u8], i: usize) -> Result<u32, String> {
    Ok(u32::from_le_bytes(b.get(i..i + 4).ok_or("texture too short")?.try_into().unwrap()))
}

fn sizes(w: usize, h: usize, count: usize) -> Result<Vec<(usize, usize)>, String> {
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE {
        return Err(format!("odd texture size {w}x{h}"));
    }
    Ok((0..count.clamp(1, 14)).map(|k| ((w >> k).max(1), (h >> k).max(1))).collect())
}

/// Just the smallest copy of a picture that is at least `side` big.
pub fn small(path: &Path, side: usize) -> Result<Level, String> {
    let file = std::path::PathBuf::from(format!("{}.dx11.dds.dvpl", path.to_string_lossy()));
    let mut t = if file.is_file() { dds_up_to(&dvpl::read(&file)?, side)? } else { load(path)? };
    let k = t.levels.iter().rposition(|l| l.w.min(l.h) >= side).unwrap_or(0);
    Ok(t.levels.swap_remove(k))
}

pub fn dds(b: &[u8]) -> Result<Texture, String> {
    dds_up_to(b, usize::MAX)
}

/// Leaves out copies that have a smaller one still at least `side` big.
fn dds_up_to(b: &[u8], side: usize) -> Result<Texture, String> {
    if b.get(..4) != Some(b"DDS ") {
        return Err("not a DDS texture".into());
    }
    let (h, w, count) = (u32_at(b, 12)? as usize, u32_at(b, 16)? as usize, u32_at(b, 28)? as usize);
    let mut at = 128;
    let kind = match b.get(84..88).ok_or("texture too short")? {
        b"DXT1" => 1,
        b"DXT3" => 3,
        b"DXT5" => 5,
        b"DX10" => {
            at += 20;
            match u32_at(b, 128)? {
                70..=72 => 1,
                73..=75 => 3,
                76..=78 => 5,
                k => return Err(format!("unknown DXGI texture format {k}")),
            }
        }
        k => return Err(format!("unknown texture format {}", String::from_utf8_lossy(k))),
    };
    let block = if kind == 1 { 8 } else { 16 };
    let mut levels = vec![];
    for (w, h) in sizes(w, h, count)? {
        let size = w.div_ceil(4) * h.div_ceil(4) * block;
        // a short file just has fewer small copies
        let Some(body) = b.get(at..at + size) else { break };
        at += size;
        let block = if kind == 1 { 8 } else { 16 };
        let next = (w / 2).max(1).div_ceil(4) * (h / 2).max(1).div_ceil(4) * block;
        if w.min(h) / 2 >= side && b.len() >= at + next && count > 1 {
            continue;
        }
        levels.push(Level { w, h, px: blocks(body, w, h, kind) });
    }
    if levels.is_empty() { Err("texture too short".into()) } else { Ok(Texture { levels }) }
}

fn blocks(b: &[u8], w: usize, h: usize, kind: u8) -> Vec<[u8; 4]> {
    let block = if kind == 1 { 8 } else { 16 };
    let across = w.div_ceil(4);
    let mut out = vec![[0; 4]; w * h];
    let work = |first: usize, rows: &mut [[u8; 4]]| {
        for (by, strip) in rows.chunks_mut(w * 4).enumerate() {
            for bx in 0..across {
                let at = ((first + by) * across + bx) * block;
                let px = decode_block(&b[at..at + block], kind);
                for y in 0..strip.len() / w {
                    let x1 = (bx * 4 + 4).min(w);
                    strip[y * w + bx * 4..y * w + x1].copy_from_slice(&px[y * 4..y * 4 + x1 - bx * 4]);
                }
            }
        }
    };
    let threads = if w * h < 1 << 18 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(8) };
    let per = h.div_ceil(4).div_ceil(threads);
    std::thread::scope(|s| {
        for (k, rows) in out.chunks_mut(per * 4 * w).enumerate() {
            let work = &work;
            s.spawn(move || work(k * per, rows));
        }
    });
    out
}

/// One 4x4 block. `kind` is the number in DXT1, DXT3 or DXT5.
fn decode_block(b: &[u8], kind: u8) -> [[u8; 4]; 16] {
    let c = &b[b.len() - 8..];
    let (c0, c1) = (u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]]));
    let rgb = |c: u16| {
        let (r, g, b) = ((c >> 11) as u32, (c >> 5 & 63) as u32, (c & 31) as u32);
        [(r * 255 + 15) / 31, (g * 255 + 31) / 63, (b * 255 + 15) / 31]
    };
    let (a, z) = (rgb(c0), rgb(c1));
    let mix = |p: u32, q: u32| {
        let k = |i: usize| ((a[i] * p + z[i] * q + (p + q) / 2) / (p + q)) as u8;
        [k(0), k(1), k(2), 255]
    };
    let see_through = kind == 1 && c0 <= c1;
    let colors = [mix(1, 0), mix(0, 1), if see_through { mix(1, 1) } else { mix(2, 1) }, if see_through { [0; 4] } else { mix(1, 2) }];
    let keys = u32::from_le_bytes(c[4..8].try_into().unwrap());
    let mut out: [[u8; 4]; 16] = std::array::from_fn(|i| colors[(keys >> (i * 2) & 3) as usize]);
    if kind == 3 {
        let bits = u64::from_le_bytes(b[..8].try_into().unwrap());
        for (i, p) in out.iter_mut().enumerate() {
            p[3] = (bits >> (i * 4) & 15) as u8 * 17;
        }
    } else if kind == 5 {
        let (a0, a1) = (b[0] as u32, b[1] as u32);
        let alpha: [u8; 8] = std::array::from_fn(|i| {
            let i = i as u32;
            (match i {
                0 => a0,
                1 => a1,
                _ if a0 > a1 => ((8 - i) * a0 + (i - 1) * a1 + 3) / 7,
                6 => 0,
                7 => 255,
                _ => ((6 - i) * a0 + (i - 1) * a1 + 2) / 5,
            }) as u8
        });
        let bits = u64::from_le_bytes(b[..8].try_into().unwrap()) >> 16;
        for (i, p) in out.iter_mut().enumerate() {
            p[3] = alpha[(bits >> (i * 3) & 7) as usize];
        }
    }
    out
}

pub fn pvr(b: &[u8]) -> Result<Texture, String> {
    if b.get(..4) != Some(b"PVR\x03") {
        return Err("not a PVR texture".into());
    }
    let (order, bits) = (u32_at(b, 8)?, u32_at(b, 12)?);
    let (h, w, count) = (u32_at(b, 24)? as usize, u32_at(b, 28)? as usize, u32_at(b, 44)? as usize);
    let mut at = 52 + u32_at(b, 48)? as usize;
    let (order, bits) = (order.to_le_bytes(), bits.to_le_bytes());
    let bytes = match (&order, bits) {
        (b"rgba", [8, 8, 8, 8]) => 4,
        (b"rgba", [4, 4, 4, 4]) | (b"rgb\0", [5, 6, 5, 0]) => 2,
        // one channel, what the older paint masks are
        (b"l\0\0\0" | b"a\0\0\0", [8, 0, 0, 0]) => 1,
        _ => return Err(format!("unknown PVR format {order:?} {bits:?}")),
    };
    let mut levels = vec![];
    for (w, h) in sizes(w, h, count)? {
        let Some(body) = b.get(at..at + w * h * bytes) else { break };
        let px = body
            .chunks_exact(bytes)
            .map(|c| {
                if bytes == 1 {
                    return [c[0]; 4];
                }
                if bytes == 4 {
                    return [c[0], c[1], c[2], c[3]];
                }
                let v = u16::from_le_bytes([c[0], c[1]]);
                if bits[3] == 4 {
                    return [12, 8, 4, 0].map(|s| (v >> s & 15) as u8 * 17);
                }
                let k = |v: u16, max: u32| (v as u32 * 255 / max) as u8;
                [k(v >> 11, 31), k(v >> 5 & 63, 63), k(v & 31, 31), 255]
            })
            .collect();
        levels.push(Level { w, h, px });
        at += w * h * bytes;
    }
    if levels.is_empty() { Err("texture too short".into()) } else { Ok(Texture { levels }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_decode() {
        // red and blue ends, one pixel each of the four mixes
        let c = [0x00, 0xf8, 0x1f, 0x00, 0b11_10_01_00, 0, 0, 0];
        let p = decode_block(&c, 1);
        assert_eq!(p[..4], [[255, 0, 0, 255], [0, 0, 255, 255], [170, 0, 85, 255], [85, 0, 170, 255]]);
        // the other way round, DXT1's fourth color is see-through
        let c = [0x1f, 0x00, 0x00, 0xf8, 0b11_10_01_00, 0, 0, 0];
        assert_eq!(decode_block(&c, 1)[3], [0; 4]);
        // DXT5 alpha: 255 and 0, keys 0, 1, 2
        let mut b = vec![255, 0, 0b10_001_000, 0, 0, 0, 0, 0];
        b.extend(c);
        let p = decode_block(&b, 5);
        assert_eq!([p[0][3], p[1][3], p[2][3]], [255, 0, 219]);
    }

    #[test]
    fn one_channel_masks() {
        for order in [b'l', b'a'] {
            let mut b = vec![0; 52];
            b[..4].copy_from_slice(b"PVR\x03");
            (b[8], b[12]) = (order, 8);
            (b[24], b[28], b[44]) = (1, 2, 1);
            b.extend([0, 200]);
            assert_eq!(pvr(&b).unwrap().levels[0].px, [[0; 4], [200; 4]]);
        }
    }

    #[test]
    fn broken_files_dont_crash() {
        assert!(dds(b"DDS ").is_err());
        assert!(pvr(b"PVR\x03").is_err());
        let mut b = vec![0; 128];
        b[..4].copy_from_slice(b"DDS ");
        b[12..16].copy_from_slice(&u32::MAX.to_le_bytes());
        b[16..20].copy_from_slice(&u32::MAX.to_le_bytes());
        b[84..88].copy_from_slice(b"DXT5");
        assert!(dds(&b).is_err());
    }
}
