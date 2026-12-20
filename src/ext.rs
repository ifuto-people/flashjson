use crate::ast::{EmitOpts, Node, NodeKind};
use crate::error::{Error, ErrorKind};
use crate::parse::{ParseOptions, Parsed};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub const LICENSE: &str = "FlashJson License 1.0. Copyright (c) 2026 ifuto-people.";
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
const API_VERSION: u32 = 1;

static REG: OnceLock<Mutex<Registry>> = OnceLock::new();

fn store() -> &'static Mutex<Registry> {
    REG.get_or_init(|| Mutex::new(Registry::new()))
}

fn with_reg<T>(f: impl FnOnce(&mut Registry) -> T) -> T {
    let mut g = store().lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}

fn reserved_id(id: &str) -> bool {
    let id = id.trim().to_ascii_lowercase();
    id.is_empty()
        || id == "flashjson"
        || id == "core"
        || id.starts_with("flashjson.")
        || id.starts_with("core.")
        || id == "ext"
        || id.starts_with("ext.")
}

pub fn license() -> &'static str {
    LICENSE
}

pub fn api_version() -> u32 {
    API_VERSION
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    pub id: String,
    pub version: String,
    pub depends: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Parser,
    Formatter,
    Validator,
    Query,
    Converter,
    Serializer,
    Optimizer,
    Middleware,
    CustomType,
    ErrorHandler,
}

pub trait Addon: Send + Sync + 'static {
    fn manifest(&self) -> Manifest;
    fn register(&self, api: &mut Registrar);
}

pub struct Registrar {
    id: String,
    parsers: Vec<Arc<dyn ParserFn>>,
    formatters: HashMap<String, Arc<dyn FormatFn>>,
    validators: Vec<Arc<dyn ValidateFn>>,
    queries: HashMap<String, Arc<dyn QueryFn>>,
    converters: HashMap<String, Arc<dyn ConvertFn>>,
    serializers: HashMap<String, Arc<dyn SerFn>>,
    optimizers: Vec<Arc<dyn OptFn>>,
    middleware: Vec<Arc<dyn MwFn>>,
    types: HashMap<String, Arc<dyn TypeFn>>,
    errors: Vec<Arc<dyn ErrFn>>,
}

impl Registrar {
    fn new(id: String) -> Self {
        Self {
            id,
            parsers: Vec::new(),
            formatters: HashMap::new(),
            validators: Vec::new(),
            queries: HashMap::new(),
            converters: HashMap::new(),
            serializers: HashMap::new(),
            optimizers: Vec::new(),
            middleware: Vec::new(),
            types: HashMap::new(),
            errors: Vec::new(),
        }
    }

    pub fn addon_id(&self) -> &str {
        &self.id
    }

    pub fn parser(&mut self, f: impl ParserFn) {
        self.parsers.push(Arc::new(f));
    }

    pub fn parser_fn(
        &mut self,
        sniff: impl Fn(&str) -> bool + Send + Sync + 'static,
        parse: impl Fn(&str, &ParseOptions) -> Result<Node, Error> + Send + Sync + 'static,
    ) {
        struct P<S, F> {
            sniff: S,
            parse: F,
        }
        impl<S, F> ParserFn for P<S, F>
        where
            S: Fn(&str) -> bool + Send + Sync + 'static,
            F: Fn(&str, &ParseOptions) -> Result<Node, Error> + Send + Sync + 'static,
        {
            fn sniff(&self, src: &str) -> bool {
                (self.sniff)(src)
            }
            fn parse(&self, src: &str, opt: &ParseOptions) -> Result<Node, Error> {
                (self.parse)(src, opt)
            }
        }
        self.parsers.push(Arc::new(P { sniff, parse }));
    }

    pub fn formatter(&mut self, name: impl Into<String>, f: impl FormatFn) {
        if let Some(key) = owned_key(&self.id, &name.into()) {
            self.formatters.insert(key, Arc::new(f));
        }
    }

    pub fn validator(&mut self, f: impl ValidateFn) {
        self.validators.push(Arc::new(f));
    }

    pub fn query(&mut self, name: impl Into<String>, f: impl QueryFn) {
        if let Some(key) = owned_key(&self.id, &name.into()) {
            self.queries.insert(key, Arc::new(f));
        }
    }

