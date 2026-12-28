use std::ops::Range;

use gpui_kit::base::SelectableText;
use gpui_kit::{ElementId, HighlightStyle, Hsla, StyledText, rgb, rgba};

/// 轻量词法高亮支持的语言族
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxLang {
    Rust,
    JsTs,
    Python,
    Go,
    CFamily,
    CSharpJava,
    Json,
    Toml,
    Yaml,
    HtmlXml,
    Css,
    Markdown,
    Shell,
    Sql,
    Plain,
}

/// 词法 Token 分类
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    Type,
    String,
    Number,
    Comment,
    MacroOrAttr,
    Key,
}

/// 根据文件路径后缀推断语法语言
pub fn detect_language(path: &str) -> SyntaxLang {
    let file_name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower_name = file_name.to_ascii_lowercase();
    if lower_name == "dockerfile" || lower_name == "makefile" {
        return SyntaxLang::Shell;
    }
    let ext = match lower_name.rsplit_once('.') {
        Some((_, e)) => e,
        None => return SyntaxLang::Plain,
    };
    match ext {
        "rs" => SyntaxLang::Rust,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "vue" | "svelte" => SyntaxLang::JsTs,
        "py" | "pyi" | "pyw" => SyntaxLang::Python,
        "go" => SyntaxLang::Go,
        "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hxx" | "m" | "mm" => SyntaxLang::CFamily,
        "cs" | "java" | "kt" | "kts" | "swift" => SyntaxLang::CSharpJava,
        "json" | "jsonc" | "jsonl" => SyntaxLang::Json,
        "toml" | "ini" | "cfg" => SyntaxLang::Toml,
        "yaml" | "yml" => SyntaxLang::Yaml,
        "html" | "htm" | "xml" | "svg" | "xaml" | "csproj" | "plist" => SyntaxLang::HtmlXml,
        "css" | "scss" | "sass" | "less" => SyntaxLang::Css,
        "md" | "markdown" | "mdx" => SyntaxLang::Markdown,
        "sh" | "bash" | "zsh" | "fish" | "ps1" | "psm1" | "bat" | "cmd" => SyntaxLang::Shell,
        "sql" => SyntaxLang::Sql,
        _ => SyntaxLang::Plain,
    }
}

