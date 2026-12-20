

use crate::ast::*;
use crate::data::{is_iso4217, known_unit};
use crate::error::{Error, ErrorKind, Warning};
use crate::num::{BigInt, Decimal};
use crate::re::Regex;
use crate::text::{self, check_string};
use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

const C_NULL: u8 = 1;
const C_BOOL: u8 = 2;
const C_NUM: u8 = 4;
const C_STR: u8 = 8;
const C_ARR: u8 = 16;
const C_OBJ: u8 = 32;
const C_ALL: u8 = 63;

pub fn check_tree(
    node: &mut Node,
    cfg: &Config,
    aliases: &HashMap<String, TypeExpr>,
    src: &str,
    warnings: &mut Vec<Warning>,
) -> Result<(), Error> {
    let mut cx = Cx {
        cfg,
        aliases,
        src,
        warnings,
        span: node.span,
        checking_ensure: false,
    };
    cx.check_node(node, None, false)
}

struct Cx<'a> {
    cfg: &'a Config,
    aliases: &'a HashMap<String, TypeExpr>,
    src: &'a str,
    warnings: &'a mut Vec<Warning>,
    span: Span,
    checking_ensure: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flavor {
    Plain,
    NonZero,
    Sat,
    Wrap,
}

struct IntSpec {
    bits: u32,
    signed: bool,
    flavor: Flavor,
    big: bool,
    arch: bool,
}

#[derive(Clone, Copy)]
struct FSpec {
    digits: u32,
    mant: u32,
    emin: i32,
    emax: i32,
    max_digits: &'static str,
    max_exp: i32,
    finite_only: bool,
    positive: bool,
}

enum Av {
    Null,
    Bool(bool),
    Num(Decimal),
    Str(String),
}

impl<'a> Cx<'a> {
    fn terr(&self, msg: impl Into<String>) -> Error {
        Error::at(ErrorKind::Type, msg, self.span.start as usize, self.src)
    }

    fn aerr(&self, msg: impl Into<String>) -> Error {
        Error::at(ErrorKind::Assert, msg, self.span.start as usize, self.src)
    }

    fn check_node(
        &mut self,
        node: &mut Node,
        inherited: Option<&TypeExpr>,
        open: bool,
    ) -> Result<(), Error> {
        let saved = self.span;
        self.span = node.span;
        let result = self.check_inner(node, inherited, open);
        let out = match result {
            Err(e) if e.kind == ErrorKind::Type && self.cfg.warn_only && !self.checking_ensure => {
                self.warnings
                    .push(Warning::at(e.message, node.span.start as usize, self.src));
                let sp = node.span;
                *node = Node::new(NodeKind::Unloaded, sp);
                Ok(())
            }
            other => other,
        };
        self.span = saved;
        out
    }