    pub fn converter(&mut self, name: impl Into<String>, f: impl ConvertFn) {
        if let Some(key) = owned_key(&self.id, &name.into()) {
            self.converters.insert(key, Arc::new(f));
        }
    }

    pub fn serializer(&mut self, name: impl Into<String>, f: impl SerFn) {
        if let Some(key) = owned_key(&self.id, &name.into()) {
            self.serializers.insert(key, Arc::new(f));
        }
    }

    pub fn optimizer(&mut self, f: impl OptFn) {
        self.optimizers.push(Arc::new(f));
    }

    pub fn middleware(&mut self, f: impl MwFn) {
        self.middleware.push(Arc::new(f));
    }

    pub fn custom_type(&mut self, name: impl Into<String>, f: impl TypeFn) {
        let name = name.into();
        if name.is_empty() || reserved_id(&name) {
            return;
        }
        self.types.insert(name, Arc::new(f));
    }

    pub fn error_handler(&mut self, f: impl ErrFn) {
        self.errors.push(Arc::new(f));
    }

    pub fn subscribe(&self, channel: impl Into<String>, f: impl BusFn) {
        bus_sub(&self.id, &channel.into(), Arc::new(f));
    }
}

fn owned_key(addon: &str, name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || reserved_id(name) {
        return None;
    }
    if name.contains('.') {
        let prefix = format!("{addon}.");
        if !name.starts_with(&prefix) {
            return None;
        }
        Some(name.to_string())
    } else {
        Some(format!("{addon}.{name}"))
    }
}

pub trait ParserFn: Send + Sync + 'static {
    fn sniff(&self, src: &str) -> bool;
    fn parse(&self, src: &str, opt: &ParseOptions) -> Result<Node, Error>;
}
impl<T> ParserFn for T
where
    T: Fn(&str, &ParseOptions) -> Option<Result<Node, Error>> + Send + Sync + 'static,
{
    fn sniff(&self, src: &str) -> bool {
        matches!(self(src, &ParseOptions::default()), Some(_))
    }
    fn parse(&self, src: &str, opt: &ParseOptions) -> Result<Node, Error> {
        match self(src, opt) {
            Some(r) => r,
            None => Err(Error::bare(ErrorKind::Ext, "このパーサは入力を扱えません")),
        }
    }
}

pub trait FormatFn: Send + Sync + 'static {
    fn format(&self, node: &Node, opts: &EmitOpts) -> Result<String, Error>;
}
impl<F> FormatFn for F
where
    F: Fn(&Node, &EmitOpts) -> Result<String, Error> + Send + Sync + 'static,
{
    fn format(&self, node: &Node, opts: &EmitOpts) -> Result<String, Error> {
        self(node, opts)
    }
}

pub trait ValidateFn: Send + Sync + 'static {
    fn validate(&self, node: &Node) -> Result<(), Error>;
}
impl<F> ValidateFn for F
where
    F: Fn(&Node) -> Result<(), Error> + Send + Sync + 'static,
{
    fn validate(&self, node: &Node) -> Result<(), Error> {
        self(node)
    }
}

pub trait QueryFn: Send + Sync + 'static {
    fn query(&self, node: &Node, expr: &str) -> Result<Node, Error>;
}
impl<F> QueryFn for F
where
    F: Fn(&Node, &str) -> Result<Node, Error> + Send + Sync + 'static,
{
    fn query(&self, node: &Node, expr: &str) -> Result<Node, Error> {
        self(node, expr)
    }
}

pub trait ConvertFn: Send + Sync + 'static {
    fn convert(&self, node: &Node, target: &str) -> Result<Vec<u8>, Error>;
}
impl<F> ConvertFn for F
where
    F: Fn(&Node, &str) -> Result<Vec<u8>, Error> + Send + Sync + 'static,
{
    fn convert(&self, node: &Node, target: &str) -> Result<Vec<u8>, Error> {
        self(node, target)
    }
}

pub trait SerFn: Send + Sync + 'static {
    fn encode(&self, node: &Node) -> Result<Vec<u8>, Error>;
    fn decode(&self, bytes: &[u8]) -> Result<Node, Error>;
}

