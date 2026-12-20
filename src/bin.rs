

use crate::ast::*;
use crate::error::{Error, ErrorKind, Warning};
use crate::hash::sha256;
use crate::num::{BigInt, Decimal};
use crate::parse::{parse_source, ParseOptions};
use crate::ptr::{array_index, split_strings, unescape};
use crate::ser::{to_json, to_flashjson};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

const TAG_NULL: u64 = 1;
const TAG_BOOL: u64 = 2;
const TAG_INT: u64 = 3;
const TAG_DEC: u64 = 4;
const TAG_STR: u64 = 5;
const TAG_ARRAY: u64 = 6;
const TAG_OBJECT: u64 = 7;
const TAG_KEY: u64 = 8;
const TAG_CLOSE: u64 = 9;
const TAG_SPECIAL: u64 = 10;
const TAG_UNLOAD: u64 = 11;

fn pack(tag: u64, payload: u64) -> u64 {
    (tag << 56) | (payload & 0x00ff_ffff_ffff_ffff)
}

fn unpack(word: u64) -> (u64, u64) {
    (word >> 56, word & 0x00ff_ffff_ffff_ffff)
}

enum NumData {
    Int(BigInt),
    Dec(Decimal),
    Special { neg: bool, nan: bool },
}

struct StrEnt {
    off: u32,
    len: u32,
}

struct ObjIndex {
    at: u32,
    mask: usize,
    slots: Vec<u64>,
}

pub struct BinImage {
    tape: Vec<u64>,
    types: Vec<Option<TypeExpr>>,
    mods: Vec<Mods>,
    flags: Vec<u8>,
    nums: Vec<NumData>,
    blob: String,
    pool: Vec<StrEnt>,
    indexes: Vec<ObjIndex>,
    warnings: Vec<Warning>,
    emit: EmitOpts,
}

pub struct BinaryStats {
    pub tape_len: usize,
    pub blob_len: usize,
    pub indexed_objects: usize,
}

enum Storage {
    Tree(Node),
    Bin(Arc<BinImage>),
}

pub struct Document {
    storage: Storage,
    warnings: Vec<Warning>,
    emit: EmitOpts,
    compress: u8,
}

pub struct Runtime {
    entries: VecDeque<([u8; 32], Arc<BinImage>)>,
    hits: u64,
    misses: u64,
    cap: usize,
}

impl Runtime {
    pub fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            hits: 0,
            misses: 0,
            cap: 32,
        }
    }

    pub fn cache_hits(&self) -> u64 {
        self.hits
    }

    pub fn cache_misses(&self) -> u64 {
        self.misses
    }

    pub fn clear_cache(&mut self) {
        self.entries.clear();
    }

    pub fn parse(&mut self, src: &str, opt: &ParseOptions) -> Result<Document, Error> {
        let filename = opt.filename.clone().unwrap_or_default();
        let key = cache_key(&filename, src);
        if let Some(hit) = self.cache_get(&key) {
            self.hits += 1;
            return Ok(Document::from_image(hit));
        }
        self.misses += 1;
        let parsed = parse_source(src, opt)?;
        let emit = EmitOpts::from(&parsed.cfg);
        let compress = parsed.cfg.compress;
        if parsed.cfg.binparse {
            let image = BinImage::lower(&parsed.node, parsed.warnings.clone(), emit, key);
            let arc = Arc::new(image);
            if !parsed.used_import && !parsed.volatile {
                self.cache_put(key, Arc::clone(&arc));
            }
            let mut doc = Document::from_image(arc);
            doc.compress = compress;
            Ok(doc)
        } else {
            let mut doc = Document::from_tree(parsed.node, parsed.warnings, emit);
            doc.compress = compress;
            Ok(doc)
        }
    }

    fn cache_get(&mut self, key: &[u8; 32]) -> Option<Arc<BinImage>> {
        if let Some(pos) = self.entries.iter().position(|(k, _)| k == key) {
            let Some(entry) = self.entries.remove(pos) else {
                return None;
            };
            let arc = Arc::clone(&entry.1);
            self.entries.push_back(entry);
            Some(arc)
        } else {
            None
        }
    }

    fn cache_put(&mut self, key: [u8; 32], image: Arc<BinImage>) {
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            self.entries.remove(pos);
        }
        self.entries.push_back((key, image));
        while self.entries.len() > self.cap {
            self.entries.pop_front();
        }
    }
}

impl Default for Runtime {
    fn default() -> Self {
        Self::new()
    }
}

