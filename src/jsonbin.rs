

use crate::ast::Profile;
use crate::bin::Document;
use crate::compress;
use crate::error::{Error, ErrorKind};
use crate::justpack;
use crate::parse::ParseOptions;

const MAGIC: &[u8; 4] = b"FJSN";
const AUTO: u8 = 255;

pub fn encode(doc: &Document) -> Result<Vec<u8>, Error> {
    encode_with(doc, doc.compress())
}

pub fn encode_with(doc: &Document, compression: u8) -> Result<Vec<u8>, Error> {
    let payload = justpack::encode(&doc.to_value())?;
    let (id, body) = choose(compression, &payload)?;
    let mut flags = 0u8;
    if id != 0 {
        flags |= 0x01;
    }
    let mut out = Vec::with_capacity(16 + body.len());
    out.extend_from_slice(MAGIC);
    out.push(1);
    out.push(flags);
    out.push(id);

    out.push(profile_byte(doc) | (2 << 4));
    out.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    out.extend_from_slice(&body);
    Ok(out)
}

fn choose(compression: u8, payload: &[u8]) -> Result<(u8, Vec<u8>), Error> {
    if compression != AUTO {
        if compression > 3 {
            return Err(Error::bare(ErrorKind::Binary, "未知の圧縮 ID です"));
        }
        return Ok((compression, compress::compress(compression, payload)?));
    }
    let mut best_id = 0u8;
    let mut best = payload.to_vec();
    for id in [2u8, 3, 1] {
        let packed = compress::compress(id, payload)?;
        if packed.len() < best.len() {
            best_id = id;
            best = packed;
        }
    }
    Ok((best_id, best))
}

pub fn decode(bytes: &[u8]) -> Result<Document, Error> {
    if bytes.len() < 16 || &bytes[..4] != MAGIC {
        return Err(Error::bare(ErrorKind::Binary, "FJSN ヘッダではありません"));
    }
    if bytes[4] != 1 {
        return Err(Error::bare(ErrorKind::Binary, "未対応の jsonbin 版です"));
    }
    let id = bytes[6];
    if id > 3 {
        return Err(Error::bare(ErrorKind::Binary, "未知の圧縮 ID です"));
    }
    let len = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    if len > 64 * 1024 * 1024 {
        return Err(Error::bare(ErrorKind::Limit, "jsonbin の展開長が上限を超えています"));
    }
    let body = &bytes[16..];
    if id == 0 && body.len() != len {
        return Err(Error::bare(ErrorKind::Binary, "jsonbin の長さがヘッダと違います"));
    }
    let payload = compress::decompress(id, body, len)?;
    let node = justpack::decode(&payload)?;
    let text = crate::ser::to_flashjson(
        &node,
        &crate::ast::EmitOpts {
            canonical: false,
            redact_secrets: false,
            endian: crate::ast::Endian::Little,
        },
    )?;
    crate::parse_with(&text, &ParseOptions::default())
}

pub fn looks_like(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && &bytes[..4] == MAGIC
}

fn profile_byte(_doc: &Document) -> u8 {
    match Profile::Full {
        Profile::Core => 0,
        Profile::Sec => 1,
        Profile::Ml => 2,
        Profile::Full => 3,
    }
}