/// 深浅双主题词法高亮配色（在普通背景与红/绿 Diff 背景下均保持高对比度）
pub fn token_color(kind: TokenKind, is_dark: bool) -> Hsla {
    if is_dark {
        match kind {
            TokenKind::Keyword => rgb(0xC084FC).into(),     // 紫
            TokenKind::Type => rgb(0x38BDF8).into(),        // 天蓝
            TokenKind::String => rgb(0x86EFAC).into(),      // 柔绿
            TokenKind::Number => rgb(0xFDBA74).into(),      // 暖橙
            TokenKind::Comment => rgb(0x94A3B8).into(),     // 灰蓝
            TokenKind::MacroOrAttr => rgb(0xF472B6).into(), // 玫粉
            TokenKind::Key => rgb(0x7DD3FC).into(),         // 浅蓝
        }
    } else {
        match kind {
            TokenKind::Keyword => rgb(0x7E22CE).into(),     // 深紫
            TokenKind::Type => rgb(0x0369A1).into(),        // 深蓝
            TokenKind::String => rgb(0x15803D).into(),      // 深绿
            TokenKind::Number => rgb(0xC2410C).into(),      // 深橙
            TokenKind::Comment => rgb(0x64748B).into(),     // 灰
            TokenKind::MacroOrAttr => rgb(0xBE185D).into(), // 深粉
            TokenKind::Key => rgb(0x0284C7).into(),         // 蓝
        }
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_keyword(lang: SyntaxLang, word: &str) -> bool {
    match lang {
        SyntaxLang::Rust => matches!(
            word,
            "as" | "async"
                | "await"
                | "break"
                | "const"
                | "continue"
                | "crate"
                | "dyn"
                | "else"
                | "enum"
                | "extern"
                | "false"
                | "fn"
                | "for"
                | "if"
                | "impl"
                | "in"
                | "let"
                | "loop"
                | "match"
                | "mod"
                | "move"
                | "mut"
                | "pub"
                | "ref"
                | "return"
                | "self"
                | "Self"
                | "static"
                | "struct"
                | "super"
                | "trait"
                | "true"
                | "type"
                | "unsafe"
                | "use"
                | "where"
                | "while"
        ),
        SyntaxLang::JsTs => matches!(
            word,
            "async"
                | "await"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "enum"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "from"
                | "function"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "instanceof"
                | "interface"
                | "let"
                | "new"
                | "null"
                | "of"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "return"
                | "static"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "type"
                | "typeof"
                | "undefined"
                | "var"
                | "void"
                | "while"
                | "yield"
        ),
        SyntaxLang::Python => matches!(
            word,
            "and" | "as"
                | "assert"
                | "async"
                | "await"
                | "break"
                | "class"
                | "continue"
                | "def"
                | "del"
                | "elif"
                | "else"
                | "except"
                | "False"
                | "finally"
                | "for"
                | "from"
                | "global"
                | "if"
                | "import"
                | "in"
                | "is"
                | "lambda"
                | "None"
                | "nonlocal"
                | "not"
                | "or"
                | "pass"
                | "raise"
                | "return"
                | "self"
                | "True"
                | "try"
                | "while"
                | "with"
                | "yield"
        ),
        SyntaxLang::Go => matches!(
            word,
            "break" | "case"
                | "chan"
                | "const"
                | "continue"
                | "default"
                | "defer"
                | "else"
                | "fallthrough"
                | "false"
                | "for"
                | "func"
                | "go"
                | "goto"
                | "if"
                | "import"
                | "interface"
                | "map"
                | "nil"
                | "package"
                | "range"
                | "return"
                | "select"
                | "struct"
                | "switch"
                | "true"
                | "type"
                | "var"
        ),
        SyntaxLang::CFamily => matches!(
            word,
            "auto" | "bool"
                | "break"
                | "case"
                | "catch"
                | "char"
                | "class"
                | "const"
                | "constexpr"
                | "continue"
                | "default"
                | "delete"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "explicit"
                | "extern"
                | "false"
                | "float"
                | "for"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "namespace"
                | "new"
                | "noexcept"
                | "nullptr"
                | "operator"
                | "override"
                | "private"
                | "protected"
                | "public"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "template"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typedef"
                | "typename"
                | "union"
                | "unsigned"
                | "using"
                | "virtual"
                | "void"
                | "volatile"
                | "while"
        ),
        SyntaxLang::CSharpJava => matches!(
            word,
            "abstract" | "as"
                | "async"
                | "await"
                | "base"
                | "bool"
                | "boolean"
                | "break"
                | "byte"
                | "case"
                | "catch"
                | "char"
                | "class"
                | "const"
                | "continue"
                | "default"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "extends"
                | "false"
                | "final"
                | "finally"
                | "float"
                | "for"
                | "foreach"
                | "if"
                | "implements"
                | "import"
                | "in"
                | "int"
                | "interface"
                | "internal"
                | "is"
                | "long"
                | "namespace"
                | "new"
                | "null"
                | "object"
                | "override"
                | "package"
                | "private"
                | "protected"
                | "public"
                | "readonly"
                | "record"
                | "return"
                | "sealed"
                | "short"
                | "static"
                | "string"
                | "struct"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "throws"
                | "true"
                | "try"
                | "typeof"
                | "using"
                | "val"
                | "var"
                | "virtual"
                | "void"
                | "while"
        ),
        SyntaxLang::Shell => matches!(
            word,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "in"
                | "do"
                | "done"
                | "while"
                | "case"
                | "esac"
                | "function"
                | "return"
                | "export"
                | "local"
                | "set"
                | "echo"
                | "exit"
                | "param"
                | "foreach"
                | "try"
                | "catch"
                | "finally"
        ),
        SyntaxLang::Sql => {
            let up = word.to_ascii_uppercase();
            matches!(
                up.as_str(),
                "SELECT" | "FROM"
                    | "WHERE"
                    | "JOIN"
                    | "LEFT"
                    | "RIGHT"
                    | "INNER"
                    | "OUTER"
                    | "ON"
                    | "AS"
                    | "AND"
                    | "OR"
                    | "NOT"
                    | "IN"
                    | "IS"
                    | "NULL"
                    | "INSERT"
                    | "INTO"
                    | "VALUES"
                    | "UPDATE"
                    | "SET"
                    | "DELETE"
                    | "CREATE"
                    | "TABLE"
                    | "INDEX"
                    | "DROP"
                    | "ALTER"
                    | "ORDER"
                    | "BY"
                    | "GROUP"
                    | "HAVING"
                    | "LIMIT"
                    | "OFFSET"
                    | "DISTINCT"
                    | "UNION"
                    | "CASE"
                    | "WHEN"
                    | "THEN"
                    | "ELSE"
                    | "END"
                    | "PRIMARY"
                    | "KEY"
                    | "FOREIGN"
                    | "DEFAULT"
                    | "TRUE"
                    | "FALSE"
            )
        }
        SyntaxLang::Json | SyntaxLang::Toml | SyntaxLang::Yaml => {
            matches!(word, "true" | "false" | "null" | "yes" | "no")
        }
        _ => false,
    }
}

fn is_builtin_type(lang: SyntaxLang, word: &str) -> bool {
    match lang {
        SyntaxLang::Rust => matches!(
            word,
            "bool" | "char"
                | "str"
                | "u8"
                | "u16"
                | "u32"
                | "u64"
                | "u128"
                | "usize"
                | "i8"
                | "i16"
                | "i32"
                | "i64"
                | "i128"
                | "isize"
                | "f32"
                | "f64"
                | "String"
                | "Vec"
                | "Option"
                | "Result"
                | "Box"
                | "Arc"
                | "Rc"
                | "HashMap"
                | "HashSet"
                | "BTreeMap"
                | "BTreeSet"
                | "Path"
                | "PathBuf"
        ),
        SyntaxLang::JsTs => matches!(
            word,
            "string" | "number"
                | "boolean"
                | "any"
                | "unknown"
                | "never"
                | "object"
                | "Promise"
                | "Array"
                | "Map"
                | "Set"
                | "Record"
                | "Partial"
                | "Required"
        ),
        SyntaxLang::Go => matches!(
            word,
            "string" | "bool"
                | "byte"
                | "rune"
                | "error"
                | "int"
                | "int8"
                | "int16"
                | "int32"
                | "int64"
                | "uint"
                | "uint8"
                | "uint16"
                | "uint32"
                | "uint64"
                | "float32"
                | "float64"
                | "any"
        ),
        SyntaxLang::Python => matches!(
            word,
            "int" | "float" | "str" | "bool" | "list" | "dict" | "set" | "tuple" | "bytes" | "Any"
        ),
        _ => false,
    }
}

/// 对单行代码做轻量词法扫描，返回有序且不重叠的 `(byte_range, TokenKind)` 列表
pub fn highlight_line(line: &str, lang: SyntaxLang) -> Vec<(Range<usize>, TokenKind)> {
    if lang == SyntaxLang::Plain || line.is_empty() {
        return Vec::new();
    }

    // Markdown 快捷规则：标题 / 引用 / 列表前缀 / 行内代码
    if lang == SyntaxLang::Markdown {
        return highlight_markdown_line(line);
    }

    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut out: Vec<(Range<usize>, TokenKind)> = Vec::new();
    let mut i = 0usize;

    // TOML / YAML / INI 节头与键名
    if matches!(lang, SyntaxLang::Toml | SyntaxLang::Yaml) {
        let trimmed_start = bytes.iter().position(|b| !b.is_ascii_whitespace()).unwrap_or(len);
        if lang == SyntaxLang::Toml
            && trimmed_start < len
            && bytes[trimmed_start] == b'['
        {
            if let Some(close) = line[trimmed_start..].find(']') {
                let end = trimmed_start + close + 1;
                out.push((trimmed_start..end, TokenKind::MacroOrAttr));
                i = end;
            }
        } else if trimmed_start < len && bytes[trimmed_start] != b'#' {
            let sep = if lang == SyntaxLang::Toml { b'=' } else { b':' };
            if let Some(pos) = bytes[trimmed_start..].iter().position(|&b| b == sep) {
                let key_end = trimmed_start + pos;
                let key_str = line[trimmed_start..key_end].trim_end();
                if !key_str.is_empty() && !key_str.contains(' ') {
                    out.push((trimmed_start..trimmed_start + key_str.len(), TokenKind::Key));
                    i = key_end + 1;
                }
            }
        }
    }

    let hash_comment = matches!(
        lang,
        SyntaxLang::Python | SyntaxLang::Toml | SyntaxLang::Yaml | SyntaxLang::Shell
    );
    let slash_comment = matches!(
        lang,
        SyntaxLang::Rust
            | SyntaxLang::JsTs
            | SyntaxLang::Go
            | SyntaxLang::CFamily
            | SyntaxLang::CSharpJava
            | SyntaxLang::Json
            | SyntaxLang::Css
    );
    let dash_comment = lang == SyntaxLang::Sql;

    while i < len {
        let b = bytes[i];

        // 行注释
        if slash_comment && i + 1 < len && b == b'/' && bytes[i + 1] == b'/' {
            out.push((i..len, TokenKind::Comment));
            break;
        }
        if slash_comment && i + 1 < len && b == b'/' && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            let end = if i + 1 < len { i + 2 } else { len };
            out.push((start..end, TokenKind::Comment));
            i = end;
            continue;
        }
        if hash_comment && b == b'#' {
            out.push((i..len, TokenKind::Comment));
            break;
        }
        if dash_comment && i + 1 < len && b == b'-' && bytes[i + 1] == b'-' {
            out.push((i..len, TokenKind::Comment));
            break;
        }
        // HTML 注释 <!-- ... -->
        if lang == SyntaxLang::HtmlXml && line[i..].starts_with("<!--") {
            let end = line[i + 4..]
                .find("-->")
                .map(|p| i + 4 + p + 3)
                .unwrap_or(len);
            out.push((i..end, TokenKind::Comment));
            i = end;
            continue;
        }

        // Rust 属性 `#[...]` / C 预处理 `#include`
        if b == b'#' && matches!(lang, SyntaxLang::Rust | SyntaxLang::CFamily) {
            if lang == SyntaxLang::Rust && i + 1 < len && (bytes[i + 1] == b'[' || bytes[i + 1] == b'!') {
                out.push((i..len, TokenKind::MacroOrAttr));
                break;
            }
            if lang == SyntaxLang::CFamily {
                let start = i;
                i += 1;
                while i < len && is_ident_continue(bytes[i]) {
                    i += 1;
                }
                out.push((start..i, TokenKind::MacroOrAttr));
                continue;
            }
        }

        // 装饰器 / 注解 `@decorator`
        if b == b'@' && matches!(lang, SyntaxLang::Python | SyntaxLang::JsTs | SyntaxLang::CSharpJava) {
            let start = i;
            i += 1;
            while i < len && (is_ident_continue(bytes[i]) || bytes[i] == b'.') {
                i += 1;
            }
            if i > start + 1 {
                out.push((start..i, TokenKind::MacroOrAttr));
                continue;
            }
        }

        // HTML/XML 标签名 `<div`, `</div`
        if lang == SyntaxLang::HtmlXml && b == b'<' {
            let mut j = i + 1;
            if j < len && (bytes[j] == b'/' || bytes[j] == b'!') {
                j += 1;
            }
            let tag_start = j;
            while j < len
                && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-' || bytes[j] == b':')
            {
                j += 1;
            }
            if j > tag_start {
                out.push((tag_start..j, TokenKind::Keyword));
                i = j;
                continue;
            }
        }

        // 字符串字面量 `"..."` / `'...'` / `` `...` ``
        if b == b'"'
            || (b == b'`' && matches!(lang, SyntaxLang::JsTs | SyntaxLang::Go | SyntaxLang::Shell))
            || (b == b'\''
                && !matches!(lang, SyntaxLang::Rust)
                && matches!(
                    lang,
                    SyntaxLang::JsTs
                        | SyntaxLang::Python
                        | SyntaxLang::CFamily
                        | SyntaxLang::CSharpJava
                        | SyntaxLang::Toml
                        | SyntaxLang::Yaml
                        | SyntaxLang::HtmlXml
                        | SyntaxLang::Css
                        | SyntaxLang::Shell
                        | SyntaxLang::Sql
                ))
        {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                i += 1;
            }
            // JSON 键名识别：字符串后紧跟 `:`
            let kind = if lang == SyntaxLang::Json && quote == b'"' {
                let mut k = i;
                while k < len && bytes[k].is_ascii_whitespace() {
                    k += 1;
                }
                if k < len && bytes[k] == b':' {
                    TokenKind::Key
                } else {
                    TokenKind::String
                }
            } else {
                TokenKind::String
            };
            out.push((start..i, kind));
            continue;
        }

        // Rust 字符字面量 `'a'`（避免把生命周期 `'a` 误判为字符串）
        if lang == SyntaxLang::Rust && b == b'\'' {
            if i + 2 < len && bytes[i + 1] != b'\\' && bytes[i + 2] == b'\'' {
                out.push((i..i + 3, TokenKind::String));
                i += 3;
                continue;
            }
            if i + 3 < len && bytes[i + 1] == b'\\' && bytes[i + 3] == b'\'' {
                out.push((i..i + 4, TokenKind::String));
                i += 4;
                continue;
            }
        }

        // 数字字面量
        if b.is_ascii_digit()
            && (i == 0 || !is_ident_continue(bytes[i - 1]))
        {
            let start = i;
            i += 1;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_' || bytes[i] == b'.')
            {
                i += 1;
            }
            out.push((start..i, TokenKind::Number));
            continue;
        }

        // 标识符：关键字 / 内置类型 / Rust 宏 `foo!` / 大驼峰类型名
        if is_ident_start(b) {
            let start = i;
            i += 1;
            while i < len && is_ident_continue(bytes[i]) {
                i += 1;
            }
            let word = &line[start..i];
            if lang == SyntaxLang::Rust && i < len && bytes[i] == b'!' {
                out.push((start..i + 1, TokenKind::MacroOrAttr));
                i += 1;
            } else if is_keyword(lang, word) {
                out.push((start..i, TokenKind::Keyword));
            } else if is_builtin_type(lang, word) {
                out.push((start..i, TokenKind::Type));
            } else if matches!(
                lang,
                SyntaxLang::Rust
                    | SyntaxLang::JsTs
                    | SyntaxLang::Go
                    | SyntaxLang::CSharpJava
                    | SyntaxLang::CFamily
            ) && word.len() >= 2
                && word.as_bytes()[0].is_ascii_uppercase()
                && word.bytes().any(|c| c.is_ascii_lowercase())
            {
                out.push((start..i, TokenKind::Type));
            } else if lang == SyntaxLang::Css {
                let mut k = i;
                while k < len && bytes[k] == b'-' {
                    k += 1;
                    while k < len && is_ident_continue(bytes[k]) {
                        k += 1;
                    }
                }
                if k < len && bytes[k] == b':' {
                    out.push((start..k, TokenKind::Key));
                    i = k;
                }
            }
            continue;
        }

        // 非 ASCII 字符按 UTF-8 步进，确保切片永远落在字符边界
        if b >= 0x80 {
            let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
            i += ch_len;
        } else {
            i += 1;
        }
    }

    out
}