impl Document {
    fn from_tree(node: Node, warnings: Vec<Warning>, emit: EmitOpts) -> Self {
        Self {
            storage: Storage::Tree(node),
            warnings,
            emit,
            compress: 255,
        }
    }

    fn from_image(image: Arc<BinImage>) -> Self {
        Self {
            warnings: image.warnings.clone(),
            emit: image.emit,
            storage: Storage::Bin(image),
            compress: 255,
        }
    }

    pub fn compress(&self) -> u8 {
        self.compress
    }

    pub fn is_binary(&self) -> bool {
        matches!(self.storage, Storage::Bin(_))
    }

    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    pub fn binary_stats(&self) -> Option<BinaryStats> {
        match &self.storage {
            Storage::Bin(img) => Some(BinaryStats {
                tape_len: img.tape.len(),
                blob_len: img.blob.len(),
                indexed_objects: img.indexes.len(),
            }),
            Storage::Tree(_) => None,
        }
    }

    pub fn pointer(&self, ptr: &str) -> Option<Node> {
        match &self.storage {
            Storage::Tree(n) => n.pointer(ptr).cloned(),
            Storage::Bin(img) => img.pointer_node(ptr),
        }
    }

    pub fn to_value(&self) -> Node {
        match &self.storage {
            Storage::Tree(n) => n.clone(),
            Storage::Bin(img) => img.materialize(0),
        }
    }

    pub fn to_json(&self) -> Result<String, Error> {
        match &self.storage {
            Storage::Tree(n) => to_json(n, &self.emit),
            Storage::Bin(img) => to_json(&img.materialize(0), &self.emit),
        }
    }

    pub fn to_flashjson(&self) -> Result<String, Error> {
        match &self.storage {
            Storage::Tree(n) => to_flashjson(n, &self.emit),
            Storage::Bin(img) => to_flashjson(&img.materialize(0), &self.emit),
        }
    }

    pub fn try_set_pointer(&mut self, ptr: &str, value: Node) -> Result<(), Error> {
        match &mut self.storage {
            Storage::Bin(_) => Err(Error::bare(
                ErrorKind::Binary,
                "バイナリ表現は書き換えできません",
            )),
            Storage::Tree(n) => set_pointer(n, ptr, value),
        }
    }
}

impl BinImage {
    fn lower(node: &Node, warnings: Vec<Warning>, emit: EmitOpts, _key: [u8; 32]) -> Self {
        let mut b = Lower::default();
        b.node(node);
        BinImage {
            tape: b.tape,
            types: b.types,
            mods: b.mods,
            flags: b.flags,
            nums: b.nums,
            blob: b.blob,
            pool: b.pool,
            indexes: b.indexes,
            warnings,
            emit,
        }
    }

    fn str_at(&self, id: u32) -> &str {
        let e = &self.pool[id as usize];
        let start = e.off as usize;
        let end = start + e.len as usize;
        &self.blob[start..end]
    }

    fn skip(&self, i: usize) -> Option<usize> {
        let (tag, payload) = unpack(*self.tape.get(i)?);
        match tag {
            TAG_ARRAY | TAG_OBJECT => Some(payload as usize + 1),
            _ => Some(i + 1),
        }
    }

    fn pointer_node(&self, ptr: &str) -> Option<Node> {
        let i = self.locate(ptr)?;
        Some(self.materialize(i))
    }

    fn locate(&self, ptr: &str) -> Option<usize> {
        if ptr.is_empty() {
            return Some(0);
        }
        if !ptr.starts_with('/') {
            return None;
        }
        let mut i = 0usize;
        for raw in ptr.split('/').skip(1) {
            let key = unescape(raw)?;
            i = self.step(i, &key)?;
        }
        Some(i)
    }

    fn step(&self, i: usize, key: &str) -> Option<usize> {
        let (tag, payload) = unpack(*self.tape.get(i)?);
        if tag == TAG_ARRAY {
            let idx = array_index(key)?;
            let end = payload as usize;
            let mut cur = i + 1;
            for _ in 0..idx {
                if cur >= end {
                    return None;
                }
                cur = self.skip(cur)?;
            }
            if cur >= end {
                None
            } else {
                Some(cur)
            }
        } else if tag == TAG_OBJECT {
            self.find_key(i, payload as usize, key)
        } else {
            None
        }
    }