    fn check_inner(
        &mut self,
        node: &mut Node,
        inherited: Option<&TypeExpr>,
        open: bool,
    ) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::Unloaded) {
            return Ok(());
        }
        if node.ty.is_none() {
            if let Some(t) = inherited {
                node.ty = Some(t.clone());
            }
        }
        if let Some(ty) = node.ty.clone() {
            let expanded_for_shape = self.expand(&ty)?;
            if let Some(se) = structural_elem(&expanded_for_shape) {
                if let Some(brc) = node.elem_ty.clone() {
                    if self.expand(&se)? != self.expand(&brc)? {
                        return Err(self.terr("BRC の型とコンテナの型が矛盾"));
                    }
                }
            }
            let expanded = expanded_for_shape;
            self.audit(&expanded)?;
            if self.is_uninhabited(&expanded)? {
                return Err(self.terr("矛盾した型です"));
            }
            self.apply(node, &expanded)?;
        } else if self.needs_type(node) && !open {
            return Err(self.terr("厳格モードでは型が必要です"));
        } else {
            let elem = node.elem_ty.clone();
            self.walk(node, elem, open)?;
        }
        self.check_env_and_unit(node)?;
        self.finish(node)
    }

    fn needs_type(&self, node: &Node) -> bool {
        if !self.cfg.strict {
            return false;
        }
        match &node.kind {
            NodeKind::Null => self.cfg.require_explicit_null,
            NodeKind::Bool(_)
            | NodeKind::Int(_)
            | NodeKind::Dec(_)
            | NodeKind::FloatSpecial { .. }
            | NodeKind::Str(_)
            | NodeKind::Env { .. } => true,
            NodeKind::Array(_) | NodeKind::Object(_) => {
                self.cfg.require_container_types
                    && !node.container.derct
                    && !node.container.synthetic
            }
            NodeKind::Unloaded => false,
        }
    }

    fn walk(&mut self, node: &mut Node, inherit: Option<TypeExpr>, open: bool) -> Result<(), Error> {
        match &node.kind {
            NodeKind::Array(_) => self.apply_elems(node, inherit, None, open),
            NodeKind::Object(_) => self.apply_fields(node, inherit, None, open),
            _ => Ok(()),
        }
    }

    fn finish(&self, node: &Node) -> Result<(), Error> {
        if node.container.closed {
            let elems: Vec<&Node> = match &node.kind {
                NodeKind::Array(xs) => xs.iter().collect(),
                NodeKind::Object(es) => es.iter().map(|(_, v)| v).collect(),
                _ => Vec::new(),
            };
            for c in elems {
                match &c.ty {
                    None => {
                        return Err(self.terr("閉じたコンテナでは要素に具体的な型が必要です"));
                    }
                    Some(t) => {
                        if matches!(t.simple_name(), Some("any") | Some("unknown")) {
                            return Err(self.terr("閉じたコンテナでは any を使えません"));
                        }
                    }
                }
            }
        }
        if node.container.unique {
            self.unique_values(node)?;
        }
        if let Some(dir) = node.container.sorted {
            self.sorted_values(node, dir)?;
        }
        self.run_asserts(node)
    }

    fn expand(&self, ty: &TypeExpr) -> Result<TypeExpr, Error> {
        let mut stack = Vec::new();
        self.expand_in(ty, &mut stack)
    }

    fn expand_in(&self, ty: &TypeExpr, stack: &mut Vec<String>) -> Result<TypeExpr, Error> {
        match ty {
            TypeExpr::Name { name, args } => {
                if let Some(body) = self.aliases.get(name) {
                    if !args.is_empty() {
                        return Err(self.terr("別名に型引数は付けられません"));
                    }
                    if stack.iter().any(|s| s == name) {
                        return Err(self.terr("型の別名が循環しています"));
                    }
                    if stack.len() >= 64 {
                        return Err(self.terr("型の別名が深すぎます"));
                    }
                    stack.push(name.clone());
                    let out = self.expand_in(body, stack)?;
                    stack.pop();
                    return Ok(out);
                }
                let mut new_args = Vec::with_capacity(args.len());
                for a in args {
                    new_args.push(self.expand_arg(a, stack)?);
                }
                Ok(TypeExpr::Name {
                    name: name.clone(),
                    args: new_args,
                })
            }
            TypeExpr::Optional(t) => Ok(TypeExpr::Optional(Box::new(self.expand_in(t, stack)?))),
            TypeExpr::And(xs) => Ok(TypeExpr::And(self.expand_list(xs, stack)?)),
            TypeExpr::Or(xs) => Ok(TypeExpr::Or(self.expand_list(xs, stack)?)),
        }
    }

    fn expand_list(&self, xs: &[TypeExpr], stack: &mut Vec<String>) -> Result<Vec<TypeExpr>, Error> {
        let mut out = Vec::with_capacity(xs.len());
        for x in xs {
            out.push(self.expand_in(x, stack)?);
        }
        Ok(out)
    }

    fn expand_arg(&self, arg: &TypeArg, stack: &mut Vec<String>) -> Result<TypeArg, Error> {
        Ok(match arg {
            TypeArg::Type(t) => TypeArg::Type(self.expand_in(t, stack)?),
            TypeArg::List(xs) => {
                let mut ys = Vec::with_capacity(xs.len());
                for x in xs {
                    ys.push(self.expand_arg(x, stack)?);
                }
                TypeArg::List(ys)
            }
            other => other.clone(),
        })
    }

    fn audit(&self, ty: &TypeExpr) -> Result<(), Error> {
        match ty {
            TypeExpr::Name { name, args } => {
                let profile = self.classify(name, args)?;
                if !self.cfg.profile.allows(profile) {
                    return Err(self.terr(format!(
                        "プロファイル {} では型 {name} を使えません",
                        self.cfg.profile.label()
                    )));
                }
                if args_are_types(name) {
                    for a in args {
                        if let TypeArg::Type(t) = a {
                            self.audit(t)?;
                        }
                        if let TypeArg::List(xs) = a {
                            for x in xs {
                                if let TypeArg::Type(t) = x {
                                    self.audit(t)?;
                                }
                            }
                        }
                    }
                }
                Ok(())
            }
            TypeExpr::Optional(t) => self.audit(t),
            TypeExpr::And(xs) | TypeExpr::Or(xs) => {
                for x in xs {
                    self.audit(x)?;
                }
                Ok(())
            }
        }
    }

    fn classify(&self, name: &str, args: &[TypeArg]) -> Result<Profile, Error> {
        if crate::ext::has_type(name) {
            return Ok(Profile::Full);
        }
        if let Some(spec) = parse_int_name(name) {
            return Ok(int_profile(&spec));
        }
        if float_spec(name).is_some() {
            return Ok(float_profile(name));
        }
        if decimal_prec(name).is_some() {
            return Ok(Profile::Full);
        }
        if text::known_string_type(name) {
            return Ok(if text::string_profile_core(name) {
                Profile::Core
            } else {
                Profile::Full
            });
        }
        let profile = match name {
            "bool" | "tristate" | "null" | "void" | "never" | "any" | "unknown" | "option"
            | "range" | "len" | "enum" => Profile::Core,
            "unit" => {
                if args.is_empty() {
                    Profile::Core
                } else {
                    Profile::Full
                }
            }
            "secret" | "tainted" | "encrypted" | "signed" => Profile::Sec,
            "matrix" | "tensor" | "sparse_coo" | "complex" | "complex64" | "complex128"
            | "quaternion" | "dual" => Profile::Ml,
            "array" | "fixed_array" | "set" | "tuple" | "map" | "ordered_map" | "dict_encoded"
            | "object" | "bytes" | "byte" | "bitint" | "ubitint" | "bitfield" | "flags"
            | "fixed" | "result" | "union" | "json_patch" | "brand" | "byte_len" | "const"
            | "match" | "starts_with" | "ends_with" | "contains" | "multiple_of" | "positive"
            | "negative" | "non_negative" | "finite" | "even" | "odd" | "unique" | "sorted"
            | "contains_elem" | "port" | "timestamp_s" | "timestamp_ms" | "timestamp_us"
            | "timestamp_ns" | "geopoint" | "geojson_point" | "geojson_polygon"
            | "geojson_feature" | "color_rgb" | "color_rgba" | "color_hsl" | "color_oklch"
            | "currency" | "snowflake_id" | "minkey" | "maxkey" | "hlc_timestamp"
            | "vector_clock" | "g_counter" | "pn_counter" | "lww_register"
            | "lat" | "lon" | "probability" | "logprob" | "embedding" | "money"
            | "basis_points" | "isin" | "lei" | "bic_swift" | "dicom_uid" | "bio_signal"
            | "unit_vec3" | "color_srgb" | "color_linear" | "smpte_timecode" | "rational_fps"
            | "interval" | "measurement" | "angle_rad" | "angle_deg" | "ed25519_pubkey"
            | "ed25519_sig" | "merkle_root" | "trace_id" | "span_id" | "nf4" | "int2"
            | "ternary" | "roaring_bitmap" | "bit_vec" | "sparse_csr" => Profile::Full,
            _ => return Err(self.terr(format!("未知の型です: {name}"))),
        };
        Ok(profile)
    }

    fn note_meta(&self, node: &mut Node, ty: &TypeExpr) {
        match ty {
            TypeExpr::Name { name, .. } => {
                if name == "secret" {
                    node.mods.secret = true;
                }
                if name == "tainted" {
                    node.mods.tainted = true;
                }
            }
            TypeExpr::Optional(t) => self.note_meta(node, t),
            TypeExpr::And(xs) | TypeExpr::Or(xs) => {
                for x in xs {
                    self.note_meta(node, x);
                }
            }
        }
    }

    fn apply(&mut self, node: &mut Node, ty: &TypeExpr) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::Unloaded) {
            return Ok(());
        }
        if matches!(node.kind, NodeKind::Env { .. }) {
            self.note_meta(node, ty);
            return Ok(());
        }
        self.note_meta(node, ty);
        self.audit(ty)?;
        if matches!(node.kind, NodeKind::Null) && node.typed_null {
            return Ok(());
        }
        match ty {
            TypeExpr::Optional(inner) => {
                if matches!(node.kind, NodeKind::Null) {
                    Ok(())
                } else {
                    self.apply(node, inner)
                }
            }
            TypeExpr::And(xs) => {
                for x in xs {
                    self.apply(node, x)?;
                }
                Ok(())
            }
            TypeExpr::Or(xs) => {
                let snap_k = node.kind.clone();
                let snap_m = node.mods.clone();
                let mut last = None;
                for x in xs {
                    node.kind = snap_k.clone();
                    node.mods = snap_m.clone();
                    match self.apply(node, x) {
                        Ok(()) => return Ok(()),
                        Err(e) => last = Some(e),
                    }
                }
                node.kind = snap_k;
                node.mods = snap_m;
                Err(last.unwrap_or_else(|| self.terr("どの型にも合いません")))
            }
            TypeExpr::Name { name, args } => self.apply_name(node, name, args),
        }
    }

    fn apply_name(&mut self, node: &mut Node, name: &str, args: &[TypeArg]) -> Result<(), Error> {
        if let Some(r) = crate::ext::try_type(name, node) {
            return r;
        }
        if let Some(spec) = parse_int_name(name) {
            if !args.is_empty() {
                return Err(self.terr("この整数型に引数は不要です"));
            }
            return self.apply_int(node, name, spec);
        }
        if let Some(spec) = float_spec(name) {
            return self.apply_float(node, spec, has_flag(args, "sat"));
        }
        if let Some(prec) = decimal_prec(name) {
            return self.apply_decimal(node, prec);
        }
        if text::known_string_type(name) {
            return self.apply_text(node, name);
        }
        match name {
            "bool" => self.require_bool(node),
            "tristate" => match node.kind {
                NodeKind::Bool(_) | NodeKind::Null => Ok(()),
                _ => Err(self.terr("真偽値または null が必要です")),
            },
            "null" | "void" => self.require_null(node),
            "unit" => {
                if args.is_empty() {
                    self.require_null(node)
                } else {
                    let u = code_arg(args).ok_or_else(|| self.terr("単位が必要です"))?;
                    if !known_unit(&u) {
                        return Err(self.terr("未知の単位です"));
                    }
                    self.require_number(node)
                }
            }
            "never" => Err(self.terr("値を持てない型です")),
            "any" | "unknown" => self.walk(node, None, true),
            "option" => {
                if matches!(node.kind, NodeKind::Null) {
                    return Ok(());
                }
                let Some(inner) = first_type(args) else {
                    return Err(self.terr("option には中の型が必要です"));
                };
                self.apply(node, &inner)
            }
            "secret" => {
                node.mods.secret = true;
                self.apply_wrapped(node, args)
            }
            "tainted" => {
                node.mods.tainted = true;
                self.apply_wrapped(node, args)
            }
            "encrypted" | "signed" | "brand" => self.apply_wrapped(node, args),
            "byte" => self.apply_byte(node),
            "bytes" => self.apply_bytes(node),
            "port" => self.apply_port(node),
            "bitint" => self.apply_bitint(node, args, true),
            "ubitint" => self.apply_bitint(node, args, false),
            "bitfield" => self.apply_bitint(node, args, false),
            "flags" => self.apply_flags(node, args),
            "fixed" => self.apply_fixed(node, args),
            "array" => {
                let elem = first_type(args).or_else(|| node.elem_ty.clone());
                self.apply_elems(node, elem, None, false)
            }
            "set" => {
                let elem = first_type(args).or_else(|| node.elem_ty.clone());
                self.apply_elems(node, elem, None, false)?;
                self.unique_values(node)
            }
            "fixed_array" => {
                let elem = first_type(args).or_else(|| node.elem_ty.clone());
                let n = arg_at_u64(args, 1).ok_or_else(|| self.terr("固定配列の長さが必要です"))?;
                self.apply_elems(node, elem, Some(n as usize), false)
            }
            "tuple" => self.apply_tuple(node, args),
            "map" | "ordered_map" | "dict_encoded" => self.apply_map(node, args),
            "object" => {
                if !matches!(node.kind, NodeKind::Object(_)) {
                    return Err(self.terr("オブジェクトが必要です"));
                }
                self.walk(node, None, false)
            }
            "result" => self.apply_result(node, args),
            "union" => {
                let parts = type_list(args);
                if parts.is_empty() {
                    return Err(self.terr("union には型が必要です"));
                }
                self.apply(node, &TypeExpr::Or(parts))
            }
            "json_patch" => self.apply_patch(node),
            "matrix" => self.apply_matrix(node, args),
            "tensor" => self.apply_tensor(node, args),
            "sparse_coo" => self.apply_sparse(node),
            "complex" | "complex64" => {
                self.apply_components(node, 2, float_spec("f32"))
            }
            "complex128" => self.apply_components(node, 2, float_spec("f64")),
            "quaternion" => self.apply_components(node, 4, float_spec("f64")),
            "dual" => self.apply_components(node, 2, float_spec("f64")),
            "geopoint" => self.apply_geopoint(node),
            "geojson_point" => self.apply_geojson(node, "Point"),
            "geojson_polygon" => self.apply_geojson(node, "Polygon"),
            "geojson_feature" => self.apply_geojson(node, "Feature"),
            "color_rgb" => self.apply_color_chan(node, 3, true),
            "color_rgba" => self.apply_color_chan(node, 4, true),
            "color_hsl" | "color_oklch" => self.apply_color_chan(node, 3, false),
            "currency" => {
                let code = code_arg(args).ok_or_else(|| self.terr("通貨コードが必要です"))?;
                if !is_iso4217(&code) {
                    return Err(self.terr("通貨コードが不正です"));
                }
                self.require_number(node)
            }
            "timestamp_s" | "timestamp_ms" | "timestamp_us" | "timestamp_ns" => {
                self.apply_timestamp(node)
            }
            "snowflake_id" => self.apply_snowflake(node),
            "minkey" | "maxkey" => match &node.kind {
                NodeKind::Array(_) | NodeKind::Object(_) => {
                    Err(self.terr("スカラーが必要です"))
                }
                _ => Ok(()),
            },
            "hlc_timestamp" => self.apply_hlc(node),
            "vector_clock" | "g_counter" => self.apply_counter_map(node, true),
            "pn_counter" => self.apply_counter_map(node, false),
            "lww_register" => self.apply_lww(node),
            "range" => self.apply_range(node, args),
            "len" => self.apply_len(node, args, false),
            "byte_len" => self.apply_len(node, args, true),
            "enum" => self.apply_enum(node, args),
            "const" => {
                let Some(arg) = args.first() else {
                    return Err(self.terr("const には値が必要です"));
                };
                if lit_eq(node, arg) {
                    Ok(())
                } else {
                    Err(self.terr("const の値と一致しません"))
                }
            }
            "match" => self.apply_match(node, args),
            "starts_with" => self.apply_affix(node, args, Affix::Start),
            "ends_with" => self.apply_affix(node, args, Affix::End),
            "contains" => self.apply_affix(node, args, Affix::Contains),
            "multiple_of" => self.apply_multiple(node, args),
            "positive" => self.apply_sign(node, Sign::Pos),
            "negative" => self.apply_sign(node, Sign::Neg),
            "non_negative" => self.apply_sign(node, Sign::NonNeg),
            "finite" => {
                if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
                    return Err(self.terr("有限の数が必要です"));
                }
                self.require_number(node)
            }
            "even" => self.apply_parity(node, true),
            "odd" => self.apply_parity(node, false),
            "unique" => self.unique_values(node),
            "sorted" => self.sorted_values(node, dir_arg(args)),
            "contains_elem" => self.apply_contains_elem(node, args),
            "lat" => self.apply_bound_num(node, -90, 90),
            "lon" => self.apply_bound_num(node, -180, 180),
            "probability" => self.apply_bound_num(node, 0, 1),
            "logprob" => {
                self.require_number(node)?;
                if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
                    return Err(self.terr("有限の数が必要です"));
                }
                let d = self.as_dec(node)?;
                if d.cmp_num(&Decimal::from_i64(0)) == Ordering::Greater {
                    return Err(self.terr("logprob は 0 以下です"));
                }
                Ok(())
            }
            "basis_points" => self.apply_int_range(node, 0, 10_000),
            "angle_deg" => self.apply_bound_num(node, -360, 360),
            "angle_rad" => self.require_number(node),
            "nf4" | "int2" | "ternary" => self.apply_quant(node, name),
            "isin" | "lei" | "bic_swift" | "dicom_uid" | "smpte_timecode" | "rational_fps"
            | "ed25519_pubkey" | "ed25519_sig" | "merkle_root" | "trace_id" | "span_id" => {
                self.apply_coded_str(node, name)
            }
            "money" => self.apply_money(node, args),
            "embedding" => self.apply_embedding(node, args),
            "unit_vec3" => self.apply_unit_vec3(node),
            "color_srgb" | "color_linear" => self.apply_color_chan(node, 3, false),
            "interval" => self.apply_interval_ty(node),
            "measurement" => self.apply_measurement(node),
            "bio_signal" => self.apply_bio_signal(node),
            "roaring_bitmap" | "bit_vec" => self.apply_bits(node, name, args),
            "sparse_csr" => self.apply_sparse_csr(node),
            other => Err(self.terr(format!("未知の型です: {other}"))),
        }
    }

    fn apply_bound_num(&mut self, node: &Node, lo: i64, hi: i64) -> Result<(), Error> {
        self.require_number(node)?;
        let d = self.as_dec(node)?;
        if d.cmp_num(&Decimal::from_i64(lo)) == Ordering::Less
            || d.cmp_num(&Decimal::from_i64(hi)) == Ordering::Greater
        {
            return Err(self.terr("範囲外です"));
        }
        Ok(())
    }

    fn apply_int_range(&mut self, node: &Node, lo: i64, hi: i64) -> Result<(), Error> {
        let Some(n) = node.as_i64() else {
            return Err(self.terr("整数が必要です"));
        };
        if n < lo || n > hi {
            return Err(self.terr("範囲外です"));
        }
        Ok(())
    }

    fn apply_quant(&mut self, node: &Node, name: &str) -> Result<(), Error> {
        self.require_number(node)?;
        let d = self.as_dec(node)?;
        let ok = match name {
            "ternary" => [-1i64, 0, 1].iter().any(|v| {
                d.cmp_num(&Decimal::from_i64(*v)) == Ordering::Equal
            }),
            "int2" => d.to_int().ok().flatten().and_then(|n| n.to_i64()).is_some_and(|n| (-2..=1).contains(&n)),
            _ => true,
        };
        if ok { Ok(()) } else { Err(self.terr("量子化の値域外です")) }
    }

    fn apply_coded_str(&mut self, node: &Node, name: &str) -> Result<(), Error> {
        let Some(s) = node.as_str() else {
            return Err(self.terr("文字列が必要です"));
        };
        let ok = match name {
            "isin" => s.len() == 12 && s.bytes().all(|b| b.is_ascii_alphanumeric()),
            "lei" => s.len() == 20 && s.bytes().all(|b| b.is_ascii_alphanumeric()),
            "bic_swift" => matches!(s.len(), 8 | 11) && s.bytes().all(|b| b.is_ascii_alphanumeric()),
            "dicom_uid" => !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'.') && !s.starts_with('.') && !s.ends_with('.'),
            "smpte_timecode" => s.len() == 11 && s.as_bytes()[2] == b':' && s.as_bytes()[5] == b':' && matches!(s.as_bytes()[8], b':' | b';'),
            "rational_fps" => s.split_once('/').is_some_and(|(a, b)| a.parse::<u32>().is_ok() && b.parse::<u32>().ok().is_some_and(|n| n > 0)),
            "ed25519_pubkey" => s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "ed25519_sig" => s.len() == 128 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "merkle_root" => s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "trace_id" => s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            "span_id" => s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()),
            _ => false,
        };
        if ok { Ok(()) } else { Err(self.terr("形式が型に合いません")) }
    }

    fn apply_money(&mut self, node: &Node, args: &[TypeArg]) -> Result<(), Error> {
        let code = code_arg(args).ok_or_else(|| self.terr("通貨コードが必要です"))?;
        if !is_iso4217(&code) {
            return Err(self.terr("通貨コードが不正です"));
        }
        self.require_number(node)
    }

    fn apply_embedding(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let dim = arg_at_u64(args, 1).ok_or_else(|| self.terr("embedding の次元が必要です"))? as usize;
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("配列が必要です"));
        };
        if xs.len() != dim {
            return Err(self.terr("embedding の次元が違います"));
        }
        let elem = first_type(args);
        self.apply_elems(node, elem, Some(dim), false)
    }

    fn apply_unit_vec3(&mut self, node: &Node) -> Result<(), Error> {
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("配列が必要です"));
        };
        if xs.len() != 3 {
            return Err(self.terr("unit_vec3 は 3 要素です"));
        }
        let mut sum = 0.0;
        for x in xs {
            let Some(v) = x.as_f64().or_else(|| x.as_i64().map(|n| n as f64)) else {
                return Err(self.terr("数値が必要です"));
            };
            sum += v * v;
        }
        if (sum.sqrt() - 1.0).abs() > 1e-6 {
            return Err(self.terr("単位ベクトルではありません"));
        }
        Ok(())
    }

    fn apply_interval_ty(&mut self, node: &Node) -> Result<(), Error> {
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("区間は配列です"));
        };
        if xs.len() != 2 {
            return Err(self.terr("区間は 2 要素です"));
        }
        let a = self.as_dec(&xs[0])?;
        let b = self.as_dec(&xs[1])?;
        if a.cmp_num(&b) == Ordering::Greater {
            return Err(self.terr("区間の下限が上限を超えています"));
        }
        Ok(())
    }

    fn apply_measurement(&mut self, node: &Node) -> Result<(), Error> {
        match &node.kind {
            NodeKind::Array(xs) if xs.len() == 2 => {
                self.require_number(&xs[0])?;
                self.require_number(&xs[1])
            }
            NodeKind::Object(_) => Ok(()),
            _ => Err(self.terr("measurement は値と誤差です")),
        }
    }

    fn apply_bio_signal(&mut self, node: &Node) -> Result<(), Error> {
        let NodeKind::Array(_) = &node.kind else {
            return Err(self.terr("波形は配列です"));
        };
        Ok(())
    }

    fn apply_bits(&mut self, node: &Node, name: &str, args: &[TypeArg]) -> Result<(), Error> {
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("配列が必要です"));
        };
        if name == "bit_vec" {
            let n = arg_at_u64(args, 0).ok_or_else(|| self.terr("bit_vec の長さが必要です"))? as usize;
            if xs.len() != n {
                return Err(self.terr("bit_vec の長さが違います"));
            }
        }
        for x in xs {
            match x.as_i64() {
                Some(0 | 1) => {}
                _ => return Err(self.terr("ビットは 0 か 1 です")),
            }
        }
        Ok(())
    }

    fn apply_sparse_csr(&mut self, node: &Node) -> Result<(), Error> {
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("CSR はオブジェクトです"));
        };
        for key in ["indptr", "indices", "data"] {
            if !es.iter().any(|(k, v)| k == key && matches!(v.kind, NodeKind::Array(_))) {
                return Err(self.terr("CSR には indptr / indices / data が必要です"));
            }
        }
        Ok(())
    }

    fn check_env_and_unit(&mut self, node: &mut Node) -> Result<(), Error> {
        if let NodeKind::Env { default, .. } = &mut node.kind {
            if let (Some(def), Some(ty)) = (default.as_mut(), node.ty.clone()) {
                self.apply(def, &ty)?;
            }
        }
        if let Some(unit) = node.unit.clone() {
            let Some(dim) = crate::data::unit_dimension(&unit) else {
                return Err(self.terr("未知の単位です"));
            };
            if let Some(want) = unit_from_type(node.ty.as_ref()) {
                let Some(want_dim) = crate::data::unit_dimension(&want) else {
                    return Err(self.terr("未知の単位です"));
                };
                if dim != want_dim {
                    return Err(self.terr("単位の次元が一致しません"));
                }
            }
        } else if self.cfg.units_strict
            && matches!(node.kind, NodeKind::Int(_) | NodeKind::Dec(_))
        {
            return Err(self.terr("単位のない数値は拒否されます"));
        }
        Ok(())
    }

    fn apply_wrapped(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        if let Some(inner) = first_type(args) {
            self.apply(node, &inner)
        } else {
            self.walk(node, None, true)
        }
    }

    fn apply_int(&mut self, node: &mut Node, name: &str, spec: IntSpec) -> Result<(), Error> {
        if spec.big {
            let n = self.as_int(node)?;
            if spec.flavor == Flavor::NonZero && n.is_zero() {
                return Err(self.terr("0 は許可されません"));
            }
            if !spec.signed && n.is_neg() {
                return Err(self.terr("負の値は符号なし型へ拡張できません"));
            }
            node.kind = NodeKind::Int(n);
            return Ok(());
        }
        let bits = if spec.arch {
            self.cfg.target_arch.ptr_bits()
        } else {
            spec.bits
        };
        let mut n = self.as_int(node)?;
        if spec.flavor == Flavor::NonZero && n.is_zero() {
            return Err(self.terr("0 は許可されません"));
        }
        let fits = if spec.signed {
            n.fits_signed(bits)
        } else {
            n.fits_unsigned(bits)
        };
        if !fits {
            if !spec.signed && n.is_neg() && self.cfg.overflow == Overflow::Promote {
                return Err(self.terr("負の値は符号なし型へ拡張できません"));
            }
            match self.cfg.overflow {
                Overflow::Reject => return Err(self.terr("型の範囲外です")),
                Overflow::Clamp => {
                    n = n
                        .clamp_width(bits, spec.signed)
                        .map_err(|_| self.terr("型の範囲外です"))?;
                }
                Overflow::Wrap => {
                    n = n
                        .wrap_width(bits, spec.signed)
                        .map_err(|_| self.terr("型の範囲外です"))?;
                }
                Overflow::Promote => {
                    for w in [8, 16, 24, 32, 48, 64, 128, 256, 512] {
                        if w <= bits {
                            continue;
                        }
                        let ok = if spec.signed {
                            n.fits_signed(w)
                        } else {
                            n.fits_unsigned(w)
                        };
                        if ok {
                            self.retarget(node, name, replace_width(name, w));
                            node.kind = NodeKind::Int(n);
                            return Ok(());
                        }
                    }
                    if !spec.signed && n.is_neg() {
                        return Err(self.terr("負の値は符号なし型へ拡張できません"));
                    }
                    let wide = if unsigned_name(name) {
                        "ubigint"
                    } else {
                        "bigint"
                    };
                    self.retarget(node, name, wide.to_string());
                    node.kind = NodeKind::Int(n);
                    return Ok(());
                }
            }
        }
        node.kind = NodeKind::Int(n);
        Ok(())
    }

    fn retarget(&self, node: &mut Node, from: &str, to: String) {
        match node.ty.as_mut() {
            Some(TypeExpr::Name { name, args }) if name == from && args.is_empty() => {
                *name = to;
            }
            _ => node.ty = Some(TypeExpr::name(to)),
        }
    }

    fn apply_bitint(&mut self, node: &mut Node, args: &[TypeArg], signed: bool) -> Result<(), Error> {
        let n = arg_at_u64(args, 0).ok_or_else(|| self.terr("ビット幅が必要です"))?;
        if !(1..=65535).contains(&n) {
            return Err(self.terr("ビット幅が範囲外です"));
        }
        let spec = IntSpec {
            bits: n as u32,
            signed,
            flavor: Flavor::Plain,
            big: false,
            arch: false,
        };
        let label = if signed { "bitint" } else { "ubitint" };
        self.apply_int(node, label, spec)
    }

    fn apply_float(&mut self, node: &mut Node, spec: FSpec, sat: bool) -> Result<(), Error> {
        if let NodeKind::FloatSpecial { nan, neg } = node.kind {
            if spec.finite_only || spec.positive || (nan && !self.cfg.nan) || (!nan && !self.cfg.inf)
            {
                return Err(self.terr("有限の数が必要です"));
            }
            let _ = neg;
            return Ok(());
        }
        let dec = self.as_dec(node)?;
        if spec.positive && (dec.is_negative() || dec.is_zero()) {
            return Err(self.terr("この型は正の数が必要です"));
        }
        if dec.is_zero() {
            return Ok(());
        }
        let max = Decimal::from_parts(false, spec.max_digits, spec.max_exp)
            .unwrap_or_else(|_| Decimal::zero());
        if dec.cmp_abs(&max) == Ordering::Greater {
            if sat {
                node.kind = NodeKind::Dec(max.with_neg(dec.is_negative()));
                return Ok(());
            }
            return Err(self.terr("浮動小数の範囲を超えています"));
        }
        let inexact =
            dec.sig_digits() > spec.digits && !dec.fits_binary(spec.mant, spec.emin, spec.emax);
        if inexact {
            if self.cfg.rounding == Rounding::Reject {
                return Err(self.terr("型より細かい小数です"));
            }
            let rounded = round_sig(&dec, spec.digits, self.cfg.rounding)
                .map_err(|_| self.terr("型より細かい小数です"))?;
            if rounded.cmp_abs(&max) == Ordering::Greater {
                return Err(self.terr("浮動小数の範囲を超えています"));
            }
            node.kind = NodeKind::Dec(rounded);
        }
        Ok(())
    }

    fn apply_decimal(&mut self, node: &mut Node, prec: u32) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
            return Err(self.terr("有限の十進数が必要です"));
        }
        let dec = self.as_dec(node)?;
        if prec != u32::MAX && dec.coef_digits() > prec {
            return Err(self.terr("十進の精度を超えています"));
        }
        if !matches!(node.kind, NodeKind::Dec(_)) {
            node.kind = NodeKind::Dec(dec);
        }
        Ok(())
    }

    fn apply_fixed(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let bits = arg_at_u64(args, 0).ok_or_else(|| self.terr("fixed の幅が必要です"))?;
        let frac = arg_at_u64(args, 1).ok_or_else(|| self.terr("fixed の小数ビットが必要です"))?;
        if !(1..=65535).contains(&bits) || frac > bits {
            return Err(self.terr("fixed のパラメータが不正です"));
        }
        let dec = self.as_dec(node)?;
        let scaled = fixed_scaled(&dec, frac as u32).map_err(|_| self.terr("fixed に収まらない小数です"))?;
        let fits = scaled.fits_signed(bits as u32);
        if !fits {
            return Err(self.terr("型の範囲外です"));
        }
        Ok(())
    }

    fn apply_text(&mut self, node: &mut Node, name: &str) -> Result<(), Error> {
        let Some(s) = node.as_str() else {
            return Err(self.terr("文字列が必要です"));
        };
        check_string(name, s).map_err(|m| self.terr(m))
    }

    fn apply_byte(&mut self, node: &mut Node) -> Result<(), Error> {
        let n = self.as_int(node)?;
        if n.is_neg() || n.cmp(&BigInt::from_u64(255)) == Ordering::Greater {
            return Err(self.terr("バイトの範囲外です"));
        }
        node.kind = NodeKind::Int(n);
        Ok(())
    }

    fn apply_port(&mut self, node: &mut Node) -> Result<(), Error> {
        let n = self.as_int(node)?;
        if n.is_neg() || n.cmp(&BigInt::from_u64(65535)) == Ordering::Greater {
            return Err(self.terr("ポートが範囲外です"));
        }
        node.kind = NodeKind::Int(n);
        Ok(())
    }

    fn apply_timestamp(&mut self, node: &mut Node) -> Result<(), Error> {
        let n = self.as_int(node)?;
        if n.to_i128().is_none() {
            return Err(self.terr("時刻が範囲外です"));
        }
        node.kind = NodeKind::Int(n);
        Ok(())
    }

    fn apply_snowflake(&mut self, node: &mut Node) -> Result<(), Error> {
        match &node.kind {
            NodeKind::Int(n) if !n.is_neg() => Ok(()),
            NodeKind::Str(s)
                if !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit()) =>
            {
                Ok(())
            }
            _ => Err(self.terr("snowflake の形式ではありません")),
        }
    }

    fn apply_bytes(&mut self, node: &mut Node) -> Result<(), Error> {
        let xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        let mut failed = None;
        for c in &xs {
            if failed.is_some() {
                break;
            }
            match self.as_int(c) {
                Ok(n) if !n.is_neg() && n.cmp(&BigInt::from_u64(255)) != Ordering::Greater => {}
                Ok(_) => failed = Some(self.terr("バイトの範囲外です")),
                Err(e) => failed = Some(e),
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_flags(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let names: Vec<&str> = args
            .iter()
            .filter_map(|a| match a {
                TypeArg::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .collect();
        if !names.is_empty() && names.len() == args.len() {
            match &node.kind {
                NodeKind::Str(s) if names.contains(&s.as_str()) => return Ok(()),
                NodeKind::Array(xs)
                    if xs.iter().all(|n| n.as_str().is_some_and(|s| names.contains(&s))) =>
                {
                    return Ok(());
                }
                NodeKind::Int(n) if !n.is_neg() => return Ok(()),
                _ => return Err(self.terr("flags の値ではありません")),
            }
        }
        let n = self.as_int(node)?;
        if n.is_neg() {
            return Err(self.terr("flags は 0 以上です"));
        }
        node.kind = NodeKind::Int(n);
        Ok(())
    }

    fn apply_elems(
        &mut self,
        node: &mut Node,
        elem: Option<TypeExpr>,
        len: Option<usize>,
        open: bool,
    ) -> Result<(), Error> {
        let mut xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        if let Some(n) = len {
            if xs.len() != n {
                node.kind = NodeKind::Array(xs);
                return Err(self.terr("配列の長さが型と違います"));
            }
        }
        let mut failed = None;
        for c in xs.iter_mut() {
            if failed.is_some() {
                break;
            }
            if let Err(e) = self.check_child(c, elem.as_ref(), open) {
                if self.cfg.warn_only && e.kind == ErrorKind::Type && !self.checking_ensure {
                    self.warnings
                        .push(Warning::at(e.message, c.span.start as usize, self.src));
                    let sp = c.span;
                    *c = Node::new(NodeKind::Unloaded, sp);
                } else {
                    failed = Some(e);
                }
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn check_child(
        &mut self,
        c: &mut Node,
        elem: Option<&TypeExpr>,
        open: bool,
    ) -> Result<(), Error> {
        if let Some(t) = elem {
            if c.ty.is_some() {
                self.check_node(c, None, false)?;
                if matches!(c.kind, NodeKind::Unloaded) {
                    return Ok(());
                }
                self.ensure(c, t)
            } else {
                self.check_node(c, Some(t), false)
            }
        } else {
            self.check_node(c, None, open)
        }
    }

    fn ensure(&mut self, node: &mut Node, ty: &TypeExpr) -> Result<(), Error> {
        let prev = self.checking_ensure;
        self.checking_ensure = true;
        let mut clone = node.clone();
        clone.asserts.clear();
        let before = fingerprint(&clone);
        let result = self.apply(&mut clone, ty);
        self.checking_ensure = prev;
        match result {
            Err(e) => Err(e),
            Ok(()) => {
                if fingerprint(&clone) != before {
                    return Err(self.terr("要素がコンテナの型に合いません"));
                }
                if clone.mods.secret {
                    node.mods.secret = true;
                }
                if clone.mods.tainted {
                    node.mods.tainted = true;
                }
                Ok(())
            }
        }
    }

    fn apply_fields(
        &mut self,
        node: &mut Node,
        value_ty: Option<TypeExpr>,
        key_ty: Option<TypeExpr>,
        open: bool,
    ) -> Result<(), Error> {
        let mut es = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Object(es) => es,
            other => {
                node.kind = other;
                return Err(self.terr("オブジェクトが必要です"));
            }
        };
        let mut failed = None;
        for (k, v) in es.iter_mut() {
            if failed.is_some() {
                break;
            }
            if let Some(kt) = &key_ty {
                if let Err(e) = self.check_key(k, kt, v.span) {
                    failed = Some(e);
                    break;
                }
            }
            if let Err(e) = self.check_child(v, value_ty.as_ref(), open) {
                if self.cfg.warn_only && e.kind == ErrorKind::Type && !self.checking_ensure {
                    self.warnings
                        .push(Warning::at(e.message, v.span.start as usize, self.src));
                    let sp = v.span;
                    *v = Node::new(NodeKind::Unloaded, sp);
                } else {
                    failed = Some(e);
                }
            }
        }
        node.kind = NodeKind::Object(es);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn check_key(&mut self, key: &str, ty: &TypeExpr, span: Span) -> Result<(), Error> {
        let mut n = if prefers_number(ty) {
            if let Some(i) = parse_key_int(key) {
                Node::new(NodeKind::Int(i), span)
            } else {
                Node::new(NodeKind::Str(key.to_string()), span)
            }
        } else {
            Node::new(NodeKind::Str(key.to_string()), span)
        };
        let saved = self.span;
        self.span = span;
        let result = self.apply(&mut n, ty);
        self.span = saved;
        result
    }

    fn apply_tuple(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let types = type_list(args);
        if types.len() != args.len() {
            return Err(self.terr("タプルの引数が型ではありません"));
        }
        if let Some(brc) = node.elem_ty.clone() {
            let brc_e = self.expand(&brc)?;
            for t in &types {
                if self.expand(t)? != brc_e {
                    return Err(self.terr("BRC の型とコンテナの型が矛盾"));
                }
            }
        }
        let mut xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        if xs.len() != types.len() {
            node.kind = NodeKind::Array(xs);
            return Err(self.terr("タプルの長さが型と違います"));
        }
        let mut failed = None;
        for (c, t) in xs.iter_mut().zip(types.iter()) {
            if failed.is_some() {
                break;
            }
            if let Err(e) = self.check_child(c, Some(t), false) {
                failed = Some(e);
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_map(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let types = type_list(args);
        let (key_ty, val_ty) = if types.len() >= 2 {
            (Some(types[0].clone()), Some(types[1].clone()))
        } else {
            (None, types.into_iter().next())
        };
        let val = val_ty.or_else(|| node.elem_ty.clone());
        self.apply_fields(node, val, key_ty, false)
    }

    fn apply_result(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let types = type_list(args);
        let ok_ty = types.first().cloned();
        let err_ty = types.get(1).cloned();
        let mut es = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Object(es) => es,
            other => {
                node.kind = other;
                return Err(self.terr("オブジェクトが必要です"));
            }
        };
        let has_ok = es.iter().any(|(k, _)| k == "ok");
        let has_err = es.iter().any(|(k, _)| k == "err");
        let mut failed = if has_ok == has_err || es.len() != 1 {
            Some(self.terr("result は ok か err のどちらか一つです"))
        } else {
            None
        };
        if failed.is_none() {
            for (k, v) in es.iter_mut() {
                let ty = if k == "ok" { ok_ty.as_ref() } else { err_ty.as_ref() };
                if let Err(e) = self.check_child(v, ty, ty.is_none()) {
                    failed = Some(e);
                    break;
                }
            }
        }
        node.kind = NodeKind::Object(es);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_patch(&mut self, node: &mut Node) -> Result<(), Error> {
        let xs = match &node.kind {
            NodeKind::Array(xs) => xs,
            _ => return Err(self.terr("配列が必要です")),
        };
        for op in xs {
            let NodeKind::Object(es) = &op.kind else {
                return Err(self.terr("パッチ操作はオブジェクトです"));
            };
            let kind = es.iter().find(|(k, _)| k == "op").and_then(|(_, v)| v.as_str());
            if !matches!(
                kind,
                Some("add" | "remove" | "replace" | "move" | "copy" | "test")
            ) {
                return Err(self.terr("パッチの op が不正です"));
            }
        }
        self.walk(node, None, true)
    }

    fn apply_matrix(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let elem = first_type(args).or_else(|| node.elem_ty.clone());
        let dims: Vec<u64> = args.iter().filter_map(arg_u64).collect();
        let rows = dims.first().copied();
        let cols = dims.get(1).copied();
        let mut xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        let mut failed = None;
        if let Some(r) = rows {
            if xs.len() != r as usize {
                failed = Some(self.terr("行列の行数が違います"));
            }
        }
        let mut width = cols.map(|c| c as usize);
        if failed.is_none() {
            for row in xs.iter_mut() {
                if failed.is_some() {
                    break;
                }
                let mut cells = match std::mem::replace(&mut row.kind, NodeKind::Null) {
                    NodeKind::Array(c) => c,
                    other => {
                        row.kind = other;
                        failed = Some(self.terr("行列の行は配列です"));
                        break;
                    }
                };
                if let Some(w) = width {
                    if cells.len() != w {
                        row.kind = NodeKind::Array(cells);
                        failed = Some(self.terr("行列が長方形ではありません"));
                        break;
                    }
                } else {
                    width = Some(cells.len());
                }
                for c in cells.iter_mut() {
                    if failed.is_some() {
                        break;
                    }
                    let step = if let Some(t) = &elem {
                        self.check_child(c, Some(t), false)
                    } else if is_num_kind(&c.kind) {
                        Ok(())
                    } else {
                        Err(self.terr("行列の要素は数です"))
                    };
                    if let Err(e) = step {
                        failed = Some(e);
                    }
                }
                if !matches!(row.kind, NodeKind::Array(_)) {
                    row.kind = NodeKind::Array(cells);
                }
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_tensor(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let elem = first_type(args);
        let dims: Vec<u64> = args.iter().filter_map(arg_u64).collect();
        if dims.is_empty() {
            if !matches!(node.kind, NodeKind::Array(_)) {
                return Err(self.terr("配列が必要です"));
            }
            return Ok(());
        }
        self.check_shape(node, &dims, elem.as_ref(), 0)
    }

    fn check_shape(
        &mut self,
        node: &mut Node,
        dims: &[u64],
        elem: Option<&TypeExpr>,
        depth: usize,
    ) -> Result<(), Error> {
        if depth == dims.len() {
            return if let Some(t) = elem {
                self.check_child(node, Some(t), false)
            } else if is_num_kind(&node.kind) {
                Ok(())
            } else {
                Err(self.terr("テンソルの要素は数です"))
            };
        }
        let mut xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        let mut failed = if xs.len() != dims[depth] as usize {
            Some(self.terr("テンソルの形が違います"))
        } else {
            None
        };
        if failed.is_none() {
            for c in xs.iter_mut() {
                if failed.is_some() {
                    break;
                }
                if let Err(e) = self.check_shape(c, dims, elem, depth + 1) {
                    failed = Some(e);
                }
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_sparse(&mut self, node: &mut Node) -> Result<(), Error> {
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("オブジェクトが必要です"));
        };
        let values = es.iter().find(|(k, _)| k == "values").and_then(|(_, v)| match &v.kind {
            NodeKind::Array(xs) => Some(xs.len()),
            _ => None,
        });
        let Some(vn) = values else {
            return Err(self.terr("sparse_coo には values が必要です"));
        };
        let indices = es.iter().find(|(k, _)| k == "indices").and_then(|(_, v)| match &v.kind {
            NodeKind::Array(xs) => Some(xs.len()),
            _ => None,
        });
        if let Some(n) = indices {
            if n != vn {
                return Err(self.terr("indices と values の長さが違います"));
            }
            return Ok(());
        }
        let rows = es.iter().find(|(k, _)| k == "rows").and_then(|(_, v)| match &v.kind {
            NodeKind::Array(xs) => Some(xs.len()),
            _ => None,
        });
        let cols = es.iter().find(|(k, _)| k == "cols").and_then(|(_, v)| match &v.kind {
            NodeKind::Array(xs) => Some(xs.len()),
            _ => None,
        });
        if rows == Some(vn) && cols == Some(vn) {
            Ok(())
        } else {
            Err(self.terr("sparse_coo の形が不正です"))
        }
    }

    fn apply_components(
        &mut self,
        node: &mut Node,
        n: usize,
        spec: Option<FSpec>,
    ) -> Result<(), Error> {
        let mut xs = match std::mem::replace(&mut node.kind, NodeKind::Null) {
            NodeKind::Array(xs) => xs,
            other => {
                node.kind = other;
                return Err(self.terr("配列が必要です"));
            }
        };
        let mut failed = if xs.len() != n {
            Some(self.terr("成分の数が型と違います"))
        } else {
            None
        };
        if failed.is_none() {
            for c in xs.iter_mut() {
                if failed.is_some() {
                    break;
                }
                if c.ty.is_some() {
                    if let Err(e) = self.check_node(c, None, false) {
                        failed = Some(e);
                        continue;
                    }
                }
                if matches!(c.kind, NodeKind::Unloaded) {
                    continue;
                }
                let step = if let Some(spec) = spec {
                    self.apply_float(c, spec, false)
                } else if is_num_kind(&c.kind) {
                    Ok(())
                } else {
                    Err(self.terr("成分は数です"))
                };
                if let Err(e) = step {
                    failed = Some(e);
                }
            }
        }
        node.kind = NodeKind::Array(xs);
        match failed {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn apply_geopoint(&mut self, node: &mut Node) -> Result<(), Error> {
        if let NodeKind::Array(xs) = &node.kind {
            if xs.len() != 2 {
                return Err(self.terr("経緯度は 2 成分です"));
            }
            let lat = self.as_dec(&xs[0])?;
            let lon = self.as_dec(&xs[1])?;
            return latlon(&lat, &lon).map_err(|m| self.terr(m));
        }
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("経緯度が必要です"));
        };
        let lat = field_num(self, es, &["lat", "latitude"])?;
        let lon = field_num(self, es, &["lon", "lng", "longitude"])?;
        latlon(&lat, &lon).map_err(|m| self.terr(m))
    }

    fn apply_geojson(&mut self, node: &mut Node, expect: &str) -> Result<(), Error> {
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("オブジェクトが必要です"));
        };
        let kind = es.iter().find(|(k, _)| k == "type").and_then(|(_, v)| v.as_str());
        if kind != Some(expect) {
            return Err(self.terr("GeoJSON の type が違います"));
        }
        if expect == "Feature" {
            if !es.iter().any(|(k, _)| k == "geometry") {
                return Err(self.terr("Feature に geometry が必要です"));
            }
            return Ok(());
        }
        let coords = es.iter().find(|(k, _)| k == "coordinates");
        if coords.is_none() {
            return Err(self.terr("coordinates が必要です"));
        }
        Ok(())
    }

    fn apply_color_chan(&mut self, node: &mut Node, n: usize, bytes: bool) -> Result<(), Error> {
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("配列が必要です"));
        };
        if xs.len() != n {
            return Err(self.terr("色の成分数が違います"));
        }
        for c in xs {
            if bytes {
                let v = self.as_int(c)?;
                if v.is_neg() || v.cmp(&BigInt::from_u64(255)) == Ordering::Greater {
                    return Err(self.terr("色の成分が範囲外です"));
                }
            } else {
                self.as_dec(c)?;
            }
        }
        Ok(())
    }

    fn apply_hlc(&mut self, node: &mut Node) -> Result<(), Error> {
        self.walk(node, None, true)?;
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("オブジェクトが必要です"));
        };
        let wall = field_num(self, es, &["wall", "ts", "timestamp"])?;
        let _ = wall;
        let logical = es.iter().find(|(k, _)| k == "logical").map(|(_, v)| v);
        let Some(logical) = logical else {
            return Err(self.terr("hlc には logical が必要です"));
        };
        let n = self.as_int(logical)?;
        if n.is_neg() {
            return Err(self.terr("logical は 0 以上です"));
        }
        Ok(())
    }

    fn apply_counter_map(&mut self, node: &mut Node, non_neg: bool) -> Result<(), Error> {
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("オブジェクトが必要です"));
        };
        for (_, v) in es {
            match &v.kind {
                NodeKind::Int(n) => {
                    if non_neg && n.is_neg() {
                        return Err(self.terr("カウンタは 0 以上です"));
                    }
                }
                NodeKind::Object(inner) if !non_neg => {
                    for (_, c) in inner {
                        let n = self.as_int(c)?;
                        if n.is_neg() {
                            return Err(self.terr("カウンタは 0 以上です"));
                        }
                    }
                }
                _ => return Err(self.terr("カウンタの値が整数ではありません")),
            }
        }
        Ok(())
    }

    fn apply_lww(&mut self, node: &mut Node) -> Result<(), Error> {
        self.walk(node, None, true)?;
        let NodeKind::Object(es) = &node.kind else {
            return Err(self.terr("オブジェクトが必要です"));
        };
        if !es.iter().any(|(k, _)| k == "value") {
            return Err(self.terr("lww には value が必要です"));
        }
        if !es
            .iter()
            .any(|(k, _)| matches!(k.as_str(), "ts" | "timestamp" | "wall" | "time"))
        {
            return Err(self.terr("lww には時刻が必要です"));
        }
        Ok(())
    }

    fn apply_range(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let iv = range_view(args).ok_or_else(|| self.terr("range の引数が不正です"))?;
        if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
            return Err(self.terr("有限の数が必要です"));
        }
        let d = self.as_dec(node)?;
        if in_interval(&d, &iv) {
            Ok(())
        } else {
            Err(self.terr("型の範囲外です"))
        }
    }

    fn apply_len(&mut self, node: &mut Node, args: &[TypeArg], bytes: bool) -> Result<(), Error> {
        let Some((lo, hi)) = len_pair(args) else {
            return Err(self.terr("長さの引数が不正です"));
        };
        if lo > hi {
            return Err(self.terr("矛盾した型です"));
        }
        let n = if bytes {
            let Some(s) = node.as_str() else {
                return Err(self.terr("文字列が必要です"));
            };
            s.len() as u64
        } else {
            match &node.kind {
                NodeKind::Str(s) => s.chars().count() as u64,
                NodeKind::Array(xs) => xs.len() as u64,
                _ => return Err(self.terr("長さを測れる値が必要です")),
            }
        };
        if n < lo || n > hi {
            Err(self.terr("長さが範囲外です"))
        } else {
            Ok(())
        }
    }

    fn apply_enum(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        if args.is_empty() {
            return Err(self.terr("矛盾した型です"));
        }
        if args.iter().any(|a| lit_eq(node, a)) {
            Ok(())
        } else {
            Err(self.terr("列挙の値ではありません"))
        }
    }

    fn apply_match(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let pat = str_arg(args).ok_or_else(|| self.terr("正規表現が必要です"))?;
        let re = Regex::compile(&pat).map_err(|_| self.terr("正規表現が不正です"))?;
        let s = node.as_str().ok_or_else(|| self.terr("文字列が必要です"))?;
        if re.is_match(s) {
            Ok(())
        } else {
            Err(self.terr("正規表現に一致しません"))
        }
    }

    fn apply_affix(&mut self, node: &mut Node, args: &[TypeArg], kind: Affix) -> Result<(), Error> {
        let needle = str_arg(args).ok_or_else(|| self.terr("文字列引数が必要です"))?;
        let s = node.as_str().ok_or_else(|| self.terr("文字列が必要です"))?;
        let ok = match kind {
            Affix::Start => s.starts_with(&needle),
            Affix::End => s.ends_with(&needle),
            Affix::Contains => s.contains(&needle),
        };
        if ok {
            Ok(())
        } else {
            Err(self.terr("文字列の条件を満たしません"))
        }
    }

    fn apply_multiple(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let step = args
            .first()
            .and_then(arg_dec)
            .ok_or_else(|| self.terr("multiple_of の引数が不正です"))?;
        if step.is_zero() {
            return Err(self.terr("矛盾した型です"));
        }
        let v = self.as_dec(node)?;
        if is_multiple(&v, &step).unwrap_or(false) {
            Ok(())
        } else {
            Err(self.terr("倍数ではありません"))
        }
    }

    fn apply_sign(&mut self, node: &mut Node, sign: Sign) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
            return Err(self.terr("有限の数が必要です"));
        }
        let d = self.as_dec(node)?;
        let ok = match sign {
            Sign::Pos => d.cmp_num(&Decimal::zero()) == Ordering::Greater,
            Sign::Neg => d.is_negative(),
            Sign::NonNeg => !d.is_negative(),
        };
        if ok {
            Ok(())
        } else {
            Err(self.terr("符号の条件を満たしません"))
        }
    }

    fn apply_parity(&mut self, node: &mut Node, even: bool) -> Result<(), Error> {
        let n = self.as_int(node)?;
        let odd = n
            .rem_mag(&BigInt::from_u64(2))
            .map(|r| !r.is_zero())
            .unwrap_or(true);
        if odd == even {
            Err(self.terr("偶奇が違います"))
        } else {
            node.kind = NodeKind::Int(n);
            Ok(())
        }
    }

    fn apply_contains_elem(&mut self, node: &mut Node, args: &[TypeArg]) -> Result<(), Error> {
        let Some(t) = first_type(args) else {
            return Err(self.terr("contains_elem には型が必要です"));
        };
        let lo = arg_at_u64(args, 1).unwrap_or(1);
        let hi = arg_at_u64(args, 2).unwrap_or(u64::MAX);
        if lo > hi {
            return Err(self.terr("矛盾した型です"));
        }
        let NodeKind::Array(xs) = &node.kind else {
            return Err(self.terr("配列が必要です"));
        };
        let mut count = 0u64;
        let prev = self.checking_ensure;
        self.checking_ensure = true;
        for c in xs {
            let mut clone = c.clone();
            clone.asserts.clear();
            if self.apply(&mut clone, &t).is_ok() {
                count += 1;
            }
        }
        self.checking_ensure = prev;
        if count < lo || count > hi {
            Err(self.terr("要素の個数が範囲外です"))
        } else {
            Ok(())
        }
    }

    fn unique_values(&self, node: &Node) -> Result<(), Error> {
        let elems: Vec<&Node> = match &node.kind {
            NodeKind::Array(xs) => xs.iter().collect(),
            NodeKind::Object(es) => es.iter().map(|(_, v)| v).collect(),
            _ => return Err(self.terr("一意にできる値ではありません")),
        };
        let mut seen = HashSet::new();
        for e in elems {
            if !seen.insert(fingerprint(e)) {
                return Err(self.terr("値が重複しています"));
            }
        }
        Ok(())
    }

    fn sorted_values(&self, node: &Node, dir: SortDir) -> Result<(), Error> {
        match &node.kind {
            NodeKind::Array(xs) => {
                for w in xs.windows(2) {
                    let ord = cmp_nodes(&w[0], &w[1]).ok_or_else(|| self.terr("並べ替えできない要素です"))?;
                    if !ordered(ord, dir) {
                        return Err(self.terr("並びが型と違います"));
                    }
                }
                Ok(())
            }
            NodeKind::Object(es) => {
                for w in es.windows(2) {
                    let ord = w[0].0.cmp(&w[1].0);
                    if !ordered(ord, dir) {
                        return Err(self.terr("キーの並びが型と違います"));
                    }
                }
                Ok(())
            }
            _ => Err(self.terr("並べ替えできる値ではありません")),
        }
    }

    fn run_asserts(&self, node: &Node) -> Result<(), Error> {
        if node.asserts.is_empty() {
            return Ok(());
        }
        if !matches!(node.kind, NodeKind::Object(_)) {
            return Err(self.aerr("表明はオブジェクトで使います"));
        }
        for e in &node.asserts {
            match self.eval(e, node, 0)? {
                Av::Bool(true) => {}
                Av::Bool(false) => return Err(self.aerr("表明が偽です")),
                _ => return Err(self.aerr("表明は真偽値である必要があります")),
            }
        }
        Ok(())
    }

    fn eval(&self, expr: &Expr, root: &Node, depth: u32) -> Result<Av, Error> {
        if depth > 32 {
            return Err(self.aerr("表明が深すぎます"));
        }
        match expr {
            Expr::Null => Ok(Av::Null),
            Expr::Bool(b) => Ok(Av::Bool(*b)),
            Expr::Num(d) => Ok(Av::Num(d.clone())),
            Expr::Str(s) => Ok(Av::Str(s.clone())),
            Expr::Path(segs) => {
                if segs.len() > 16 {
                    return Err(self.aerr("経路が長すぎます"));
                }
                let mut cur = root;
                for s in segs {
                    cur = match s {
                        Seg::Key(k) => cur
                            .get(k)
                            .ok_or_else(|| self.aerr(format!("経路 {k} がありません")))?,
                        Seg::Index(i) => cur
                            .get_index(*i)
                            .ok_or_else(|| self.aerr(format!("添字 {i} がありません")))?,
                    };
                }
                av_of(cur).ok_or_else(|| self.aerr("表明で使えない値です"))
            }
            Expr::Unary { not, neg, expr } => {
                let mut v = self.eval(expr, root, depth + 1)?;
                if *neg {
                    let Av::Num(d) = v else {
                        return Err(self.aerr("数値にだけ符号を付けられます"));
                    };
                    let sign = !d.is_negative();
                    v = Av::Num(d.with_neg(sign));
                }
                if *not {
                    let Av::Bool(b) = v else {
                        return Err(self.aerr("否定できるのは真偽値です"));
                    };
                    v = Av::Bool(!b);
                }
                Ok(v)
            }
            Expr::Binary { op, left, right } => {
                if *op == BinOp::And || *op == BinOp::Or {
                    let l = self.eval(left, root, depth + 1)?;
                    let Av::Bool(lb) = l else {
                        return Err(self.aerr("論理演算は真偽値が必要です"));
                    };
                    if *op == BinOp::And && !lb {
                        return Ok(Av::Bool(false));
                    }
                    if *op == BinOp::Or && lb {
                        return Ok(Av::Bool(true));
                    }
                    let r = self.eval(right, root, depth + 1)?;
                    let Av::Bool(rb) = r else {
                        return Err(self.aerr("論理演算は真偽値が必要です"));
                    };
                    return Ok(Av::Bool(if *op == BinOp::And { lb && rb } else { lb || rb }));
                }
                let l = self.eval(left, root, depth + 1)?;
                let r = self.eval(right, root, depth + 1)?;
                match op {
                    BinOp::Eq => Ok(Av::Bool(av_eq(&l, &r))),
                    BinOp::Ne => Ok(Av::Bool(!av_eq(&l, &r))),
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let ord = cmp_av(&l, &r).ok_or_else(|| self.aerr("表明で比較できない値です"))?;
                        Ok(Av::Bool(match op {
                            BinOp::Lt => ord == Ordering::Less,
                            BinOp::Le => ord != Ordering::Greater,
                            BinOp::Gt => ord == Ordering::Greater,
                            BinOp::Ge => ord != Ordering::Less,
                            _ => false,
                        }))
                    }
                    BinOp::Add => Ok(Av::Num(self.add_dec(&num_av(&l)?, &num_av(&r)?)?)),
                    BinOp::Sub => {
                        let rv = num_av(&r)?;
                        let sign = !rv.is_negative();
                        let flipped = rv.with_neg(sign);
                        Ok(Av::Num(self.add_dec(&num_av(&l)?, &flipped)?))
                    }
                    BinOp::Mul => Ok(Av::Num(self.mul_dec(&num_av(&l)?, &num_av(&r)?)?)),
                    BinOp::Div => Ok(Av::Num(self.div_dec(&num_av(&l)?, &num_av(&r)?)?)),
                    BinOp::And | BinOp::Or => unreachable!(),
                }
            }
        }
    }

    fn add_dec(&self, a: &Decimal, b: &Decimal) -> Result<Decimal, Error> {
        let exp = a.exponent().min(b.exponent());
        let da = (a.exponent() - exp) as u32;
        let db = (b.exponent() - exp) as u32;
        let mut ca = a
            .coefficient()
            .mul_pow10(da)
            .map_err(|_| self.aerr("表明の計算が範囲外です"))?;
        let mut cb = b
            .coefficient()
            .mul_pow10(db)
            .map_err(|_| self.aerr("表明の計算が範囲外です"))?;
        if a.is_negative() {
            ca = ca.neg();
        }
        if b.is_negative() {
            cb = cb.neg();
        }
        let sum = ca.add(&cb).map_err(|_| self.aerr("表明の計算が範囲外です"))?;
        Ok(Decimal::from_coef_exp(&sum, exp))
    }

    fn mul_dec(&self, a: &Decimal, b: &Decimal) -> Result<Decimal, Error> {
        let exp = a
            .exponent()
            .checked_add(b.exponent())
            .ok_or_else(|| self.aerr("表明の計算が範囲外です"))?;
        let mut prod = a
            .coefficient()
            .mul(b.coefficient())
            .map_err(|_| self.aerr("表明の計算が範囲外です"))?;
        if a.is_negative() ^ b.is_negative() {
            prod = prod.neg();
        }
        Ok(Decimal::from_coef_exp(&prod, exp))
    }

    fn div_dec(&self, a: &Decimal, b: &Decimal) -> Result<Decimal, Error> {
        if b.is_zero() {
            return Err(self.aerr("0 で割れません"));
        }
        let fa = a.to_f64();
        let fb = b.to_f64();
        if !fa.is_finite() || !fb.is_finite() || fb == 0.0 {
            return Err(self.aerr("表明の除算が範囲外です"));
        }
        let q = fa / fb;
        if !q.is_finite() {
            return Err(self.aerr("表明の除算が範囲外です"));
        }
        dec_from_f64(q).ok_or_else(|| self.aerr("表明の除算が有限桁で終わりません"))
    }

    fn as_int(&self, node: &Node) -> Result<BigInt, Error> {
        match &node.kind {
            NodeKind::Int(n) => Ok(n.clone()),
            NodeKind::Dec(d) => d
                .to_int()
                .map_err(|_| self.terr("整数が大きすぎます"))?
                .ok_or_else(|| self.terr("整数が必要です")),
            _ => Err(self.terr("整数が必要です")),
        }
    }

    fn as_dec(&self, node: &Node) -> Result<Decimal, Error> {
        match &node.kind {
            NodeKind::Int(n) => Ok(Decimal::from_bigint(n)),
            NodeKind::Dec(d) => Ok(d.clone()),
            _ => Err(self.terr("数値が必要です")),
        }
    }

    fn require_number(&self, node: &Node) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::FloatSpecial { .. }) {
            return Err(self.terr("有限の数が必要です"));
        }
        self.as_dec(node).map(|_| ())
    }

    fn require_bool(&self, node: &Node) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::Bool(_)) {
            Ok(())
        } else {
            Err(self.terr("真偽値が必要です"))
        }
    }

    fn require_null(&self, node: &Node) -> Result<(), Error> {
        if matches!(node.kind, NodeKind::Null) {
            Ok(())
        } else {
            Err(self.terr("null が必要です"))
        }
    }

    fn is_uninhabited(&self, ty: &TypeExpr) -> Result<bool, Error> {
        match ty {
            TypeExpr::Optional(_) => Ok(false),
            TypeExpr::Name { name, .. } if name == "option" => Ok(false),
            TypeExpr::Name { name, args } => self.name_empty(name, args),
            TypeExpr::And(_) | TypeExpr::Or(_) => Ok(self.combo_empty(ty)),
        }
    }

    fn name_empty(&self, name: &str, args: &[TypeArg]) -> Result<bool, Error> {
        if name == "never" {
            return Ok(true);
        }
        if name == "range" {
            return Ok(range_view(args).is_some_and(|iv| interval_empty(&iv)));
        }
        if name == "multiple_of" {
            return Ok(match args.first() {
                Some(TypeArg::Int(n)) => n.is_zero(),
                Some(TypeArg::Dec(d)) => d.is_zero(),
                _ => false,
            });
        }
        if name == "bitint" || name == "ubitint" {
            let n = arg_at_u64(args, 0);
            return Ok(!matches!(n, Some(n) if (1..=65535).contains(&n)));
        }
        if name == "fixed" {
            let n = arg_at_u64(args, 0);
            let s = arg_at_u64(args, 1);
            return Ok(!matches!((n, s), (Some(n), Some(s)) if (1..=65535).contains(&n) && s <= n));
        }
        if name == "len" || name == "byte_len" {
            return Ok(len_pair(args).is_some_and(|(a, b)| a > b));
        }
        if name == "enum" {
            return Ok(args.is_empty());
        }
        if name == "contains_elem" {
            return Ok(match (arg_at_u64(args, 1), arg_at_u64(args, 2)) {
                (Some(a), Some(b)) => a > b,
                _ => false,
            });
        }
        if name == "fixed_array" {
            let n = arg_at_u64(args, 1).unwrap_or(0);
            if n == 0 {
                return Ok(false);
            }
            if let Some(TypeArg::Type(t)) = args.first() {
                return self.is_uninhabited(t);
            }
            return Ok(false);
        }
        Ok(false)
    }

    fn combo_empty(&self, ty: &TypeExpr) -> bool {
        let Some(cases) = self.dnf(ty) else {
            return false;
        };
        !cases.is_empty() && cases.iter().all(|c| self.case_dead(c))
    }

    fn dnf(&self, ty: &TypeExpr) -> Option<Vec<Vec<TypeExpr>>> {
        match ty {
            TypeExpr::And(xs) => {
                let mut acc = vec![Vec::new()];
                for x in xs {
                    let parts = self.dnf(x)?;
                    let mut next = Vec::new();
                    for a in &acc {
                        for p in &parts {
                            if next.len() >= 32 {
                                return None;
                            }
                            let mut c = a.clone();
                            c.extend(p.iter().cloned());
                            next.push(c);
                        }
                    }
                    acc = next;
                }
                Some(acc)
            }
            TypeExpr::Or(xs) => {
                let mut out = Vec::new();
                for x in xs {
                    out.extend(self.dnf(x)?);
                    if out.len() > 32 {
                        return None;
                    }
                }
                Some(out)
            }
            TypeExpr::Optional(t) => {
                let mut v = self.dnf(t)?;
                v.push(vec![TypeExpr::name("null")]);
                Some(v)
            }
            TypeExpr::Name { name, args } if name == "option" => {
                let inner = first_type(args).unwrap_or_else(|| TypeExpr::name("any"));
                let mut v = self.dnf(&inner)?;
                v.push(vec![TypeExpr::name("null")]);
                Some(v)
            }
            other => Some(vec![vec![other.clone()]]),
        }
    }

    fn case_dead(&self, atoms: &[TypeExpr]) -> bool {
        let mut cats = C_ALL;
        let mut lo: Option<BigInt> = None;
        let mut hi: Option<BigInt> = None;
        let mut intish = false;
        let mut pos = false;
        let mut neg = false;
        let mut nonneg = false;
        let mut parity: Option<bool> = None;
        let mut ranges = Vec::new();
        let mut consts = Vec::new();
        let mut enums = Vec::new();
        for atom in atoms {
            let TypeExpr::Name { name, args } = atom else {
                continue;
            };
            if name == "never" {
                return true;
            }
            if let Some(spec) = parse_int_name(name) {
                cats &= C_NUM;
                intish = true;
                if spec.big {
                    if !spec.signed {
                        tighten_lo(&mut lo, BigInt::zero());
                    }
                } else {
                    let bits = if spec.arch {
                        self.cfg.target_arch.ptr_bits()
                    } else {
                        spec.bits
                    };
                    if let Some((a, b)) = width_limits(bits, spec.signed) {
                        tighten_lo(&mut lo, a);
                        tighten_hi(&mut hi, b);
                    }
                }
            } else if float_spec(name).is_some() || decimal_prec(name).is_some() || name == "fixed" {
                cats &= C_NUM;
            } else if text::known_string_type(name) {
                cats &= C_STR;
            } else {
                match name.as_str() {
                    "bool" => cats &= C_BOOL,
                    "tristate" => cats &= C_BOOL | C_NULL,
                    "null" | "void" => cats &= C_NULL,
                    "unit" if args.is_empty() => cats &= C_NULL,
                    "unit" => cats &= C_NUM,
                    "byte" => {
                        cats &= C_NUM;
                        intish = true;
                        tighten_lo(&mut lo, BigInt::zero());
                        tighten_hi(&mut hi, BigInt::from_u64(255));
                    }
                    "port" => {
                        cats &= C_NUM;
                        intish = true;
                        tighten_lo(&mut lo, BigInt::zero());
                        tighten_hi(&mut hi, BigInt::from_u64(65535));
                    }
                    "bitint" | "ubitint" | "bitfield" => {
                        let signed = name == "bitint";
                        match arg_at_u64(args, 0) {
                            Some(n) if (1..=65535).contains(&n) => {
                                cats &= C_NUM;
                                intish = true;
                                if let Some((a, b)) = width_limits(n as u32, signed) {
                                    tighten_lo(&mut lo, a);
                                    tighten_hi(&mut hi, b);
                                }
                            }
                            _ => return true,
                        }
                    }
                    "array" | "set" | "tuple" | "fixed_array" | "bytes" | "matrix" | "tensor"
                    | "complex" | "complex64" | "complex128" | "quaternion" | "dual" => {
                        cats &= C_ARR
                    }
                    "geopoint" => cats &= C_ARR | C_OBJ,
                    "map" | "ordered_map" | "dict_encoded" | "object" | "geojson_point"
                    | "geojson_polygon" | "geojson_feature" | "hlc_timestamp" | "vector_clock"
                    | "g_counter" | "pn_counter" | "lww_register" | "result" | "sparse_coo" => {
                        cats &= C_OBJ
                    }
                    "any" | "unknown" | "secret" | "tainted" | "encrypted" | "signed" | "brand" => {}
                    "range" => {
                        cats &= C_NUM;
                        if let Some(iv) = range_view(args) {
                            if interval_empty(&iv) {
                                return true;
                            }
                            ranges.push(iv);
                        }
                    }
                    "positive" => {
                        cats &= C_NUM;
                        pos = true;
                    }
                    "negative" => {
                        cats &= C_NUM;
                        neg = true;
                    }
                    "non_negative" => {
                        cats &= C_NUM;
                        nonneg = true;
                    }
                    "even" => {
                        cats &= C_NUM;
                        if parity == Some(false) {
                            return true;
                        }
                        parity = Some(true);
                    }
                    "odd" => {
                        cats &= C_NUM;
                        if parity == Some(true) {
                            return true;
                        }
                        parity = Some(false);
                    }
                    "multiple_of" => {
                        cats &= C_NUM;
                        if match args.first() {
                            Some(TypeArg::Dec(d)) => d.is_zero(),
                            Some(TypeArg::Int(n)) => n.is_zero(),
                            _ => false,
                        } {
                            return true;
                        }
                    }
                    "finite" => cats &= C_NUM,
                    "len" => {
                        cats &= C_STR | C_ARR;
                        if len_pair(args).is_some_and(|(a, b)| a > b) {
                            return true;
                        }
                    }
                    "byte_len" | "match" | "starts_with" | "ends_with" | "contains" => cats &= C_STR,
                    "unique" | "sorted" | "contains_elem" => cats &= C_ARR,
                    "const" => {
                        if let Some(a) = args.first() {
                            consts.push(a.clone());
                        }
                    }
                    "enum" => {
                        if args.is_empty() {
                            return true;
                        }
                        enums.push(args.clone());
                    }
                    _ => {}
                }
            }
            if cats == 0 {
                return true;
            }
        }
        if pos && neg || neg && nonneg {
            return true;
        }
        if intish {
            if pos {
                tighten_lo(&mut lo, BigInt::from_u64(1));
            }
            if nonneg {
                tighten_lo(&mut lo, BigInt::zero());
            }
            if neg {
                tighten_hi(&mut hi, BigInt::from_i64(-1));
            }
            for iv in &ranges {
                if let Some(a) = int_lo(iv) {
                    if let Some(v) = a {
                        tighten_lo(&mut lo, v);
                    }
                }
                if let Some(b) = int_hi(iv) {
                    if let Some(v) = b {
                        tighten_hi(&mut hi, v);
                    }
                }
            }
        }
        if let (Some(a), Some(b)) = (&lo, &hi) {
            if a > b {
                return true;
            }
        }
        let fold = FoldView {
            cats,
            lo: &lo,
            hi: &hi,
            intish,
            pos,
            neg,
            nonneg,
            parity,
        };
        for c in &consts {
            if !const_fits(&fold, c) {
                return true;
            }
        }
        for e in &enums {
            if e.iter().all(|v| !const_fits(&fold, v)) {
                return true;
            }
        }
        false
    }
}