fn highlight_markdown_line(line: &str) -> Vec<(Range<usize>, TokenKind)> {
    let mut out = Vec::new();
    let trimmed = line.trim_start();
    let lead = line.len() - trimmed.len();
    if trimmed.starts_with('#') {
        out.push((lead..line.len(), TokenKind::Keyword));
        return out;
    }
    if trimmed.starts_with("```") {
        out.push((lead..line.len(), TokenKind::MacroOrAttr));
        return out;
    }
    if trimmed.starts_with('>') {
        out.push((lead..line.len(), TokenKind::Comment));
        return out;
    }
    // 行内反引号代码段
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            if let Some(rel_end) = line[i + 1..].find('`') {
                let end = i + 1 + rel_end + 1;
                out.push((i..end, TokenKind::String));
                i = end;
                continue;
            }
        }
        i += line[i..].chars().next().map_or(1, char::len_utf8);
    }
    out
}

/// 将行切分为词级 Token（标识符/数字、空白、单个标点/中文字符），用于行内差异比对
fn tokenize_for_intraline(s: &str) -> Vec<Range<usize>> {
    let mut tokens = Vec::new();
    let mut iter = s.char_indices().peekable();
    while let Some((start, ch)) = iter.next() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            let mut end = start + ch.len_utf8();
            while let Some(&(next_i, next_ch)) = iter.peek() {
                if next_ch.is_ascii_alphanumeric() || next_ch == '_' {
                    end = next_i + next_ch.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            tokens.push(start..end);
        } else if ch.is_whitespace() {
            let mut end = start + ch.len_utf8();
            while let Some(&(next_i, next_ch)) = iter.peek() {
                if next_ch.is_whitespace() {
                    end = next_i + next_ch.len_utf8();
                    iter.next();
                } else {
                    break;
                }
            }
            tokens.push(start..end);
        } else {
            tokens.push(start..start + ch.len_utf8());
        }
    }
    tokens
}