    fn find_key(&self, obj: usize, end: usize, key: &str) -> Option<usize> {
        if let Some(tab) = self.indexes.iter().find(|t| t.at as usize == obj) {
            let h = fnv64(key);
            let mut slot = (h as usize) & tab.mask;
            for _ in 0..tab.slots.len() {
                let packed = tab.slots[slot];
                if packed == 0 {
                    return None;
                }
                let key_at = (packed - 1) as usize;
                let (tag, payload) = unpack(self.tape[key_at]);
                if tag == TAG_KEY && self.str_at(payload as u32) == key {
                    return Some(key_at + 1);
                }
                slot = (slot + 1) & tab.mask;
            }
            return None;
        }
        let mut i = obj + 1;
        while i < end {
            let (tag, payload) = unpack(self.tape[i]);
            if tag != TAG_KEY {
                return None;
            }
            let val = i + 1;
            if self.str_at(payload as u32) == key {
                return Some(val);
            }
            i = self.skip(val)?;
        }
        None
    }

    fn materialize(&self, i: usize) -> Node {
        let (tag, payload) = unpack(self.tape[i]);
        let span = Span::new(0, 0);
        let kind = match tag {
            TAG_NULL => NodeKind::Null,
            TAG_BOOL => NodeKind::Bool(payload == 1),
            TAG_INT => match &self.nums[payload as usize] {
                NumData::Int(n) => NodeKind::Int(n.clone()),
                _ => NodeKind::Null,
            },
            TAG_DEC => match &self.nums[payload as usize] {
                NumData::Dec(d) => NodeKind::Dec(d.clone()),
                _ => NodeKind::Null,
            },
            TAG_SPECIAL => match &self.nums[payload as usize] {
                NumData::Special { neg, nan } => NodeKind::FloatSpecial {
                    neg: *neg,
                    nan: *nan,
                },
                _ => NodeKind::Null,
            },
            TAG_STR => NodeKind::Str(self.str_at(payload as u32).to_string()),
            TAG_UNLOAD => NodeKind::Unloaded,
            TAG_ARRAY => {
                let end = payload as usize;
                let mut xs = Vec::new();
                let mut c = i + 1;
                while c < end {
                    xs.push(self.materialize(c));
                    c = self.skip(c).unwrap_or(end);
                }
                NodeKind::Array(xs)
            }
            TAG_OBJECT => {
                let end = payload as usize;
                let mut es = Vec::new();
                let mut c = i + 1;
                while c < end {
                    let (kt, kp) = unpack(self.tape[c]);
                    if kt != TAG_KEY {
                        break;
                    }
                    let key = self.str_at(kp as u32).to_string();
                    let val_at = c + 1;
                    let val = self.materialize(val_at);
                    c = self.skip(val_at).unwrap_or(end);
                    es.push((key, val));
                }
                NodeKind::Object(es)
            }
            _ => NodeKind::Null,
        };
        let mut node = Node::new(kind, span);
        node.ty = self.types.get(i).cloned().unwrap_or(None);
        if let Some(m) = self.mods.get(i) {
            node.mods = m.clone();
        }
        node.typed_null = self.flags.get(i).copied().unwrap_or(0) & 1 != 0;
        node
    }
}

#[derive(Default)]
struct Lower {
    tape: Vec<u64>,
    types: Vec<Option<TypeExpr>>,
    mods: Vec<Mods>,
    flags: Vec<u8>,
    nums: Vec<NumData>,
    blob: String,
    pool: Vec<StrEnt>,
    ids: HashMap<String, u32>,
    indexes: Vec<ObjIndex>,
}

impl Lower {
    fn node(&mut self, node: &Node) -> usize {
        let at = self.tape.len();
        self.tape.push(0);
        self.types.push(node.ty.clone());
        self.mods.push(node.mods.clone());
        self.flags.push(if node.typed_null { 1 } else { 0 });
        let word = match &node.kind {
            NodeKind::Null => pack(TAG_NULL, 0),
            NodeKind::Bool(b) => pack(TAG_BOOL, if *b { 1 } else { 0 }),
            NodeKind::Int(n) => {
                let id = self.nums.len() as u64;
                self.nums.push(NumData::Int(n.clone()));
                pack(TAG_INT, id)
            }
            NodeKind::Dec(d) => {
                let id = self.nums.len() as u64;
                self.nums.push(NumData::Dec(d.clone()));
                pack(TAG_DEC, id)
            }
            NodeKind::FloatSpecial { neg, nan } => {
                let id = self.nums.len() as u64;
                self.nums.push(NumData::Special {
                    neg: *neg,
                    nan: *nan,
                });
                pack(TAG_SPECIAL, id)
            }
            NodeKind::Str(s) => pack(TAG_STR, u64::from(self.intern(s))),
            NodeKind::Unloaded => pack(TAG_UNLOAD, 0),
            NodeKind::Env { default, .. } => {
                if let Some(def) = default {
                    return self.node(def);
                }
                pack(TAG_NULL, 0)
            }
            NodeKind::Array(xs) => {
                for x in xs {
                    self.node(x);
                }
                let close = self.tape.len();
                self.tape.push(pack(TAG_CLOSE, at as u64));
                self.types.push(None);
                self.mods.push(Mods::default());
                self.flags.push(0);
                pack(TAG_ARRAY, close as u64)
            }
            NodeKind::Object(es) => {
                let mut keys = Vec::new();
                for (k, v) in es {
                    let key_at = self.tape.len() as u32;
                    let id = self.intern(k);
                    self.tape.push(pack(TAG_KEY, u64::from(id)));
                    self.types.push(None);
                    self.mods.push(Mods::default());
                    self.flags.push(0);
                    self.node(v);
                    keys.push(key_at);
                }
                let close = self.tape.len();
                self.tape.push(pack(TAG_CLOSE, at as u64));
                self.types.push(None);
                self.mods.push(Mods::default());
                self.flags.push(0);
                if keys.len() >= 4 {
                    self.index_object(at as u32, &keys);
                }
                pack(TAG_OBJECT, close as u64)
            }
        };
        self.tape[at] = word;
        at
    }