struct FoldView<'b> {
    cats: u8,
    lo: &'b Option<BigInt>,
    hi: &'b Option<BigInt>,
    intish: bool,
    pos: bool,
    neg: bool,
    nonneg: bool,
    parity: Option<bool>,
}

fn const_fits(f: &FoldView<'_>, arg: &TypeArg) -> bool {
    let cat = match arg {
        TypeArg::Null => C_NULL,
        TypeArg::Bool(_) => C_BOOL,
        TypeArg::Int(_) | TypeArg::Dec(_) => C_NUM,
        TypeArg::Str(_) => C_STR,
        TypeArg::List(_) => C_ARR,
        _ => C_ALL,
    };
    if f.cats & cat == 0 {
        return false;
    }
    if let Some(d) = arg_dec(arg) {
        if f.pos && d.cmp_num(&Decimal::zero()) != Ordering::Greater {
            return false;
        }
        if f.neg && !d.is_negative() {
            return false;
        }
        if f.nonneg && d.is_negative() {
            return false;
        }
        if f.intish {
            let Some(n) = d.to_int().ok().flatten() else {
                return false;
            };
            if let Some(lo) = f.lo {
                if &n < lo {
                    return false;
                }
            }
            if let Some(hi) = f.hi {
                if &n > hi {
                    return false;
                }
            }
            if let Some(even) = f.parity {
                let odd = n
                    .rem_mag(&BigInt::from_u64(2))
                    .map(|r| !r.is_zero())
                    .unwrap_or(false);
                if odd == even {
                    return false;
                }
            }
        }
    }
    true
}