pub trait OptFn: Send + Sync + 'static {
    fn optimize(&self, node: &mut Node) -> Result<(), Error>;
}
impl<F> OptFn for F
where
    F: Fn(&mut Node) -> Result<(), Error> + Send + Sync + 'static,
{
    fn optimize(&self, node: &mut Node) -> Result<(), Error> {
        self(node)
    }
}

pub struct MwInput<'a> {
    pub src: &'a str,
    pub filename: Option<&'a str>,
}

pub enum MwAction {
    Continue,
    Replace(String),
}

pub trait MwFn: Send + Sync + 'static {
    fn read(&self, input: MwInput<'_>) -> Result<MwAction, Error>;
    fn write(&self, text: &str) -> Result<String, Error>;
}

pub trait TypeFn: Send + Sync + 'static {
    fn check(&self, node: &Node) -> Result<(), Error>;
    fn parse(&self, src: &str) -> Result<Node, Error> {
        let _ = src;
        Err(Error::bare(ErrorKind::Ext, "この型は文字列からは作れません"))
    }
}

pub trait ErrFn: Send + Sync + 'static {
    fn map(&self, err: Error) -> Error;
}
impl<F> ErrFn for F
where
    F: Fn(Error) -> Error + Send + Sync + 'static,
{
    fn map(&self, err: Error) -> Error {
        self(err)
    }
}

pub trait BusFn: Send + Sync + 'static {
    fn recv(&self, from: &str, channel: &str, payload: &Node);
}
impl<F> BusFn for F
where
    F: Fn(&str, &str, &Node) + Send + Sync + 'static,
{
    fn recv(&self, from: &str, channel: &str, payload: &Node) {
        self(from, channel, payload)
    }
}

struct AddonRec {
    id: String,
    version: String,
    depends: Vec<String>,
    parsers: Vec<Arc<dyn ParserFn>>,
    formatters: HashMap<String, Arc<dyn FormatFn>>,
    validators: Vec<Arc<dyn ValidateFn>>,
    queries: HashMap<String, Arc<dyn QueryFn>>,
    converters: HashMap<String, Arc<dyn ConvertFn>>,
    serializers: HashMap<String, Arc<dyn SerFn>>,
    optimizers: Vec<Arc<dyn OptFn>>,
    middleware: Vec<Arc<dyn MwFn>>,
    types: HashMap<String, Arc<dyn TypeFn>>,
    errors: Vec<Arc<dyn ErrFn>>,
}

struct Registry {
    addons: HashMap<String, AddonRec>,
    order: Vec<String>,
    bus: HashMap<String, Vec<(String, Arc<dyn BusFn>)>>,
}

impl Registry {
    fn new() -> Self {
        Self {
            addons: HashMap::new(),
            order: Vec::new(),
            bus: HashMap::new(),
        }
    }
}

pub fn install(addon: impl Addon) -> Result<(), Error> {
    let man = addon.manifest();
    if reserved_id(&man.id) {
        return Err(Error::bare(
            ErrorKind::Ext,
            "この識別子は Core 用に予約されています",
        ));
    }
    if man.id.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_')) {
        return Err(Error::bare(ErrorKind::Ext, "アドオン ID が不正です"));
    }
    let mut reg = Registrar::new(man.id.clone());
    addon.register(&mut reg);
    with_reg(|g| {
        if g.addons.contains_key(&man.id) {
            return Err(Error::bare(ErrorKind::Ext, "同じ ID のアドオンは登録済みです"));
        }
        for dep in &man.depends {
            if !g.addons.contains_key(dep) {
                return Err(Error::bare(
                    ErrorKind::Ext,
                    format!("依存アドオンがありません: {dep}"),
                ));
            }
        }
        g.order.push(man.id.clone());
        g.addons.insert(
            man.id.clone(),
            AddonRec {
                id: man.id,
                version: man.version,
                depends: man.depends,
                parsers: reg.parsers,
                formatters: reg.formatters,
                validators: reg.validators,
                queries: reg.queries,
                converters: reg.converters,
                serializers: reg.serializers,
                optimizers: reg.optimizers,
                middleware: reg.middleware,
                types: reg.types,
                errors: reg.errors,
            },
        );
        Ok(())
    })
}

