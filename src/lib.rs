#![cfg_attr(windows, deny(unsafe_code))]
#![cfg_attr(not(windows), forbid(unsafe_code))]

mod ast;
mod bin;
mod check;
mod compress;
mod data;
mod ds;
mod error;
pub mod ext;
mod gens;
mod hash;
mod jcs;
mod jsonbin;
mod justpack;
mod lex;
mod norm;
mod num;
mod parse;
mod ptr;
mod re;
mod rng;
mod ser;
mod text;

use std::path::Path;
use std::sync::{Mutex, OnceLock};

pub use ast::{
    Config, EmitOpts, Node, NodeKind, Profile, Span, TypeExpr,
};
pub use bin::{BinaryStats, Document, Runtime};
pub use error::{Error, ErrorKind, Warning};
pub use hash::{hex32, sha256};
pub use num::{BigInt, Decimal};
pub use parse::ParseOptions;

pub type Value = Node;

fn engine() -> &'static Mutex<Runtime> {
    static RT: OnceLock<Mutex<Runtime>> = OnceLock::new();
    RT.get_or_init(|| Mutex::new(Runtime::new()))
}

fn with_engine<T>(f: impl FnOnce(&mut Runtime) -> T) -> T {
    let mut guard = engine().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

pub fn from_str(src: &str) -> Result<Document, Error> {
    parse_with(src, &ParseOptions::default())
}

pub fn parse(src: &str) -> Result<Document, Error> {
    from_str(src)
}

pub fn parse_with(src: &str, opt: &ParseOptions) -> Result<Document, Error> {
    with_engine(|rt| rt.parse(src, opt))
}

pub fn parse_bytes(bytes: &[u8], opt: &ParseOptions) -> Result<Document, Error> {
    if jsonbin::looks_like(bytes) {
        return jsonbin::decode(bytes);
    }
    let src = std::str::from_utf8(bytes).map_err(|_| {
        Error::bare(ErrorKind::Lex, "UTF-8 ではありません")
    })?;
    parse_with(src, opt)
}

pub fn to_jsonbin(doc: &Document) -> Result<Vec<u8>, Error> {
    jsonbin::encode(doc)
}

pub fn to_jsonbin_with(doc: &Document, compression: u8) -> Result<Vec<u8>, Error> {
    jsonbin::encode_with(doc, compression)
}

pub fn ds_encode(seq: u16, payload: &[u8], with_rs: bool) -> Result<Vec<u8>, Error> {
    ds::encode(seq, payload, with_rs)
}

pub fn ds_decode(bytes: &[u8]) -> Result<(u16, Vec<u8>), Error> {
    let frame = ds::decode(bytes)?;
    Ok((frame.seq, frame.payload))
}

pub fn ds_crc16(data: &[u8]) -> u16 {
    ds::crc16(data)
}

pub fn ds_crc32c(data: &[u8]) -> u32 {
    ds::crc32c(data)
}

pub fn parse_file(path: impl AsRef<Path>) -> Result<Document, Error> {
    let path = path.as_ref();
    let bytes = std::fs::read(path).map_err(|e| Error::bare(ErrorKind::Io, e.to_string()))?;
    let filename = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned());
    let base_dir = path.parent().map(|p| p.to_path_buf());
    parse_bytes(
        &bytes,
        &ParseOptions {
            filename,
            base_dir,
        },
    )
}

pub fn to_json(doc: &Document) -> Result<String, Error> {
    doc.to_json()
}

pub fn to_flashjson(doc: &Document) -> Result<String, Error> {
    doc.to_flashjson()
}