fn num_av(v: &Av) -> Result<Decimal, Error> {
    match v {
        Av::Num(d) => Ok(d.clone()),
        _ => Err(Error::bare(ErrorKind::Assert, "表明の計算には数値が必要です")),
    }
}

fn av_of(node: &Node) -> Option<Av> {
    match &node.kind {
        NodeKind::Null => Some(Av::Null),
        NodeKind::Bool(b) => Some(Av::Bool(*b)),
        NodeKind::Int(n) => Some(Av::Num(Decimal::from_bigint(n))),
        NodeKind::Dec(d) => Some(Av::Num(d.clone())),
        NodeKind::Str(s) => Some(Av::Str(s.clone())),
        _ => None,
    }
}

fn av_eq(a: &Av, b: &Av) -> bool {
    match (a, b) {
        (Av::Null, Av::Null) => true,
        (Av::Bool(x), Av::Bool(y)) => x == y,
        (Av::Str(x), Av::Str(y)) => x == y,
        (Av::Num(x), Av::Num(y)) => x.cmp_num(y) == Ordering::Equal,
        _ => false,
    }
}

fn cmp_av(a: &Av, b: &Av) -> Option<Ordering> {
    match (a, b) {
        (Av::Num(x), Av::Num(y)) => Some(x.cmp_num(y)),
        (Av::Str(x), Av::Str(y)) => Some(x.cmp(y)),
        (Av::Bool(x), Av::Bool(y)) => Some(x.cmp(y)),
        (Av::Null, Av::Null) => Some(Ordering::Equal),
        _ => None,
    }
}