    fn intern(&mut self, s: &str) -> u32 {
        if let Some(id) = self.ids.get(s) {
            return *id;
        }
        let id = self.pool.len() as u32;
        let off = self.blob.len() as u32;
        self.blob.push_str(s);
        self.pool.push(StrEnt {
            off,
            len: s.len() as u32,
        });
        self.ids.insert(s.to_string(), id);
        id
    }

    fn index_object(&mut self, at: u32, keys: &[u32]) {
        let mut size = 4usize;
        while size < keys.len() * 2 {
            size *= 2;
        }
        let mask = size - 1;
        let mut slots = vec![0u64; size];
        for &key_at in keys {
            let (_, payload) = unpack(self.tape[key_at as usize]);
            let ent = &self.pool[payload as usize];
            let start = ent.off as usize;
            let end = start + ent.len as usize;
            let text = self.blob[start..end].to_string();
            let h = fnv64(&text);
            let mut slot = (h as usize) & mask;
            loop {
                if slots[slot] == 0 {
                    slots[slot] = u64::from(key_at) + 1;
                    break;
                }
                slot = (slot + 1) & mask;
            }
        }
        self.indexes.push(ObjIndex { at, mask, slots });
    }
}

fn fnv64(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    if h == 0 { 1 } else { h }
}

fn cache_key(filename: &str, src: &str) -> [u8; 32] {
    let mut buf = Vec::with_capacity(filename.len() + src.len() + 1);
    buf.extend_from_slice(filename.as_bytes());
    buf.push(0xff);
    buf.extend_from_slice(src.as_bytes());
    sha256(&buf)
}

fn set_pointer(node: &mut Node, ptr: &str, value: Node) -> Result<(), Error> {
    let segs = split_strings(ptr).ok_or_else(|| Error::bare(ErrorKind::Parse, "ポインタが不正です"))?;
    set_in(node, &segs, value)
}

fn set_in(node: &mut Node, segs: &[String], value: Node) -> Result<(), Error> {
    if node.mods.immutable {
        return Err(Error::bare(ErrorKind::Type, "不変の値は変更できません"));
    }
    if segs.is_empty() {
        *node = value;
        return Ok(());
    }
    let key = &segs[0];
    let rest = &segs[1..];
    match &mut node.kind {
        NodeKind::Array(xs) => {
            let i = array_index(key).ok_or_else(|| Error::bare(ErrorKind::Parse, "配列の添字が不正です"))?;
            let child = xs
                .get_mut(i)
                .ok_or_else(|| Error::bare(ErrorKind::Parse, "添字が範囲外です"))?;
            if rest.is_empty() {
                if child.mods.immutable {
                    return Err(Error::bare(ErrorKind::Type, "不変の値は変更できません"));
                }
                *child = value;
                Ok(())
            } else {
                set_in(child, rest, value)
            }
        }
        NodeKind::Object(es) => {
            let child = es
                .iter_mut()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v)
                .ok_or_else(|| Error::bare(ErrorKind::Parse, "キーがありません"))?;
            if rest.is_empty() {
                if child.mods.immutable {
                    return Err(Error::bare(ErrorKind::Type, "不変の値は変更できません"));
                }
                *child = value;
                Ok(())
            } else {
                set_in(child, rest, value)
            }
        }
        _ =>     Err(Error::bare(ErrorKind::Parse, "この値の中へは入れません")),
    }
}