fn merge_adjacent_ranges(ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(ranges.len());
    for r in ranges {
        if r.start >= r.end {
            continue;
        }
        if let Some(last) = merged.last_mut()
            && last.end >= r.start
        {
            last.end = last.end.max(r.end);
            continue;
        }
        merged.push(r);
    }
    merged
}

/// 计算一对删/增行之间的行内词级差异区间（UTF-8 字节范围）。
/// 返回 `(old_changed_ranges, new_changed_ranges)`。
pub fn compute_intraline_diff(old: &str, new: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if old == new || old.is_empty() || new.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let old_toks = tokenize_for_intraline(old);
    let new_toks = tokenize_for_intraline(new);

    // 1. 裁剪相同前后缀，大幅缩小 LCS 规模
    let mut prefix = 0usize;
    while prefix < old_toks.len()
        && prefix < new_toks.len()
        && old[old_toks[prefix].clone()] == new[new_toks[prefix].clone()]
    {
        prefix += 1;
    }

    let mut suffix = 0usize;
    while suffix + prefix < old_toks.len()
        && suffix + prefix < new_toks.len()
        && old[old_toks[old_toks.len() - 1 - suffix].clone()]
            == new[new_toks[new_toks.len() - 1 - suffix].clone()]
    {
        suffix += 1;
    }

    let old_mid = &old_toks[prefix..old_toks.len() - suffix];
    let new_mid = &new_toks[prefix..new_toks.len() - suffix];
    if old_mid.is_empty() && new_mid.is_empty() {
        return (Vec::new(), Vec::new());
    }

    // 超长压缩行回退为直接高亮差异中段，避免 O(N*M) 拖慢渲染
    const MAX_LCS_CELLS: usize = 40_000;
    if old_mid.len().saturating_mul(new_mid.len()) > MAX_LCS_CELLS {
        let old_r = if let (Some(first), Some(last)) = (old_mid.first(), old_mid.last()) {
            vec![first.start..last.end]
        } else {
            Vec::new()
        };
        let new_r = if let (Some(first), Some(last)) = (new_mid.first(), new_mid.last()) {
            vec![first.start..last.end]
        } else {
            Vec::new()
        };
        return (old_r, new_r);
    }

    // 2. 标准 LCS 动态规划
    let n = old_mid.len();
    let m = new_mid.len();
    let cols = m + 1;
    let mut dp = vec![0u16; (n + 1) * cols];
    for i in (0..n).rev() {
        let o_str = &old[old_mid[i].clone()];
        for j in (0..m).rev() {
            dp[i * cols + j] = if o_str == &new[new_mid[j].clone()] {
                dp[(i + 1) * cols + (j + 1)] + 1
            } else {
                dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
            };
        }
    }

    let mut old_changed = Vec::new();
    let mut new_changed = Vec::new();
    let mut i = 0;
    let mut j = 0;
    while i < n && j < m {
        if old[old_mid[i].clone()] == new[new_mid[j].clone()] {
            i += 1;
            j += 1;
        } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
            old_changed.push(old_mid[i].clone());
            i += 1;
        } else {
            new_changed.push(new_mid[j].clone());
            j += 1;
        }
    }
    while i < n {
        old_changed.push(old_mid[i].clone());
        i += 1;
    }
    while j < m {
        new_changed.push(new_mid[j].clone());
        j += 1;
    }

    (
        merge_adjacent_ranges(old_changed),
        merge_adjacent_ranges(new_changed),
    )
}

