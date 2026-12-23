//! Reader for DAVA engine scene files (`.sc2`) and their geometry (`.scg`).
//!
//! Rust port of BlitzKit's reader (packages/core/src/streams: scpg.ts, sc2.ts,
//! scg.ts), AGPL-3.0. Only what the armor viewer needs is kept.

use std::collections::HashMap;

#[derive(Clone, Debug)]
pub enum Value {
    None,
    Bool(bool),
    Int(i64),
    UInt(u64),
    Float(f64),
    Str(String),
    Bytes(Vec<u8>),
    Floats(Vec<f32>),
    Array(Vec<Value>),
    Map(HashMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Map(m) => m.get(key),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Value::UInt(v) => Some(*v),
            Value::Int(v) => Some(*v as u64),
            Value::Float(v) => Some(*v as u64),
            Value::Bytes(b) if b.len() >= 8 => Some(u64::from_le_bytes(b[..8].try_into().ok()?)),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(v) => Some(*v),
            Value::UInt(v) => Some(*v as i64),
            Value::Float(v) => Some(*v as i64),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
    }
    pub fn as_floats(&self) -> Option<&[f32]> {
        match self {
            Value::Floats(f) => Some(f),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Value::Bytes(b) => Some(b),
            _ => None,
        }
    }
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(a) => Some(a),
            _ => None,
        }
    }
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

