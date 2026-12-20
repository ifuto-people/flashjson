use crate::num::{BigInt, Decimal};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
}

impl Span {
    pub fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Profile {
    Core,
    Sec,
    Ml,
    #[default]
    Full,
}

impl Profile {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "core" => Self::Core,
            "sec" => Self::Sec,
            "ml" => Self::Ml,
            "full" => Self::Full,
            _ => return None,
        })
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Core => "core",
            Self::Sec => "sec",
            Self::Ml => "ml",
            Self::Full => "full",
        }
    }

    pub fn allows(self, need: Profile) -> bool {
        matches!(
            (self, need),
            (Profile::Full, _)
                | (Profile::Core, Profile::Core)
                | (Profile::Sec, Profile::Core | Profile::Sec)
                | (Profile::Ml, Profile::Core | Profile::Ml)
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DupKeys {
    #[default]
    Deny,
    Overwrite,
    First,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Overflow {
    #[default]
    Reject,
    Clamp,
    Promote,
    Wrap,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rounding {
    HalfUp,
    Ceil,
    Floor,
    HalfEven,
    #[default]
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Endian {
    #[default]
    Little,
    Big,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Strict,
    Utf8StrictBomReject,
    Utf8StrictBomDelete,
    Utf8Printable,
    Ascii,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnicodeNorm {
    #[default]
    Off,
    Nfc,
    Nfd,
    Nfkc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Arch {
    #[default]
    Bit64,
    Bit32,
    Wasm,
}

impl Arch {
    pub fn ptr_bits(self) -> u32 {
        match self {
            Self::Bit64 => 64,
            Self::Bit32 | Self::Wasm => 32,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyCase {
    #[default]
    Sensitive,
    InsensitiveDeny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EscapePolicy {

    #[default]
    CanonicalDecode,
    Standard,
    NoRedundant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BidiPolicy {
    #[default]
    KeysOnly,
    RejectAll,
    Allow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MapSemantics {
    #[default]
    Isolated,
    HostObject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SurrogatePolicy {
    #[default]
    Reject,
    ReplaceFffd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamMode {
    Ndjson,
    JsonSeq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortDir {
    Asc,
    Desc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transform {
    Trim,
    Lower,
    Upper,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogMask {
    #[default]
    None,
    Full,
    Partial(u8),
    Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mods {
    pub immutable: bool,
    pub logmask: LogMask,
    pub secret: bool,
    pub tainted: bool,
    pub deprecated: Option<String>,
    pub transforms: Vec<Transform>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ContainerFlags {
    pub unique: bool,
    pub sorted: Option<SortDir>,
    pub closed: bool,
    pub ordered: bool,
    pub derct: bool,
    pub synthetic: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Bound {
    Inf,
    Dec(Decimal),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Interval {
    pub lo_incl: bool,
    pub hi_incl: bool,
    pub lo: Bound,
    pub hi: Bound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeArg {
    Type(TypeExpr),
    Int(BigInt),
    Dec(Decimal),
    Str(String),
    Bool(bool),
    Null,
    List(Vec<TypeArg>),
    Interval(Interval),
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Name { name: String, args: Vec<TypeArg> },
    Optional(Box<TypeExpr>),
    And(Vec<TypeExpr>),
    Or(Vec<TypeExpr>),
}

impl TypeExpr {
    pub fn name(name: impl Into<String>) -> Self {
        Self::Name {
            name: name.into(),
            args: Vec::new(),
        }
    }

    pub fn simple_name(&self) -> Option<&str> {
        match self {
            Self::Name { name, args } if args.is_empty() => Some(name),
            Self::Optional(t) => t.simple_name(),
            _ => None,
        }
    }
}

impl fmt::Display for TypeExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Name { name, args } => {
                f.write_str(name)?;
                if !args.is_empty() {
                    f.write_str("<")?;
                    for (i, a) in args.iter().enumerate() {
                        if i > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{a}")?;
                    }
                    f.write_str(">")?;
                }
                Ok(())
            }
            Self::Optional(t) => match t.as_ref() {
                Self::And(_) | Self::Or(_) => write!(f, "({t})?"),
                _ => write!(f, "{t}?"),
            },
            Self::And(xs) => join_types(f, xs, " and "),
            Self::Or(xs) => join_types(f, xs, " or "),
        }
    }
}

fn join_types(f: &mut fmt::Formatter<'_>, xs: &[TypeExpr], sep: &str) -> fmt::Result {
    for (i, x) in xs.iter().enumerate() {
        if i > 0 {
            f.write_str(sep)?;
        }
        let wrap = matches!(x, TypeExpr::And(_) | TypeExpr::Or(_));
        if wrap {
            write!(f, "({x})")?;
        } else {
            write!(f, "{x}")?;
        }
    }
    Ok(())
}

impl fmt::Display for TypeArg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Type(t) => write!(f, "{t}"),
            Self::Int(n) => write!(f, "{n}"),
            Self::Dec(d) => f.write_str(&d.to_plain_string()),
            Self::Str(s) => write!(f, "\"{}\"", escape_mini(s)),
            Self::Bool(b) => write!(f, "{b}"),
            Self::Null => f.write_str("null"),
            Self::List(xs) => {
                f.write_str("[")?;
                for (i, x) in xs.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{x}")?;
                }
                f.write_str("]")
            }
            Self::Interval(iv) => {
                f.write_str(if iv.lo_incl { "[" } else { "(" })?;
                write_bound(f, &iv.lo)?;
                f.write_str(", ")?;
                write_bound(f, &iv.hi)?;
                f.write_str(if iv.hi_incl { "]" } else { ")" })
            }
        }
    }
}

fn write_bound(f: &mut fmt::Formatter<'_>, b: &Bound) -> fmt::Result {
    match b {
        Bound::Inf => f.write_str("_"),
        Bound::Dec(d) => f.write_str(&d.to_plain_string()),
    }
}

fn escape_mini(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    Null,
    Bool(bool),
    Int(BigInt),
    Dec(Decimal),
    FloatSpecial { neg: bool, nan: bool },
    Str(String),
    Array(Vec<Node>),
    Object(Vec<(String, Node)>),

    Env {
        name: String,
        default: Option<Box<Node>>,
    },
    Unloaded,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub kind: NodeKind,
    pub ty: Option<TypeExpr>,
    pub elem_ty: Option<TypeExpr>,
    pub mods: Mods,
    pub span: Span,
    pub typed_null: bool,
    pub container: ContainerFlags,
    pub asserts: Vec<Expr>,

    pub unit: Option<String>,

    pub null_reason: Option<String>,

    pub doc: Option<String>,
}

impl Node {
    pub fn new(kind: NodeKind, span: Span) -> Self {
        Self {
            kind,
            ty: None,
            elem_ty: None,
            mods: Mods::default(),
            span,
            typed_null: false,
            container: ContainerFlags::default(),
            asserts: Vec::new(),
            unit: None,
            null_reason: None,
            doc: None,
        }
    }

    pub fn is_null(&self) -> bool {
        matches!(self.kind, NodeKind::Null)
    }

    pub fn as_str(&self) -> Option<&str> {
        match &self.kind {
            NodeKind::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self.kind {
            NodeKind::Bool(b) => Some(b),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match &self.kind {
            NodeKind::Int(n) => n.to_i64(),
            NodeKind::Dec(d) => d.to_int().ok().flatten().and_then(|n| n.to_i64()),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match &self.kind {
            NodeKind::Int(n) => n.to_u64(),
            NodeKind::Dec(d) => d.to_int().ok().flatten().and_then(|n| n.to_u64()),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match &self.kind {
            NodeKind::Dec(d) => {
                let v = d.to_f64();
                if v.is_finite() { Some(v) } else { None }
            }
            NodeKind::Int(n) => {
                if n.fits_signed(53) || n.fits_unsigned(53) {
                    n.to_i64().map(|i| i as f64).or_else(|| n.to_u64().map(|u| u as f64))
                } else {
                    None
                }
            }
            NodeKind::FloatSpecial { nan, neg } => {
                if *nan {
                    Some(f64::NAN)
                } else if *neg {
                    Some(f64::NEG_INFINITY)
                } else {
                    Some(f64::INFINITY)
                }
            }
            _ => None,
        }
    }

    pub fn as_int_string(&self) -> Option<String> {
        match &self.kind {
            NodeKind::Int(n) => Some(n.to_dec_string()),
            NodeKind::Dec(d) => d.to_int().ok().flatten().map(|n| n.to_dec_string()),
            _ => None,
        }
    }

    pub fn get(&self, key: &str) -> Option<&Node> {
        match &self.kind {
            NodeKind::Object(es) => es.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn get_index(&self, i: usize) -> Option<&Node> {
        match &self.kind {
            NodeKind::Array(xs) => xs.get(i),
            _ => None,
        }
    }

    pub fn pointer(&self, ptr: &str) -> Option<&Node> {
        crate::ptr::walk(self, ptr)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Null,
    Bool(bool),
    Num(Decimal),
    Str(String),
    Path(Vec<Seg>),
    Unary {
        not: bool,
        neg: bool,
        expr: Box<Expr>,
    },
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seg {
    Key(String),
    Index(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub profile: Profile,
    pub strict: bool,
    pub no_as_any: bool,
    pub mode_explicit: bool,
    pub saw_strict: bool,
    pub saw_no_as: bool,
    pub binparse: bool,
    pub require_container_types: bool,
    pub require_explicit_null: bool,
    pub dup_keys: DupKeys,
    pub comments: bool,
    pub trailing_comma: bool,
    pub multiline: bool,
    pub raw: bool,
    pub num_sep: bool,
    pub hex: bool,
    pub unquoted: bool,
    pub single: bool,
    pub nan: bool,
    pub inf: bool,
    pub plus: bool,
    pub norm_neg_zero: bool,
    pub overflow: Overflow,
    pub rounding: Rounding,
    pub endian: Endian,
    pub encoding: Encoding,
    pub unicode_norm: UnicodeNorm,
    pub target_arch: Arch,
    pub ban_proto: bool,
    pub ban_bidi: bool,
    pub bidi: BidiPolicy,
    pub map_semantics: MapSemantics,
    pub units_strict: bool,
    pub allow_env: bool,
    pub max_anchor_depth: u32,
    pub max_alias_expansions: u32,
    pub max_range_elems: u32,
    pub diff: bool,

    pub compress: u8,
    pub key_case: KeyCase,
    pub escape: EscapePolicy,
    pub surrogate: SurrogatePolicy,
    pub max_depth: Option<u32>,
    pub max_size: Option<usize>,
    pub max_array_len: Option<usize>,
    pub max_string_len: Option<usize>,
    pub can_immutable: bool,
    pub zero_copy: bool,
    pub redact_secrets: bool,
    pub canonical: bool,
    pub stream: Option<StreamMode>,
    pub language: Option<String>,
    pub version: Option<String>,
    pub warn_only: bool,
    pub had_bom: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            profile: Profile::Full,
            strict: false,
            no_as_any: false,
            mode_explicit: false,
            saw_strict: false,
            saw_no_as: false,
            binparse: false,
            require_container_types: false,
            require_explicit_null: false,
            dup_keys: DupKeys::Deny,
            comments: false,
            trailing_comma: false,
            multiline: true,
            raw: true,
            num_sep: true,
            hex: true,
            unquoted: false,
            single: false,
            nan: false,
            inf: false,
            plus: false,
            norm_neg_zero: false,
            overflow: Overflow::Reject,
            rounding: Rounding::Reject,
            endian: Endian::Little,
            encoding: Encoding::Utf8,
            unicode_norm: UnicodeNorm::Off,
            target_arch: Arch::Bit64,
            ban_proto: false,
            ban_bidi: false,
            bidi: BidiPolicy::KeysOnly,
            map_semantics: MapSemantics::Isolated,
            units_strict: false,
            allow_env: false,
            max_anchor_depth: 4,
            max_alias_expansions: 128,
            max_range_elems: 65_536,
            diff: false,
            compress: 255,
            key_case: KeyCase::Sensitive,
            escape: EscapePolicy::CanonicalDecode,
            surrogate: SurrogatePolicy::Reject,
            max_depth: Some(64),
            max_size: Some(10 * 1024 * 1024),
            max_array_len: None,
            max_string_len: None,
            can_immutable: true,
            zero_copy: false,
            redact_secrets: true,
            canonical: false,
            stream: None,
            language: None,
            version: None,
            warn_only: false,
            had_bom: false,
        }
    }
}

impl Config {
    pub fn apply_json_compat(&mut self) {
        self.comments = false;
        self.trailing_comma = false;
        self.multiline = false;
        self.raw = false;
        self.num_sep = false;
        self.hex = false;
        self.unquoted = false;
        self.single = false;
        self.nan = false;
        self.inf = false;
        self.plus = false;
    }

    pub fn apply_json5_compat(&mut self) {
        self.comments = true;
        self.trailing_comma = true;
        self.multiline = false;
        self.raw = false;
        self.num_sep = false;
        self.hex = true;
        self.unquoted = true;
        self.single = true;
        self.nan = true;
        self.inf = true;
        self.plus = true;
    }

    pub fn apply_strict_interop(&mut self) {
        self.ban_proto = true;
        self.ban_bidi = true;
        self.dup_keys = DupKeys::Deny;
        self.encoding = Encoding::Utf8StrictBomReject;
        self.escape = EscapePolicy::NoRedundant;
        self.key_case = KeyCase::InsensitiveDeny;
        self.surrogate = SurrogatePolicy::Reject;
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EmitOpts {
    pub canonical: bool,
    pub redact_secrets: bool,
    pub endian: Endian,
}

impl From<&Config> for EmitOpts {
    fn from(c: &Config) -> Self {
        Self {
            canonical: c.canonical,
            redact_secrets: c.redact_secrets,
            endian: c.endian,
        }
    }
}