fn parse_int_name(name: &str) -> Option<IntSpec> {
    let (flavor, rest) = if let Some(r) = name.strip_prefix("nonzero_") {
        (Flavor::NonZero, r)
    } else if let Some(r) = name.strip_prefix("sat_") {
        (Flavor::Sat, r)
    } else if let Some(r) = name.strip_prefix("wrap_") {
        (Flavor::Wrap, r)
    } else {
        (Flavor::Plain, name)
    };
    if rest == "isize" {
        return Some(IntSpec {
            bits: 0,
            signed: true,
            flavor,
            big: false,
            arch: true,
        });
    }
    if rest == "usize" {
        return Some(IntSpec {
            bits: 0,
            signed: false,
            flavor,
            big: false,
            arch: true,
        });
    }
    if rest == "bigint" {
        return Some(IntSpec {
            bits: 0,
            signed: true,
            flavor,
            big: true,
            arch: false,
        });
    }
    if rest == "ubigint" {
        return Some(IntSpec {
            bits: 0,
            signed: false,
            flavor,
            big: true,
            arch: false,
        });
    }
    let (signed, num) = if let Some(n) = rest.strip_prefix("uint") {
        (false, n)
    } else if let Some(n) = rest.strip_prefix("int") {
        (true, n)
    } else if let Some(n) = rest.strip_prefix('u') {
        (false, n)
    } else if let Some(n) = rest.strip_prefix('i') {
        (true, n)
    } else {
        return None;
    };
    if num.is_empty() || !num.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let bits: u32 = num.parse().ok()?;
    if ![8, 16, 24, 32, 48, 64, 128, 256, 512].contains(&bits) {
        return None;
    }
    Some(IntSpec {
        bits,
        signed,
        flavor,
        big: false,
        arch: false,
    })
}

