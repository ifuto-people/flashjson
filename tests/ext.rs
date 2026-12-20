use flashjson::ext::{
    install, installed, uninstall, Addon, Manifest, MwAction, MwFn, MwInput, Registrar, SerFn,
    TypeFn, LICENSE,
};
use flashjson::{from_str, Error, ErrorKind, Node, NodeKind, Span};
use std::sync::{Mutex, MutexGuard};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn exclusive() -> MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct EchoParser;

impl Addon for EchoParser {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "echo.parse".into(),
            version: "1".into(),
            depends: vec![],
        }
    }
    fn register(&self, api: &mut Registrar) {
        api.parser_fn(
            |src| src.starts_with("%%echo "),
            |src, _| {
                let rest = src.trim_start_matches("%%echo ").trim();
                Ok(Node::new(
                    NodeKind::Str(rest.to_string()),
                    Span::new(0, rest.len() as u32),
                ))
            },
        );
    }
}

struct FlipMw;

impl MwFn for FlipMw {
    fn read(&self, input: MwInput<'_>) -> Result<MwAction, Error> {
        if input.src.starts_with("%%flip") {
            Ok(MwAction::Replace("{\"k\":1}".into()))
        } else {
            Ok(MwAction::Continue)
        }
    }
    fn write(&self, text: &str) -> Result<String, Error> {
        Ok(text.to_string())
    }
}

struct FlipAddon;
impl Addon for FlipAddon {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "flip.mw".into(),
            version: "1".into(),
            depends: vec![],
        }
    }
    fn register(&self, api: &mut Registrar) {
        api.middleware(FlipMw);
    }
}

struct TagType;
impl TypeFn for TagType {
    fn check(&self, node: &Node) -> Result<(), Error> {
        match &node.kind {
            NodeKind::Str(s) if s.starts_with("tag:") => Ok(()),
            _ => Err(Error::bare(ErrorKind::Type, "tag ではありません")),
        }
    }
}

struct TagAddon;
impl Addon for TagAddon {
    fn manifest(&self) -> Manifest {
        Manifest {
            id: "tag.type".into(),
            version: "1".into(),
            depends: vec![],
        }
    }
    fn register(&self, api: &mut Registrar) {
        api.custom_type("tagid", TagType);
        api.formatter("pretty", |node: &Node, _: &flashjson::EmitOpts| match &node.kind {
            NodeKind::Str(s) => Ok(format!("pretty:{s}")),
            _ => Ok("pretty".into()),
        });
        api.validator(|node: &Node| {
            if matches!(node.kind, NodeKind::Array(_)) {
                Err(Error::bare(ErrorKind::Ext, "配列は不可"))
            } else {
                Ok(())
            }
        });
        api.query("pick", |node: &Node, expr: &str| {
            if let NodeKind::Object(es) = &node.kind {
                if let Some((_, v)) = es.iter().find(|(k, _)| k == expr) {
                    return Ok(v.clone());
                }
            }
            Err(Error::bare(ErrorKind::Ext, "キーがありません"))
        });
        api.converter("lines", |node: &Node, _: &str| match &node.kind {
            NodeKind::Str(s) => Ok(s.as_bytes().to_vec()),
            _ => Err(Error::bare(ErrorKind::Ext, "文字列が必要です")),
        });
        api.optimizer(|node: &mut Node| {
            if let NodeKind::Str(s) = &node.kind {
                let t = s.trim().to_string();
                node.kind = NodeKind::Str(t);
            }
            Ok(())
        });
        api.error_handler(|e: Error| {
            if e.message.contains("配列は不可") {
                Error::bare(ErrorKind::Ext, "validator.array")
            } else {
                e
            }
        });
        api.serializer("blob", BlobSer);
        api.subscribe("demo.chan", |_from: &str, _ch: &str, _n: &Node| {});
    }
}

struct BlobSer;
impl SerFn for BlobSer {
    fn encode(&self, node: &Node) -> Result<Vec<u8>, Error> {
        match &node.kind {
            NodeKind::Str(s) => {
                let mut o = b"BLOB".to_vec();
                o.extend_from_slice(s.as_bytes());
                Ok(o)
            }
            _ => Err(Error::bare(ErrorKind::Ext, "文字列が必要です")),
        }
    }
    fn decode(&self, bytes: &[u8]) -> Result<Node, Error> {
        if !bytes.starts_with(b"BLOB") {
            return Err(Error::bare(ErrorKind::Ext, "BLOB ではありません"));
        }
        let s = std::str::from_utf8(&bytes[4..]).unwrap();
        Ok(Node::new(NodeKind::Str(s.into()), Span::new(0, 0)))
    }
}

#[test]
fn license_is_fixed() {
    assert!(LICENSE.contains("ifuto-people"));
    assert!(flashjson::ext::license().contains("FlashJson License 1.0"));
}

#[test]
fn reserved_ids_rejected() {
    let _g = exclusive();
    flashjson::ext::reset_for_tests();
    struct Core;
    impl Addon for Core {
        fn manifest(&self) -> Manifest {
            Manifest {
                id: "flashjson.core".into(),
                version: "1".into(),
                depends: vec![],
            }
        }
        fn register(&self, _: &mut Registrar) {}
    }
    let e = install(Core).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Ext);
}

#[test]
fn parser_middleware_type_and_bus() {
    let _g = exclusive();
    flashjson::ext::reset_for_tests();
    install(EchoParser).unwrap();
    install(FlipAddon).unwrap();
    install(TagAddon).unwrap();
    let doc = from_str("%%echo  hi  ").unwrap();
    assert_eq!(doc.to_value().as_str(), Some("hi"));
    let flipped = from_str("%%flip").unwrap();
    assert_eq!(flipped.pointer("/k").unwrap().as_i64(), Some(1));
    let tagged = from_str("\"tag:1\" as tagid").unwrap();
    assert_eq!(tagged.to_value().as_str(), Some("tag:1"));
    assert!(from_str("\"x\" as tagid").is_err());
    let obj = from_str("{\"a\":2}").unwrap();
    let q = flashjson::ext::query(&obj.to_value(), "tag.type.pick", "a").unwrap();
    assert_eq!(q.as_i64(), Some(2));
    let raw = flashjson::ext::serialize("tag.type.blob", &from_str("\"z\"").unwrap().to_value()).unwrap();
    let back = flashjson::ext::deserialize("tag.type.blob", &raw).unwrap();
    assert_eq!(back.as_str(), Some("z"));
    let conv = flashjson::ext::convert(&from_str("\"abc\"").unwrap().to_value(), "tag.type.lines").unwrap();
    assert_eq!(conv, b"abc");
    match from_str("[1]") {
        Err(arr_err) => assert_eq!(arr_err.message, "validator.array"),
        Ok(_) => panic!("配列は拒否される"),
    }
    let list = installed();
    assert!(list.iter().any(|(id, _)| id == "tag.type"));
    uninstall("echo.parse").unwrap();
    uninstall("flip.mw").unwrap();
    let ping = Node::new(NodeKind::Str("ping".into()), Span::new(0, 0));
    flashjson::ext::emit("tag.type", "demo.chan", &ping).unwrap();
    uninstall("tag.type").unwrap();
    assert!(installed().is_empty());
}

#[test]
fn cannot_uninstall_core() {
    let _g = exclusive();
    flashjson::ext::reset_for_tests();
    assert!(uninstall("core").is_err());
    assert!(uninstall("flashjson").is_err());
}