/// 在单行中执行不区分大小写的子串查找，返回所有命中的 UTF-8 字节区间
pub fn find_search_matches(line: &str, query: &str) -> Vec<Range<usize>> {
    let q = query.trim();
    if q.is_empty() || line.is_empty() {
        return Vec::new();
    }
    let q_lower = q.to_lowercase();
    let mut matches = Vec::new();

    // 逐字符映射小写后的偏移，确保大小写长度不同时仍安全落在原字符串 UTF-8 边界
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let q_chars: Vec<char> = q_lower.chars().collect();
    if q_chars.is_empty() || chars.len() < q_chars.len() {
        return matches;
    }
    let line_lower_chars: Vec<char> = chars
        .iter()
        .map(|(_, c)| c.to_lowercase().next().unwrap_or(*c))
        .collect();

    let mut idx = 0usize;
    while idx + q_chars.len() <= line_lower_chars.len() {
        if line_lower_chars[idx..idx + q_chars.len()] == q_chars[..] {
            let start_byte = chars[idx].0;
            let end_idx = idx + q_chars.len();
            let end_byte = if end_idx < chars.len() {
                chars[end_idx].0
            } else {
                line.len()
            };
            matches.push(start_byte..end_byte);
            idx = end_idx;
        } else {
            idx += 1;
        }
    }
    matches
}

