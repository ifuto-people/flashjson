use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Lex,
    Parse,
    Type,
    Directive,
    Security,
    Limit,
    Assert,
    Io,
    Binary,
    Ext,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub message: String,
    pub line: u32,
    pub column: u32,
    pub offset: usize,
}

impl Error {
    pub fn at(kind: ErrorKind, message: impl Into<String>, offset: usize, src: &str) -> Self {
        let (line, column) = line_col(src, offset);
        Self {
            kind,
            message: message.into(),
            line,
            column,
            offset,
        }
    }

    pub fn bare(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            line: 1,
            column: 1,
            offset: 0,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}行{}列: {}",
            self.kind.label(),
            self.line,
            self.column,
            self.message
        )
    }
}

impl std::error::Error for Error {}

impl ErrorKind {
    fn label(self) -> &'static str {
        match self {
            Self::Lex => "字句エラー",
            Self::Parse => "構文エラー",
            Self::Type => "型エラー",
            Self::Directive => "宣言エラー",
            Self::Security => "セキュリティエラー",
            Self::Limit => "制限エラー",
            Self::Assert => "表明エラー",
            Self::Io => "入出力エラー",
            Self::Binary => "バイナリエラー",
            Self::Ext => "拡張エラー",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub message: String,
    pub line: u32,
    pub column: u32,
}

impl Warning {
    pub fn at(message: impl Into<String>, offset: usize, src: &str) -> Self {
        let (line, column) = line_col(src, offset);
        Self {
            message: message.into(),
            line,
            column,
        }
    }
}

impl fmt::Display for Warning {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "警告: {}行{}列: {}",
            self.line, self.column, self.message
        )
    }
}

pub fn line_col(src: &str, offset: usize) -> (u32, u32) {
    let offset = offset.min(src.len());
    let mut line = 1u32;
    let mut col = 1u32;
    for (i, c) in src.char_indices() {
        if i >= offset {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}