fn int_profile(spec: &IntSpec) -> Profile {
    if spec.flavor == Flavor::Plain && !spec.big && !spec.arch && matches!(spec.bits, 8 | 16 | 32 | 64 | 128)
    {
        Profile::Core
    } else {
        Profile::Full
    }
}

fn float_profile(name: &str) -> Profile {
    match name {
        "f32" | "f64" | "float" | "double" => Profile::Core,
        _ => Profile::Ml,
    }
}

fn float_spec(name: &str) -> Option<FSpec> {
    let s = |digits, mant, emin, emax, max_digits, max_exp, finite_only, positive| FSpec {
        digits,
        mant,
        emin,
        emax,
        max_digits,
        max_exp,
        finite_only,
        positive,
    };
    Some(match name {
        "f16" | "gf16" => s(4, 10, -14, 15, "65504", 0, false, false),
        "bf16" => s(3, 7, -126, 127, "338953139", 30, false, false),
        "tf32" => s(4, 10, -126, 127, "3402823466", 29, false, false),
        "f32" | "float" | "float32" => s(7, 23, -126, 127, "3402823466", 29, false, false),
        "f64" | "double" | "float64" => s(16, 52, -1022, 1023, "17976931348623157", 292, false, false),
        "f80" => s(19, 64, -16382, 16383, "1", 4932, false, false),
        "f128" => s(34, 112, -16382, 16383, "1", 4932, false, false),
        "finite_f32" => s(7, 23, -126, 127, "3402823466", 29, true, false),
        "finite_f64" => s(16, 52, -1022, 1023, "17976931348623157", 292, true, false),
        "fp8_e4m3" => s(3, 3, -6, 8, "448", 0, false, false),
        "fp8_e5m2" => s(3, 2, -14, 15, "57344", 0, false, false),
        "mxfp4" => s(2, 1, -2, 2, "6", 0, false, false),
        "mxfp6" => s(2, 3, -7, 7, "28", 0, false, false),
        "mxfp8" => s(3, 3, -15, 15, "57344", 0, false, false),
        "e8m0" => s(1, 0, -127, 127, "17014118346046923", 22, true, false),
        "posit8" => s(3, 8, -24, 24, "1", 6, true, false),
        "posit16" => s(4, 16, -80, 80, "1", 20, true, false),
        "posit32" => s(8, 32, -200, 200, "1", 36, true, false),
        "takum8" => s(2, 8, -20, 20, "1", 6, true, false),
        "takum16" => s(4, 16, -80, 80, "1", 20, true, false),
        "takum32" => s(8, 32, -200, 200, "1", 36, true, false),
        "lns8" | "lns16" => s(4, 16, -40, 40, "1", 12, true, true),
        _ => return None,
    })
}