/// 计算合并后的词法前景色、行内差异背景色与搜索命中背景色高亮区间
pub fn build_line_highlights_with_active_match(
    text: &str,
    lang: SyntaxLang,
    intraline_ranges: &[Range<usize>],
    search_query: &str,
    active_match_in_line: Option<usize>,
    line_origin: char,
    is_dark: bool,
) -> Vec<(Range<usize>, HighlightStyle)> {
    if text.is_empty() {
        return Vec::new();
    }

    let syntax_spans = highlight_line(text, lang);
    let search_spans = find_search_matches(text, search_query);

    if syntax_spans.is_empty() && intraline_ranges.is_empty() && search_spans.is_empty() {
        return Vec::new();
    }

    let intraline_bg: Option<Hsla> = match line_origin {
        '+' => Some(if is_dark {
            rgba(0x15803DB8).into()
        } else {
            rgba(0x86EFACFF).into()
        }),
        '-' => Some(if is_dark {
            rgba(0xB91C1CB8).into()
        } else {
            rgba(0xFCA5A5FF).into()
        }),
        _ => None,
    };

    let search_bg: Hsla = if is_dark {
        rgba(0xCA8A04CC).into()
    } else {
        rgba(0xFDE047FF).into()
    };
    let active_search_bg: Hsla = if is_dark {
        rgba(0xEA580CFF).into()
    } else {
        rgba(0xF97316FF).into()
    };
    let active_search_fg: Hsla = rgb(0xFFFFFF).into();

    // 收集所有分割边界，确保输出给 GPUI 的高亮区间严格递增且无重叠
    let mut boundaries: Vec<usize> = Vec::with_capacity(
        (syntax_spans.len() + intraline_ranges.len() + search_spans.len()) * 2 + 2,
    );
    for (r, _) in &syntax_spans {
        if r.start < r.end && r.end <= text.len() {
            boundaries.push(r.start);
            boundaries.push(r.end);
        }
    }
    for r in intraline_ranges {
        if r.start < r.end && r.end <= text.len() {
            boundaries.push(r.start);
            boundaries.push(r.end);
        }
    }
    for r in &search_spans {
        if r.start < r.end && r.end <= text.len() {
            boundaries.push(r.start);
            boundaries.push(r.end);
        }
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
    for pair in boundaries.windows(2) {
        let start = pair[0];
        let end = pair[1];
        if start >= end || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            continue;
        }
        let mut style = HighlightStyle::default();
        let mut has_style = false;

        if let Some((_, kind)) = syntax_spans
            .iter()
            .find(|(r, _)| r.start <= start && r.end >= end)
        {
            style.color = Some(token_color(*kind, is_dark));
            has_style = true;
        }

        if let Some(bg) = intraline_bg
            && intraline_ranges
                .iter()
                .any(|r| r.start <= start && r.end >= end)
        {
            style.background_color = Some(bg);
            has_style = true;
        }

        if let Some((hit_idx, _)) = search_spans
            .iter()
            .enumerate()
            .find(|(_, r)| r.start <= start && r.end >= end)
        {
            if active_match_in_line == Some(hit_idx) {
                style.background_color = Some(active_search_bg);
                style.color = Some(active_search_fg);
            } else {
                style.background_color = Some(search_bg);
            }
            has_style = true;
        }

        if has_style {
            highlights.push((start..end, style));
        }
    }

    highlights
}