pub fn uninstall(id: &str) -> Result<(), Error> {
    if reserved_id(id) {
        return Err(Error::bare(ErrorKind::Ext, "Core は削除できません"));
    }
    with_reg(|g| {
        for rec in g.addons.values() {
            if rec.depends.iter().any(|d| d == id) {
                return Err(Error::bare(
                    ErrorKind::Ext,
                    format!("{} が {} に依存しています", rec.id, id),
                ));
            }
        }
        if g.addons.remove(id).is_none() {
            return Err(Error::bare(ErrorKind::Ext, "アドオンがありません"));
        }
        g.order.retain(|x| x != id);
        for list in g.bus.values_mut() {
            list.retain(|(owner, _)| owner != id);
        }
        Ok(())
    })
}

pub fn installed() -> Vec<(String, String)> {
    with_reg(|g| {
        g.order
            .iter()
            .filter_map(|id| g.addons.get(id).map(|a| (a.id.clone(), a.version.clone())))
            .collect()
    })
}

pub fn emit(from: &str, channel: &str, payload: &Node) -> Result<(), Error> {
    if reserved_id(from) {
        return Err(Error::bare(ErrorKind::Ext, "Core 名義では送信できません"));
    }
    let loaded = with_reg(|g| g.addons.contains_key(from));
    if !loaded {
        return Err(Error::bare(ErrorKind::Ext, "未登録のアドオンです"));
    }
    let subs = with_reg(|g| g.bus.get(channel).cloned().unwrap_or_default());
    for (owner, h) in subs {
        if owner != from {
            h.recv(from, channel, payload);
        }
    }
    Ok(())
}

fn bus_sub(owner: &str, channel: &str, h: Arc<dyn BusFn>) {
    if channel.is_empty() || reserved_id(channel) {
        return;
    }
    with_reg(|g| {
        g.bus.entry(channel.to_string()).or_default().push((owner.to_string(), h));
    });
}

pub fn custom(type_id: &str, data: Node) -> Result<Node, Error> {
    let ok = with_reg(|g| g.addons.values().any(|a| a.types.contains_key(type_id)));
    if !ok {
        return Err(Error::bare(ErrorKind::Ext, format!("未知の拡張型です: {type_id}")));
    }
    let mut node = Node::new(
        NodeKind::Object(vec![
            (
                "$fj.type".into(),
                Node::new(NodeKind::Str(type_id.into()), data.span),
            ),
            ("$fj.data".into(), data),
        ]),
        crate::ast::Span::new(0, 0),
    );
    node.ty = Some(crate::ast::TypeExpr::name(type_id));
    Ok(node)
}

pub fn custom_id(node: &Node) -> Option<&str> {
    let NodeKind::Object(es) = &node.kind else {
        return None;
    };
    es.iter().find(|(k, _)| k == "$fj.type")?.1.as_str()
}

pub fn custom_data(node: &Node) -> Option<&Node> {
    let NodeKind::Object(es) = &node.kind else {
        return None;
    };
    es.iter().find(|(k, _)| k == "$fj.data").map(|(_, v)| v)
}

pub(crate) fn rewrite_src(src: &str, opt: &ParseOptions) -> Result<String, Error> {
    let mws: Vec<Arc<dyn MwFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.middleware.clone()))
            .collect()
    });
    let mut cur = src.to_string();
    for mw in mws {
        match mw.read(MwInput {
            src: &cur,
            filename: opt.filename.as_deref(),
        }) {
            Ok(MwAction::Continue) => {}
            Ok(MwAction::Replace(next)) => cur = next,
            Err(e) => return Err(map_err(e)),
        }
    }
    Ok(cur)
}

pub(crate) fn rewrite_out(text: String) -> Result<String, Error> {
    let mws: Vec<Arc<dyn MwFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.middleware.clone()))
            .collect()
    });
    let mut cur = text;
    for mw in mws {
        cur = mw.write(&cur).map_err(map_err)?;
    }
    Ok(cur)
}

pub(crate) fn try_parse(src: &str, opt: &ParseOptions) -> Result<Option<Parsed>, Error> {
    let parsers: Vec<Arc<dyn ParserFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.parsers.clone()))
            .collect()
    });
    for p in parsers {
        if p.sniff(src) {
            let node = p.parse(src, opt).map_err(map_err)?;
            return Ok(Some(Parsed {
                node,
                cfg: crate::ast::Config::default(),
                warnings: Vec::new(),
                aliases: HashMap::new(),
                used_import: true,
                volatile: true,
            }));
        }
    }
    Ok(None)
}