fn decimal_prec(name: &str) -> Option<u32> {
    Some(match name {
        "decimal32" => 7,
        "decimal64" => 16,
        "decimal128" => 34,
        "decimal256" => 76,
        "bigdecimal" => u32::MAX,
        _ => return None,
    })
}

fn args_are_types(name: &str) -> bool {
    matches!(
        name,
        "array"
            | "set"
            | "tuple"
            | "map"
            | "ordered_map"
            | "dict_encoded"
            | "option"
            | "result"
            | "union"
            | "brand"
            | "secret"
            | "tainted"
            | "encrypted"
            | "signed"
            | "fixed_array"
            | "matrix"
            | "tensor"
            | "sparse_coo"
            | "complex"
            | "complex64"
            | "complex128"
            | "quaternion"
            | "dual"
            | "contains_elem"
    )
}

fn has_flag(args: &[TypeArg], flag: &str) -> bool {
    args.iter().any(|a| match a {
        TypeArg::Str(s) => s == flag,
        TypeArg::Type(TypeExpr::Name { name, args }) if args.is_empty() => name == flag,
        _ => false,
    })
}

fn first_type(args: &[TypeArg]) -> Option<TypeExpr> {
    args.iter().find_map(|a| match a {
        TypeArg::Type(t) => Some(t.clone()),
        _ => None,
    })
}

fn type_list(args: &[TypeArg]) -> Vec<TypeExpr> {
    args.iter()
        .filter_map(|a| match a {
            TypeArg::Type(t) => Some(t.clone()),
            _ => None,
        })
        .collect()
}

fn structural_elem(ty: &TypeExpr) -> Option<TypeExpr> {
    let TypeExpr::Name { name, args } = ty else {
        return None;
    };
    match name.as_str() {
        "array" | "set" | "fixed_array" | "matrix" | "tensor" => first_type(args),
        "map" | "ordered_map" | "dict_encoded" => {
            let types = type_list(args);
            if types.len() >= 2 {
                Some(types[1].clone())
            } else {
                types.into_iter().next()
            }
        }
        _ => None,
    }
}

fn arg_u64(a: &TypeArg) -> Option<u64> {
    match a {
        TypeArg::Int(n) => n.to_u64(),
        TypeArg::Dec(d) => d.to_int().ok().flatten().and_then(|n| n.to_u64()),
        _ => None,
    }
}

fn arg_at_u64(args: &[TypeArg], i: usize) -> Option<u64> {
    args.get(i).and_then(arg_u64)
}

fn arg_dec(a: &TypeArg) -> Option<Decimal> {
    match a {
        TypeArg::Dec(d) => Some(d.clone()),
        TypeArg::Int(n) => Some(Decimal::from_bigint(n)),
        _ => None,
    }
}

fn range_view(args: &[TypeArg]) -> Option<Interval> {
    match args {
        [TypeArg::Interval(iv)] => Some(iv.clone()),
        [a, b] => Some(Interval {
            lo_incl: true,
            hi_incl: true,
            lo: Bound::Dec(arg_dec(a)?),
            hi: Bound::Dec(arg_dec(b)?),
        }),
        [a] => {
            let v = arg_dec(a)?;
            Some(Interval {
                lo_incl: true,
                hi_incl: true,
                lo: Bound::Dec(v.clone()),
                hi: Bound::Dec(v),
            })
        }
        _ => None,
    }
}

fn len_pair(args: &[TypeArg]) -> Option<(u64, u64)> {
    match args {
        [a] => {
            let n = arg_u64(a)?;
            Some((n, n))
        }
        [a, b] => Some((arg_u64(a)?, arg_u64(b)?)),
        _ => None,
    }
}

fn interval_empty(iv: &Interval) -> bool {
    let (Bound::Dec(lo), Bound::Dec(hi)) = (&iv.lo, &iv.hi) else {
        return false;
    };
    match lo.cmp_num(hi) {
        Ordering::Greater => true,
        Ordering::Equal => !(iv.lo_incl && iv.hi_incl),
        Ordering::Less => false,
    }
}

fn in_interval(d: &Decimal, iv: &Interval) -> bool {
    let lo = match &iv.lo {
        Bound::Inf => true,
        Bound::Dec(b) => match d.cmp_num(b) {
            Ordering::Greater => true,
            Ordering::Equal => iv.lo_incl,
            Ordering::Less => false,
        },
    };
    let hi = match &iv.hi {
        Bound::Inf => true,
        Bound::Dec(b) => match d.cmp_num(b) {
            Ordering::Less => true,
            Ordering::Equal => iv.hi_incl,
            Ordering::Greater => false,
        },
    };
    lo && hi
}

fn int_lo(iv: &Interval) -> Option<Option<BigInt>> {
    match &iv.lo {
        Bound::Inf => Some(None),
        Bound::Dec(d) => {
            let mut n = d.ceil_int().ok()?;
            if !iv.lo_incl && d.is_integer() {
                n = n.add(&BigInt::from_u64(1)).ok()?;
            }
            Some(Some(n))
        }
    }
}

fn int_hi(iv: &Interval) -> Option<Option<BigInt>> {
    match &iv.hi {
        Bound::Inf => Some(None),
        Bound::Dec(d) => {
            let mut n = d.floor_int().ok()?;
            if !iv.hi_incl && d.is_integer() {
                n = n.sub(&BigInt::from_u64(1)).ok()?;
            }
            Some(Some(n))
        }
    }
}

fn tighten_lo(slot: &mut Option<BigInt>, v: BigInt) {
    *slot = Some(match slot.take() {
        None => v,
        Some(o) => {
            if v > o {
                v
            } else {
                o
            }
        }
    });
}

fn tighten_hi(slot: &mut Option<BigInt>, v: BigInt) {
    *slot = Some(match slot.take() {
        None => v,
        Some(o) => {
            if v < o {
                v
            } else {
                o
            }
        }
    });
}

fn width_limits(bits: u32, signed: bool) -> Option<(BigInt, BigInt)> {
    if bits == 0 || bits > 65535 {
        return None;
    }
    if !signed {
        let max = BigInt::from_u64(1).shl(bits).sub(&BigInt::from_u64(1)).ok()?;
        return Some((BigInt::zero(), max));
    }
    if bits == 1 {
        return Some((BigInt::from_i64(-1), BigInt::zero()));
    }
    let half = BigInt::from_u64(1).shl(bits - 1);
    let max = half.sub(&BigInt::from_u64(1)).ok()?;
    Some((half.neg(), max))
}