/// 将词法前景色、行内差异背景色、搜索命中背景色合并为 GPUI `StyledText`（支持对当前激活命中项使用更醒目的高亮底色）
pub fn build_styled_line_with_active_match(
    text: &str,
    lang: SyntaxLang,
    intraline_ranges: &[Range<usize>],
    search_query: &str,
    active_match_in_line: Option<usize>,
    line_origin: char,
    is_dark: bool,
) -> StyledText {
    if text.is_empty() {
        return StyledText::new(" ");
    }

    let highlights = build_line_highlights_with_active_match(
        text,
        lang,
        intraline_ranges,
        search_query,
        active_match_in_line,
        line_origin,
        is_dark,
    );

    if highlights.is_empty() {
        StyledText::new(text.to_string())
    } else {
        StyledText::new(text.to_string()).with_highlights(highlights)
    }
}

/// 显式 `document_order` 的起始基数：避开框架为 `.in_paint_order()` 文本分配的连续小整数序号，
/// 防止显式排序行与绘制序文本的序号区间互相穿插。
pub(crate) const SELECTABLE_LINE_ORDER_BASE: u64 = 1 << 40;

/// 构造支持鼠标拖拽划选与 Ctrl+C 复制的语法高亮代码行
pub fn build_selectable_line(
    id: impl Into<ElementId>,
    text: &str,
    lang: SyntaxLang,
    intraline_ranges: &[Range<usize>],
    search_query: &str,
    line_origin: char,
    is_dark: bool,
) -> SelectableText {
    build_selectable_line_with_active_match(
        id,
        text,
        lang,
        intraline_ranges,
        search_query,
        None,
        line_origin,
        is_dark,
    )
}