type R<T> = Result<T, String>;

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Reader { b, i: 0 }
    }
    fn take(&mut self, n: usize) -> R<&'a [u8]> {
        if self.i + n > self.b.len() {
            return Err(format!("unexpected end of file at byte {}", self.i));
        }
        let s = &self.b[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }
    fn skip(&mut self, n: usize) -> R<()> {
        self.take(n).map(|_| ())
    }
    fn u8(&mut self) -> R<u8> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> R<u16> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn f32(&mut self) -> R<f32> {
        Ok(f32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn f64(&mut self) -> R<f64> {
        Ok(f64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn ascii(&mut self, n: usize) -> R<String> {
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn floats(&mut self, n: usize) -> R<Vec<f32>> {
        (0..n).map(|_| self.f32()).collect()
    }

    /// One typed value. `strings` is the active string table, if any.
    fn value(&mut self, ty: Option<u8>, strings: Option<&HashMap<u32, String>>) -> R<Value> {
        let ty = match ty {
            Some(t) => t,
            None => self.u8()?,
        };
        Ok(match ty {
            0 => Value::None,
            1 => Value::Bool(self.u8()? == 1),
            2 => Value::Int(self.u32()? as i32 as i64),
            3 => Value::Float(self.f32()? as f64),
            4 | 20 => match strings {
                Some(t) => {
                    let id = self.u32()?;
                    Value::Str(t.get(&id).cloned().unwrap_or_default())
                }
                None => {
                    let n = self.u32()? as usize;
                    Value::Str(self.ascii(n)?)
                }
            },
            6 => {
                let n = self.u32()? as usize;
                Value::Bytes(self.take(n)?.to_vec())
            }
            7 => Value::UInt(self.u32()? as u64),
            8 => {
                self.skip(4)?; // byte length of the nested archive
                self.archive(strings)?
            }
            9 => Value::Int(self.u64()? as i64),
            10 => Value::UInt(self.u64()?),
            11 => Value::Floats(self.floats(2)?),
            12 => Value::Floats(self.floats(3)?),
            13 | 17 => Value::Floats(self.floats(4)?),
            14 => Value::Floats(self.floats(4)?),
            15 => Value::Floats(self.floats(9)?),
            16 => Value::Floats(self.floats(16)?),
            18 => {
                let t = strings.ok_or("FASTNAME without a string table")?;
                let id = self.u32()?;
                Value::Str(t.get(&id).cloned().unwrap_or_default())
            }
            19 => Value::Floats(self.floats(6)?),
            21 => Value::Float(self.f64()?),
            22 => Value::Int(self.u8()? as i8 as i64),
            23 => Value::UInt(self.u8()? as u64),
            24 => Value::Int(self.u16()? as i16 as i64),
            25 => Value::UInt(self.u16()? as u64),
            27 => {
                let n = self.u32()? as usize;
                let mut v = Vec::with_capacity(n.min(1 << 16));
                for _ in 0..n {
                    v.push(self.value(None, strings)?);
                }
                Value::Array(v)
            }
            29 => Value::Floats(self.floats(10)?),
            other => return Err(format!("unknown archive value type {other} at byte {}", self.i - 1)),
        })
    }

    /// A KeyedArchive ("KA" + version).
    fn archive(&mut self, outer: Option<&HashMap<u32, String>>) -> R<Value> {
        self.skip(2)?; // "KA"
        let version = self.u16()?;
        let mut pairs = HashMap::new();
        match version {
            0x0001 => {
                let count = self.u32()?;
                for _ in 0..count {
                    let key = match self.value(None, outer)? {
                        Value::Str(s) => s,
                        other => format!("{other:?}"),
                    };
                    let v = self.value(None, outer)?;
                    pairs.insert(key, v);
                }
            }
            0x0002 => {
                let count = self.u32()? as usize;
                let mut list = Vec::with_capacity(count);
                for _ in 0..count {
                    let n = self.u16()? as usize;
                    list.push(self.ascii(n)?);
                }
                let mut table = HashMap::new();
                for s in list {
                    table.insert(self.u32()?, s);
                }
                let nodes = self.u32()?;
                for _ in 0..nodes {
                    let key = table.get(&self.u32()?).cloned().unwrap_or_default();
                    let v = self.value(None, Some(&table))?;
                    pairs.insert(key, v);
                }
            }
            0x0102 => {
                let t = outer.ok_or("archive v0x0102 without a string table")?;
                let count = self.u32()?;
                for _ in 0..count {
                    let key = t.get(&self.u32()?).cloned().unwrap_or_default();
                    let ty = self.u8()?;
                    let v = if ty == 4 {
                        Value::Str(t.get(&self.u32()?).cloned().unwrap_or_default())
                    } else {
                        self.value(Some(ty), outer)?
                    };
                    pairs.insert(key, v);
                }
            }
            0xff02 => {}
            v => return Err(format!("unknown archive version {v:#06x}")),
        }
        Ok(Value::Map(pairs))
    }
}

/// Parses an `.sc2` scene and returns its root archive (with `#hierarchy`).
pub fn read_sc2(bytes: &[u8]) -> R<Value> {
    let mut r = Reader::new(bytes);
    r.skip(4)?; // "SFV2"
    r.u32()?; // version
    r.u32()?; // node count
    r.archive(None)?; // version tags
    let size = r.u32()? as usize;
    r.u32()?; // file type
    r.skip(size.saturating_sub(4))?;
    r.archive(None)
}

pub struct PolygonGroup {
    /// xyz per vertex, in SC2 space (Z up)
    pub positions: Vec<[f32; 3]>,
    /// armor id per vertex (the HARD_JOINTINDEX attribute), if present
    pub joint: Option<Vec<i32>>,
    /// only when the file has them
    pub normals: Vec<[f32; 3]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// floats per vertex attribute, indexed by attribute number
const ATTR_SIZES: [usize; 20] = [3, 3, 1, 2, 2, 2, 2, 3, 3, 1, 4, 3, 1, 2, 4, 4, 3, 3, 3, 3];
const ATTR_VERTEX: usize = 0;
const ATTR_NORMAL: usize = 1;
const ATTR_TEXCOORD: usize = 3;
const ATTR_HARD_JOINT: usize = 9;

/// Parses an `.scg` geometry file: polygon group id -> geometry.
pub fn read_scg(bytes: &[u8]) -> R<HashMap<u64, PolygonGroup>> {
    let mut r = Reader::new(bytes);
    r.skip(4)?; // "SCPG"
    r.u32()?; // version
    let count = r.u32()?;
    r.u32()?; // second count
    let mut out = HashMap::new();
    for _ in 0..count {
        let ka = r.archive(None)?;
        let id = ka.get("#id").and_then(Value::as_u64).ok_or("polygon group without #id")?;
        let index_count = ka.get("indexCount").and_then(Value::as_i64).unwrap_or(0) as usize;
        let index_format = ka.get("indexFormat").and_then(Value::as_i64).unwrap_or(0);
        let vertex_count = ka.get("vertexCount").and_then(Value::as_i64).unwrap_or(0) as usize;
        let format = ka.get("vertexFormat").and_then(Value::as_i64).unwrap_or(0) as u32;
        let idx = ka.get("indices").and_then(Value::as_bytes).unwrap_or(&[]);
        let verts = ka.get("vertices").and_then(Value::as_bytes).unwrap_or(&[]);

        let mut indices = Vec::with_capacity(index_count);
        let mut ir = Reader::new(idx);
        for _ in 0..index_count {
            indices.push(if index_format == 0 { ir.u16()? as u32 } else { ir.u32()? });
        }

        // offsets (in floats) of the attributes we need inside one vertex
        let mut stride = 0usize;
        let mut pos_at = None;
        let mut joint_at = None;
        let mut normal_at = None;
        let mut uv_at = None;
        for (attr, size) in ATTR_SIZES.iter().enumerate() {
            if format & (1 << attr) != 0 {
                if attr == ATTR_VERTEX {
                    pos_at = Some(stride);
                }
                if attr == ATTR_HARD_JOINT {
                    joint_at = Some(stride);
                }
                if attr == ATTR_NORMAL {
                    normal_at = Some(stride);
                }
                if attr == ATTR_TEXCOORD {
                    uv_at = Some(stride);
                }
                stride += size;
            }
        }
        if verts.len() != stride * 4 * vertex_count || pos_at.is_none() {
            continue; // unknown layout; BlitzKit skips these too
        }
        let f = |v: usize, k: usize| -> f32 {
            let o = (v * stride + k) * 4;
            f32::from_le_bytes(verts[o..o + 4].try_into().unwrap())
        };
        let p = pos_at.unwrap();
        let positions = (0..vertex_count).map(|v| [f(v, p), f(v, p + 1), f(v, p + 2)]).collect();
        let joint = joint_at.map(|j| (0..vertex_count).map(|v| f(v, j).round() as i32).collect());
        let normals = normal_at.map_or(vec![], |n| (0..vertex_count).map(|v| [f(v, n), f(v, n + 1), f(v, n + 2)]).collect());
        let uvs = uv_at.map_or(vec![], |t| (0..vertex_count).map(|v| [f(v, t), f(v, t + 1)]).collect());
        out.insert(id, PolygonGroup { positions, joint, normals, uvs, indices });
    }
    Ok(out)
}

/// One scene entity with a mesh: its name and the polygon group it draws.
pub struct MeshNode {
    pub name: String,
    pub datasource: u64,
}

/// Every entity in the scene that has a RenderComponent (first batch only).
pub fn mesh_nodes(sc2: &Value) -> Vec<MeshNode> {
    let mut out = vec![];
    if let Some(h) = sc2.get("#hierarchy").and_then(Value::as_array) {
        walk(h, &mut out);
    }
    out
}

fn walk(list: &[Value], out: &mut Vec<MeshNode>) {
    for e in list {
        let name = e.get("name").and_then(Value::as_str).unwrap_or("").to_string();
        if let Some(comps) = e.get("components") {
            let count = comps.get("count").and_then(Value::as_i64).unwrap_or(0);
            for i in 0..count {
                let Some(c) = comps.get(&format!("{i:04}")) else { continue };
                if c.get("comp.typename").and_then(Value::as_str) != Some("RenderComponent") {
                    continue;
                }
                let ds = c
                    .get("rc.renderObj")
                    .and_then(|r| r.get("ro.batches"))
                    .and_then(|b| b.get("0000"))
                    .and_then(|b| b.get("rb.datasource"))
                    .and_then(Value::as_u64);
                if let Some(datasource) = ds {
                    out.push(MeshNode { name: name.clone(), datasource });
                }
            }
        }
        if let Some(children) = e.get("#hierarchy").and_then(Value::as_array) {
            walk(children, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BLITZ_MESH_DIR=<CollisionMeshes dir> cargo test meshes -- --nocapture
    #[test]
    fn meshes() {
        let Ok(dir) = std::env::var("BLITZ_MESH_DIR") else { return };
        let mut stems: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter_map(|n| n.strip_suffix(".sc2.dvpl").map(String::from))
            .collect();
        stems.sort();
        let (mut ok, mut bad) = (0, 0);
        for s in stems {
            let p = std::path::Path::new(&dir);
            let res = (|| -> Result<String, String> {
                let sc2 = read_sc2(&crate::dvpl::read(&p.join(format!("{s}.sc2.dvpl")))?)?;
                let scg = read_scg(&crate::dvpl::read(&p.join(format!("{s}.scg.dvpl")))?)?;
                let nodes = mesh_nodes(&sc2);
                let missing = nodes.iter().filter(|n| !scg.contains_key(&n.datasource)).count();
                let joints = scg.values().filter(|g| g.joint.is_some()).count();
                Ok(format!("{} nodes ({} missing geometry), {} groups ({} with armor ids): {}", nodes.len(), missing, scg.len(), joints,
                    nodes.iter().map(|n| n.name.as_str()).collect::<Vec<_>>().join(" ")))
            })();
            match res {
                Ok(m) => { ok += 1; println!("ok  {s}: {m}"); }
                Err(e) => { bad += 1; println!("BAD {s}: {e}"); }
            }
        }
        println!("{ok} ok, {bad} failed");
    }
}