fn unsigned_name(name: &str) -> bool {
    let n = name
        .strip_prefix("nonzero_")
        .or_else(|| name.strip_prefix("sat_"))
        .or_else(|| name.strip_prefix("wrap_"))
        .unwrap_or(name);
    n.starts_with("uint") || n.starts_with('u') || n == "usize"
}

fn replace_width(name: &str, new_bits: u32) -> String {
    let (flavor, rest) = if let Some(r) = name.strip_prefix("nonzero_") {
        ("nonzero_", r)
    } else if let Some(r) = name.strip_prefix("sat_") {
        ("sat_", r)
    } else if let Some(r) = name.strip_prefix("wrap_") {
        ("wrap_", r)
    } else {
        ("", name)
    };
    let stem = if rest.ends_with(|c: char| c.is_ascii_digit()) {
        rest.trim_end_matches(|c: char| c.is_ascii_digit())
    } else if rest == "isize" || rest == "bigint" {
        "int"
    } else if rest == "usize" || rest == "ubigint" {
        "uint"
    } else {
        rest
    };
    format!("{flavor}{stem}{new_bits}")
}

fn code_arg(args: &[TypeArg]) -> Option<String> {
    match args.first() {
        Some(TypeArg::Str(s)) => Some(s.clone()),
        Some(TypeArg::Type(TypeExpr::Name { name, args })) if args.is_empty() => Some(name.clone()),
        _ => None,
    }
}

fn str_arg(args: &[TypeArg]) -> Option<String> {
    match args.first() {
        Some(TypeArg::Str(s)) => Some(s.clone()),
        _ => None,
    }
}

fn dir_arg(args: &[TypeArg]) -> SortDir {
    let s = match args.first() {
        Some(TypeArg::Str(s)) => s.as_str(),
        Some(TypeArg::Type(TypeExpr::Name { name, .. })) => name.as_str(),
        _ => "asc",
    };
    if s == "desc" {
        SortDir::Desc
    } else {
        SortDir::Asc
    }
}

enum Affix {
    Start,
    End,
    Contains,
}

enum Sign {
    Pos,
    Neg,
    NonNeg,
}

fn prefers_number(ty: &TypeExpr) -> bool {
    match ty {
        TypeExpr::Name { name, .. } => {
            parse_int_name(name).is_some()
                || float_spec(name).is_some()
                || decimal_prec(name).is_some()
                || matches!(
                    name.as_str(),
                    "byte"
                        | "port"
                        | "fixed"
                        | "bitint"
                        | "ubitint"
                        | "bitfield"
                        | "timestamp_s"
                        | "timestamp_ms"
                        | "timestamp_us"
                        | "timestamp_ns"
                )
        }
        TypeExpr::And(xs) | TypeExpr::Or(xs) => xs.iter().any(prefers_number),
        TypeExpr::Optional(t) => prefers_number(t),
    }
}

fn parse_key_int(key: &str) -> Option<BigInt> {
    let (neg, digits) = if let Some(r) = key.strip_prefix('-') {
        (true, r)
    } else {
        (false, key)
    };
    if digits.is_empty() || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if digits.len() > 1 && digits.starts_with('0') {
        return None;
    }
    let n = BigInt::from_dec_str(digits).ok()?;
    Some(if neg { n.neg() } else { n })
}

fn is_num_kind(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Int(_) | NodeKind::Dec(_) | NodeKind::FloatSpecial { .. }
    )
}

fn lit_eq(node: &Node, arg: &TypeArg) -> bool {
    match arg {
        TypeArg::Null => matches!(node.kind, NodeKind::Null),
        TypeArg::Bool(b) => node.as_bool() == Some(*b),
        TypeArg::Str(s) => node.as_str() == Some(s.as_str()),
        TypeArg::Int(n) => match &node.kind {
            NodeKind::Int(v) => v == n,
            NodeKind::Dec(d) => d.to_int().ok().flatten().as_ref() == Some(n),
            _ => false,
        },
        TypeArg::Dec(d) => match &node.kind {
            NodeKind::Dec(v) => v.cmp_num(d) == Ordering::Equal,
            NodeKind::Int(n) => Decimal::from_bigint(n).cmp_num(d) == Ordering::Equal,
            _ => false,
        },
        TypeArg::List(xs) => match &node.kind {
            NodeKind::Array(ys) => ys.len() == xs.len() && ys.iter().zip(xs).all(|(n, a)| lit_eq(n, a)),
            _ => false,
        },
        _ => false,
    }
}

fn fingerprint(n: &Node) -> String {
    match &n.kind {
        NodeKind::Null => "null".into(),
        NodeKind::Bool(b) => format!("b{b}"),
        NodeKind::Int(i) => format!("n{}", i.to_dec_string()),
        NodeKind::Dec(d) => {
            if d.is_neg_zero() {
                "nz".into()
            } else if let Ok(Some(i)) = d.to_int() {
                format!("n{}", i.to_dec_string())
            } else {
                format!("d{}", d.to_plain_string())
            }
        }
        NodeKind::Str(s) => format!("s{s}"),
        NodeKind::FloatSpecial { neg, nan } => format!("f{neg}{nan}"),
        NodeKind::Array(xs) => {
            let mut s = String::from("[");
            for (i, x) in xs.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(&fingerprint(x));
            }
            s.push(']');
            s
        }
        NodeKind::Object(es) => {
            let mut s = String::from("{");
            for (i, (k, v)) in es.iter().enumerate() {
                if i > 0 {
                    s.push(',');
                }
                s.push_str(k);
                s.push(':');
                s.push_str(&fingerprint(v));
            }
            s.push('}');
            s
        }
        NodeKind::Unloaded => "unload".into(),
        NodeKind::Env { name, .. } => format!("e{name}"),
    }
}

fn unit_from_type(ty: Option<&TypeExpr>) -> Option<String> {
    match ty? {
        TypeExpr::Name { name, args } if name == "unit" => code_arg(args),
        TypeExpr::And(xs) | TypeExpr::Or(xs) => xs.iter().find_map(|t| unit_from_type(Some(t))),
        TypeExpr::Optional(t) => unit_from_type(Some(t)),
        _ => None,
    }
}

fn cmp_nodes(a: &Node, b: &Node) -> Option<Ordering> {
    match (&a.kind, &b.kind) {
        (NodeKind::Str(x), NodeKind::Str(y)) => Some(x.cmp(y)),
        (NodeKind::Bool(x), NodeKind::Bool(y)) => Some(x.cmp(y)),
        (NodeKind::Null, NodeKind::Null) => Some(Ordering::Equal),
        _ => {
            let da = match &a.kind {
                NodeKind::Int(n) => Some(Decimal::from_bigint(n)),
                NodeKind::Dec(d) => Some(d.clone()),
                _ => None,
            };
            let db = match &b.kind {
                NodeKind::Int(n) => Some(Decimal::from_bigint(n)),
                NodeKind::Dec(d) => Some(d.clone()),
                _ => None,
            };
            match (da, db) {
                (Some(x), Some(y)) => Some(x.cmp_num(&y)),
                _ => None,
            }
        }
    }
}

fn ordered(ord: Ordering, dir: SortDir) -> bool {
    match dir {
        SortDir::Asc => ord != Ordering::Greater,
        SortDir::Desc => ord != Ordering::Less,
    }
}

fn field_num(cx: &Cx<'_>, es: &[(String, Node)], keys: &[&str]) -> Result<Decimal, Error> {
    let found = es.iter().find(|(k, _)| keys.contains(&k.as_str())).map(|(_, v)| v);
    let Some(v) = found else {
        return Err(cx.terr("必要な数値フィールドがありません"));
    };
    cx.as_dec(v)
}

fn latlon(lat: &Decimal, lon: &Decimal) -> Result<(), &'static str> {
    let lat_ok = lat.cmp_num(&Decimal::from_i64(-90)) != Ordering::Less
        && lat.cmp_num(&Decimal::from_i64(90)) != Ordering::Greater;
    let lon_ok = lon.cmp_num(&Decimal::from_i64(-180)) != Ordering::Less
        && lon.cmp_num(&Decimal::from_i64(180)) != Ordering::Greater;
    if lat_ok && lon_ok {
        Ok(())
    } else {
        Err("経緯度が範囲外です")
    }
}

fn fixed_scaled(dec: &Decimal, frac: u32) -> Result<BigInt, ()> {
    let mut coef = dec.coefficient().clone();
    if dec.exponent() >= 0 {
        coef = coef
            .mul_pow10(dec.exponent() as u32)
            .map_err(|_| ())?
            .shl(frac);
    } else {
        let k = (-dec.exponent()) as u32;
        if coef.trailing_zeros5() < k {
            return Err(());
        }
        coef = coef.div_pow5(k);
        let z2 = coef.trailing_zeros2();
        if z2 + frac < k {
            return Err(());
        }
        if z2 >= k {
            coef = coef.shr_exact(k).shl(frac);
        } else {
            coef = coef.shr_exact(z2).shl(frac - (k - z2));
        }
    }
    if dec.is_negative() {
        coef = coef.neg();
    }
    Ok(coef)
}

fn is_multiple(val: &Decimal, step: &Decimal) -> Result<bool, ()> {
    if step.is_zero() {
        return Ok(false);
    }
    let e = val.exponent().min(step.exponent());
    let v = val
        .coefficient()
        .mul_pow10((val.exponent() - e) as u32)
        .map_err(|_| ())?;
    let s = step
        .coefficient()
        .mul_pow10((step.exponent() - e) as u32)
        .map_err(|_| ())?;
    if s.is_zero() {
        return Ok(false);
    }
    let r = v.rem_mag(&s).map_err(|_| ())?;
    Ok(r.is_zero())
}

fn round_sig(dec: &Decimal, digits: u32, mode: Rounding) -> Result<Decimal, ()> {
    if digits == 0 {
        return Err(());
    }
    let mut coef = dec.coefficient().clone();
    let mut exp = dec.exponent();
    let tz = coef.trailing_zeros10();
    if tz > 0 {
        coef = coef.div_pow10(tz);
        exp += tz as i32;
    }
    let width = coef.decimal_digits();
    if width <= digits {
        let signed = if dec.is_negative() { coef.neg() } else { coef };
        return Ok(Decimal::from_coef_exp(&signed, exp));
    }
    let drop = width - digits;
    let mut rems = Vec::with_capacity(drop as usize);
    for _ in 0..drop {
        let (q, r) = coef.div_rem_u64(10);
        rems.push(r);
        coef = q;
    }
    let round_digit = *rems.last().unwrap_or(&0);
    let rest_nonzero = rems[..rems.len().saturating_sub(1)].iter().any(|d| *d != 0);
    let odd = coef
        .rem_mag(&BigInt::from_u64(2))
        .map(|r| !r.is_zero())
        .unwrap_or(false);
    let neg = dec.is_negative();
    let any_rest = round_digit > 0 || rest_nonzero;
    let bump = match mode {
        Rounding::HalfUp => round_digit >= 5,
        Rounding::HalfEven => round_digit > 5 || (round_digit == 5 && (rest_nonzero || odd)),
        Rounding::Ceil => {
            if neg {
                false
            } else {
                any_rest
            }
        }
        Rounding::Floor => {
            if neg {
                any_rest
            } else {
                false
            }
        }
        Rounding::Reject => false,
    };
    exp += drop as i32;
    if bump {
        coef = coef.add_u64(1).map_err(|_| ())?;
        if coef.decimal_digits() > digits {
            coef = coef.div_rem_u64(10).0;
            exp += 1;
        }
    }
    let signed = if neg { coef.neg() } else { coef };
    Ok(Decimal::from_coef_exp(&signed, exp))
}

fn dec_from_f64(v: f64) -> Option<Decimal> {
    if v == 0.0 {
        return Some(Decimal::zero().with_neg(v.is_sign_negative()));
    }
    if !v.is_finite() {
        return None;
    }
    parse_loose_dec(&format!("{v}"))
}

fn parse_loose_dec(s: &str) -> Option<Decimal> {
    let (neg, s) = if let Some(r) = s.strip_prefix('-') {
        (true, r)
    } else if let Some(r) = s.strip_prefix('+') {
        (false, r)
    } else {
        (false, s)
    };
    let (body, exp_s) = if let Some((b, e)) = s.split_once(['e', 'E']) {
        (b, e)
    } else {
        (s, "")
    };
    let exp_extra: i32 = if exp_s.is_empty() {
        0
    } else {
        exp_s.parse().ok()?
    };
    let (int_part, frac) = if let Some((i, f)) = body.split_once('.') {
        (i, f)
    } else {
        (body, "")
    };
    if int_part.is_empty() && frac.is_empty() {
        return None;
    }
    if !int_part.bytes().all(|c| c.is_ascii_digit()) || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let digits = format!("{int_part}{frac}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(Decimal::zero().with_neg(neg));
    }
    let exp = exp_extra - frac.len() as i32;
    Decimal::from_parts(neg, digits, exp).ok()
}