/// 构造支持鼠标拖拽划选与 Ctrl+C 复制的语法高亮代码行（支持激活搜索命中底色）
#[allow(clippy::too_many_arguments)]
pub fn build_selectable_line_with_active_match(
    id: impl Into<ElementId>,
    text: &str,
    lang: SyntaxLang,
    intraline_ranges: &[Range<usize>],
    search_query: &str,
    active_match_in_line: Option<usize>,
    line_origin: char,
    is_dark: bool,
) -> SelectableText {
    if text.is_empty() {
        return SelectableText::new(id, " ");
    }

    let highlights = build_line_highlights_with_active_match(
        text,
        lang,
        intraline_ranges,
        search_query,
        active_match_in_line,
        line_origin,
        is_dark,
    );

    let el = SelectableText::new(id, text.to_string());
    if highlights.is_empty() {
        el
    } else {
        el.highlights(highlights)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_language_recognizes_common_extensions() {
        assert_eq!(detect_language("src/main.rs"), SyntaxLang::Rust);
        assert_eq!(detect_language("web/App.tsx"), SyntaxLang::JsTs);
        assert_eq!(detect_language("scripts/build.py"), SyntaxLang::Python);
        assert_eq!(detect_language("Cargo.toml"), SyntaxLang::Toml);
        assert_eq!(detect_language("README.md"), SyntaxLang::Markdown);
        assert_eq!(detect_language("notes.unknown"), SyntaxLang::Plain);
    }

    #[test]
    fn highlight_rust_line_marks_keywords_strings_and_comments() {
        let line = r#"pub fn greet(name: &str) -> String { format!("hi") } // 注释"#;
        let spans = highlight_line(line, SyntaxLang::Rust);
        assert!(spans.iter().any(|(r, k)| &line[r.clone()] == "pub" && *k == TokenKind::Keyword));
        assert!(spans.iter().any(|(r, k)| &line[r.clone()] == "String" && *k == TokenKind::Type));
        assert!(spans.iter().any(|(r, k)| &line[r.clone()] == "format!" && *k == TokenKind::MacroOrAttr));
        assert!(spans.iter().any(|(r, k)| &line[r.clone()] == "\"hi\"" && *k == TokenKind::String));
        assert!(spans.iter().any(|(r, k)| line[r.clone()].starts_with("//") && *k == TokenKind::Comment));
    }

    #[test]
    fn intraline_diff_isolates_changed_identifier() {
        let old = "let count = old_value + 1;";
        let new = "let count = new_value + 1;";
        let (old_r, new_r) = compute_intraline_diff(old, new);
        assert_eq!(old_r.len(), 1);
        assert_eq!(new_r.len(), 1);
        assert_eq!(&old[old_r[0].clone()], "old_value");
        assert_eq!(&new[new_r[0].clone()], "new_value");
    }

    #[test]
    fn intraline_diff_handles_utf8_chinese_safely() {
        let old = "状态：加载中";
        let new = "状态：已完成";
        let (old_r, new_r) = compute_intraline_diff(old, new);
        assert_eq!(old_r.len(), 1);
        assert_eq!(new_r.len(), 1);
        assert_eq!(&old[old_r[0].clone()], "加载中");
        assert_eq!(&new[new_r[0].clone()], "已完成");
    }

    #[test]
    fn search_matches_case_insensitive_utf8() {
        let line = "Hello Tine，欢迎使用 TINE！";
        let hits = find_search_matches(line, "tine");
        assert_eq!(hits.len(), 2);
        assert_eq!(&line[hits[0].clone()], "Tine");
        assert_eq!(&line[hits[1].clone()], "TINE");
    }

    #[test]
    fn merged_highlights_are_sorted_disjoint_and_utf8_aligned() {
        let text = "let 变量 = \"中文\"; // tine";
        let intraline = vec![4..13, 4..7];
        let query = "tine";
        let hits = find_search_matches(text, query);
        assert_eq!(hits.len(), 1);

        let highlights = build_line_highlights_with_active_match(
            text,
            SyntaxLang::Rust,
            &intraline,
            query,
            Some(0),
            '+',
            true,
        );
        assert!(!highlights.is_empty());
        let mut prev_end = 0;
        for (range, _) in &highlights {
            assert!(range.start < range.end && range.end <= text.len());
            assert!(text.is_char_boundary(range.start) && text.is_char_boundary(range.end));
            assert!(range.start >= prev_end, "高亮区间必须有序且不重叠");
            prev_end = range.end;
        }
        assert!(highlights.iter().any(|(r, style)| {
            r == &hits[0] && style.color.is_some() && style.background_color.is_some()
        }));
    }

    #[test]
    fn selectable_and_styled_builders_handle_empty_and_plain_text() {
        let _empty_selectable = build_selectable_line("empty", "", SyntaxLang::Plain, &[], "", ' ', false);
        let _empty_styled = build_styled_line_with_active_match(
            "",
            SyntaxLang::Plain,
            &[],
            "",
            None,
            ' ',
            false,
        );
        let plain = "plain text without tokens";
        let highlights = build_line_highlights_with_active_match(
            plain,
            SyntaxLang::Plain,
            &[],
            "",
            None,
            ' ',
            false,
        );
        assert!(highlights.is_empty());
        let _selectable = build_selectable_line(
            "plain",
            plain,
            SyntaxLang::Plain,
            &[],
            "",
            ' ',
            false,
        );
    }
}