pub(crate) fn after_parse(parsed: &mut Parsed) -> Result<(), Error> {
    let opts: Vec<Arc<dyn OptFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.optimizers.clone()))
            .collect()
    });
    for o in opts {
        o.optimize(&mut parsed.node).map_err(map_err)?;
    }
    let vals: Vec<Arc<dyn ValidateFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.validators.clone()))
            .collect()
    });
    for v in vals {
        v.validate(&parsed.node).map_err(map_err)?;
    }
    Ok(())
}

pub(crate) fn try_format(name: &str, node: &Node, opts: &EmitOpts) -> Result<Option<String>, Error> {
    let hit = with_reg(|g| {
        g.addons
            .values()
            .find_map(|a| a.formatters.get(name).cloned())
    });
    match hit {
        Some(f) => Ok(Some(f.format(node, opts).map_err(map_err)?)),
        None => Ok(None),
    }
}

pub fn query(node: &Node, lang: &str, expr: &str) -> Result<Node, Error> {
    let hit = with_reg(|g| g.addons.values().find_map(|a| a.queries.get(lang).cloned()));
    match hit {
        Some(q) => q.query(node, expr).map_err(map_err),
        None => Err(Error::bare(ErrorKind::Ext, format!("未知のクエリ言語です: {lang}"))),
    }
}

pub fn convert(node: &Node, format: &str) -> Result<Vec<u8>, Error> {
    let hit = with_reg(|g| {
        g.addons
            .values()
            .find_map(|a| a.converters.get(format).cloned())
    });
    match hit {
        Some(c) => c.convert(node, format).map_err(map_err),
        None => Err(Error::bare(ErrorKind::Ext, format!("未知の変換先です: {format}"))),
    }
}

pub fn serialize(name: &str, node: &Node) -> Result<Vec<u8>, Error> {
    let hit = with_reg(|g| {
        g.addons
            .values()
            .find_map(|a| a.serializers.get(name).cloned())
    });
    match hit {
        Some(s) => s.encode(node).map_err(map_err),
        None => Err(Error::bare(ErrorKind::Ext, format!("未知のシリアライザです: {name}"))),
    }
}

pub fn deserialize(name: &str, bytes: &[u8]) -> Result<Node, Error> {
    let hit = with_reg(|g| {
        g.addons
            .values()
            .find_map(|a| a.serializers.get(name).cloned())
    });
    match hit {
        Some(s) => s.decode(bytes).map_err(map_err),
        None => Err(Error::bare(ErrorKind::Ext, format!("未知のシリアライザです: {name}"))),
    }
}

pub(crate) fn has_type(name: &str) -> bool {
    with_reg(|g| g.addons.values().any(|a| a.types.contains_key(name)))
}

pub(crate) fn try_type(name: &str, node: &Node) -> Option<Result<(), Error>> {
    let hit = with_reg(|g| g.addons.values().find_map(|a| a.types.get(name).cloned()));
    hit.map(|t| t.check(node).map_err(map_err))
}

pub(crate) fn map_err(err: Error) -> Error {
    let hs: Vec<Arc<dyn ErrFn>> = with_reg(|g| {
        g.order
            .iter()
            .flat_map(|id| g.addons.get(id).into_iter().flat_map(|a| a.errors.clone()))
            .collect()
    });
    let mut cur = err;
    for h in hs {
        cur = h.map(cur);
        if reserved_id(cur.message.split(':').next().unwrap_or("")) {
            cur.message = "拡張エラー".into();
        }
    }
    if cur.kind != ErrorKind::Ext
        && !matches!(
            cur.kind,
            ErrorKind::Lex
                | ErrorKind::Parse
                | ErrorKind::Type
                | ErrorKind::Directive
                | ErrorKind::Security
                | ErrorKind::Limit
                | ErrorKind::Assert
                | ErrorKind::Io
                | ErrorKind::Binary
        )
    {
        cur.kind = ErrorKind::Ext;
    }
    cur
}

#[doc(hidden)]
pub fn reset_for_tests() {
    with_reg(|g| {
        g.addons.clear();
        g.order.clear();
        g.bus.clear();
    });
}
