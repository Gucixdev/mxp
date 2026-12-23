//! Secrets in source code: found while indexing, never stored in a shard and never printed by a tool.
//!
//! No regex crate: three plain rules over one line at a time.
//! 1. a known token shape (`ghp_...`, `sk-...`, `AKIA...`, a JWT, a PEM private key);
//! 2. a secret-sounding word (`password`, `token`, `api_key`...) followed by `=`, `:` or `is` and a value that does
//!    not look like a word or a type (it has a digit or a symbol, or it is a quoted mixed-case string);
//! 3. a long quoted literal with upper case, lower case, a digit and high entropy (random, not a hex hash).
//! It is a heuristic: it will miss some and flag some. A flagged value is replaced by `MASK` everywhere graphify
//! shows text; `findings` lists where they are (file:line and kind, never the value).

pub const MASK: &str = "«secret»";

/// bump when the rules change: shards are rebuilt (see `store::LAYOUT`)
pub const VERSION: i64 = 2;

type Span = (usize, usize, &'static str);

/// (prefix, shortest tail after it, what it is). The character before the prefix must not be a letter or digit.
const PREFIXES: &[(&str, usize, &str)] = &[
    ("sk-", 20, "api key"),
    ("sk_live_", 16, "stripe key"),
    ("rk_live_", 16, "stripe key"),
    ("ghp_", 20, "github token"),
    ("gho_", 20, "github token"),
    ("ghu_", 20, "github token"),
    ("ghs_", 20, "github token"),
    ("ghr_", 20, "github token"),
    ("github_pat_", 22, "github token"),
    ("glpat-", 18, "gitlab token"),
    ("xoxb-", 10, "slack token"),
    ("xoxp-", 10, "slack token"),
    ("xoxa-", 10, "slack token"),
    ("xoxs-", 10, "slack token"),
    ("xoxr-", 10, "slack token"),
    ("AKIA", 16, "aws key id"),
    ("ASIA", 16, "aws key id"),
    ("AIza", 30, "google key"),
    ("npm_", 30, "npm token"),
    ("hf_", 30, "hugging face token"),
    ("eyJ", 20, "jwt"),
];

const KEYWORDS: &[&str] = &["password", "passwd", "passphrase", "secret", "token", "apikey", "api_key", "api-key", "private_key", "privatekey", "credential", "bearer", "auth_key", "authkey", "pwd"];

/// Words that mean the value is a placeholder, not a secret.
const PLACEHOLDERS: &[&str] = &["example", "changeme", "your", "xxxx", "****", "placeholder", "dummy", "redacted"];

/// Files that hold secrets by their name: never indexed, whatever the language.
pub fn sensitive_file(rel: &str) -> bool {
    let base = rel.rsplit('/').next().unwrap_or(rel).to_ascii_lowercase();
    base.starts_with(".env")
        || [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore"].iter().any(|e| base.ends_with(e))
        || [".netrc", ".npmrc", ".pypirc", ".secrets", "id_rsa", "id_dsa", "id_ecdsa", "id_ed25519", "credentials", "credentials.json", "secrets.json", "secrets.yaml", "secrets.yml", "secrets.toml", "service-account.json"].contains(&base.as_str())
}

fn is_tok(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// `ABCDEFG...`, `0123456789`: an alphabet table, not a key
fn sequential(s: &str) -> bool {
    s.as_bytes().windows(2).filter(|w| w[1] == w[0] + 1).count() >= 8
}

fn entropy(s: &str) -> f64 {
    let mut n = [0u32; 256];
    for b in s.bytes() {
        n[b as usize] += 1;
    }
    let l = s.len() as f64;
    n.iter().filter(|&&c| c > 0).map(|&c| { let p = c as f64 / l; -p * p.log2() }).sum()
}

/// Does a value read like a password or key rather than a word, a type or a path?
fn looks_secret(v: &str, quoted: bool) -> bool {
    if v.chars().count() < 6 || v.contains(|c: char| c.is_whitespace() || "${}()<>%".contains(c)) {
        return false;
    }
    if v.starts_with(['/', '.', '~']) || v.contains("::") || (v.contains("://") && !v.contains('@')) {
        return false;
    }
    let low = v.to_ascii_lowercase();
    if PLACEHOLDERS.iter().any(|p| low.contains(p)) {
        return false;
    }
    if v.bytes().all(|b| b.is_ascii_uppercase() || b == b'_') {
        return false; // a constant's name, e.g. the environment variable the real value is read from
    }
    let digit = v.bytes().any(|b| b.is_ascii_digit());
    // `_ - . / :` join words in names and paths; the other symbols are what passwords have and identifiers do not
    let symbol = v.bytes().any(|b| !b.is_ascii_alphanumeric() && !b"_-./:".contains(&b));
    let mixed = v.bytes().any(|b| b.is_ascii_uppercase()) && v.bytes().any(|b| b.is_ascii_lowercase());
    if quoted { digit || symbol || mixed } else { digit && v.len() >= 8 }
}

/// The value after a secret-sounding word at byte `i`: `= "v"`, `: v`, `is v`, `: &str = "v"`, `"key": "v"`.
fn value_after(b: &[u8], mut i: usize) -> Option<(usize, usize, bool)> {
    let skip_ws = |mut i: usize| { while i < b.len() && (b[i] == b' ' || b[i] == b'\t') { i += 1; } i };
    while i < b.len() && (is_tok(b[i]) || b[i] == b'.') {
        i += 1; // rest of the identifier: password_hash, token_url
    }
    while i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
        i += 1; // closing quote of a JSON or YAML key
    }
    i = skip_ws(i);
    if b[i..].starts_with(b"==") || b[i..].starts_with(b"!=") {
        return None;
    }
    if b.get(i) == Some(&b'=') || b[i..].starts_with(b":=") {
        i += if b[i] == b'=' { 1 } else { 2 };
        if b.get(i) == Some(&b'>') {
            i += 1;
        }
    } else if b.get(i) == Some(&b':') {
        // `name: type = value`: take the `=` if only type-like text lies between
        let eq = b[i + 1..].iter().take(40).position(|&c| c == b'=');
        match eq {
            Some(k) if b[i + 1..i + 1 + k].iter().all(|&c| c.is_ascii_alphanumeric() || b" _&<>[],':?*".contains(&c)) => i += k + 2,
            _ => i += 1,
        }
    } else if b[i..].starts_with(b"is ") || b[i..].starts_with(b"are ") || b[i..].starts_with(b"was ") {
        while i < b.len() && b[i] != b' ' {
            i += 1;
        }
    } else {
        return None;
    }
    i = skip_ws(i);
    let first = *b.get(i)?;
    if first == b'"' || first == b'\'' || first == b'`' {
        let end = b[i + 1..].iter().position(|&c| c == first).map(|k| i + 1 + k).unwrap_or(b.len());
        return Some((i + 1, end, true));
    }
    let mut e = i;
    while e < b.len() && (b[e].is_ascii_alphanumeric() || b"_-+/@!#^*~".contains(&b[e])) {
        e += 1; // no `.`: `req.uri()` and `app.token` are code, and a sentence's full stop is not part of the value
    }
    Some((i, e, false))
}

fn merge(mut v: Vec<Span>) -> Vec<Span> {
    v.sort_by_key(|s| (s.0, s.1));
    let mut out: Vec<Span> = Vec::new();
    for s in v {
        match out.last_mut() {
            Some(l) if s.0 <= l.1 => l.1 = l.1.max(s.1),
            _ => out.push(s),
        }
    }
    out
}

/// Byte ranges of the secrets in one line.
fn spans(line: &str) -> Vec<Span> {
    let b = line.as_bytes();
    let mut out: Vec<Span> = Vec::new();
    if b.len() < 6 {
        return out;
    }
    for &(p, min, kind) in PREFIXES {
        let mut from = 0;
        while let Some(i) = line[from..].find(p) {
            let s = from + i;
            from = s + p.len();
            if s > 0 && b[s - 1].is_ascii_alphanumeric() {
                continue;
            }
            let jwt = p == "eyJ";
            let mut e = from;
            while e < b.len() && (is_tok(b[e]) || (jwt && b[e] == b'.')) {
                e += 1;
            }
            if e - from >= min && (!jwt || line[s..e].contains('.')) {
                out.push((s, e, kind));
                from = e;
            }
        }
    }
    let low = line.to_ascii_lowercase();
    for k in KEYWORDS {
        let mut from = 0;
        while let Some(i) = low[from..].find(k) {
            from += i + k.len();
            if let Some((vs, ve, quoted)) = value_after(b, from) {
                if vs < ve && looks_secret(&line[vs..ve], quoted) {
                    out.push((vs, ve, "password or key"));
                }
            }
        }
    }
    // a long random quoted literal: upper, lower, digit, high entropy (a hex hash has no upper case)
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' || b[i] == b'\'' {
            let q = b[i];
            let end = b[i + 1..].iter().position(|&c| c == q).map(|k| i + 1 + k).unwrap_or(b.len());
            let v = &line[i + 1..end];
            if v.len() >= 32 && v.bytes().all(|c| c.is_ascii_alphanumeric() || b"+/=_-".contains(&c)) && v.bytes().any(|c| c.is_ascii_uppercase()) && v.bytes().any(|c| c.is_ascii_lowercase()) && v.bytes().any(|c| c.is_ascii_digit()) && entropy(v) >= 4.0 && !sequential(v) {
                out.push((i + 1, end, "random string"));
            }
            i = end + 1;
        } else {
            i += 1;
        }
    }
    merge(out)
}

/// Every line of `text` with the secret ranges found in it. A PEM private key is secret from its BEGIN to its END line.
fn walk(text: &str, mut f: impl FnMut(usize, &str, &[Span])) {
    let mut pem = false;
    for (n, line) in text.split('\n').enumerate() {
        let all = [(0, line.len(), "private key")];
        if pem {
            pem = !line.contains("-----END");
            f(n + 1, line, &all);
        } else if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            pem = !line.contains("-----END");
            f(n + 1, line, &all);
        } else {
            f(n + 1, line, &spans(line));
        }
    }
}

/// `text` with every secret replaced by `MASK`; the lines stay where they were.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    walk(text, |n, line, sp| {
        if n > 1 {
            out.push('\n');
        }
        let mut at = 0;
        for &(s, e, _) in sp {
            out.push_str(&line[at..s]);
            out.push_str(MASK);
            at = e;
        }
        out.push_str(&line[at..]);
    });
    out
}

/// (line, kind) of every secret in a file. Never the value.
pub fn findings(text: &str) -> Vec<(u32, &'static str)> {
    let mut v = Vec::new();
    walk(text, |n, _, sp| {
        for s in sp {
            v.push((n as u32, s.2));
        }
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    // samples are built from pieces so that no whole secret-shaped string stands in this file
    #[test]
    fn masks_what_it_should() {
        let aws = concat!("key = AKIA", "ABCDEFGHIJKLMNOP");
        let cases = [
            ("const API_KEY: &str = \"sk-FAKE-1234567890abcdefghijkl\";", "const API_KEY: &str = \"«secret»\";"),
            ("/// password is hunter2-FAKE", "/// password is «secret»"),
            ("TOKEN=ghp_FAKE0123456789abcdefghij", "TOKEN=«secret»"), // publish-check: ok, fake fixture
            ("{\"password\": \"Tr0ub4dor&3\"}", "{\"password\": \"«secret»\"}"),
            ("let jwt = \"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxIn0.abc\";", "let jwt = \"«secret»\";"),
            (aws, "key = «secret»"),
            ("const X: &str = \"q8Zr3LxP0vTn7YbW2sKd9FhJ4mCe6UaG1oIt\";", "const X: &str = \"«secret»\";"),
            ("db_password = 's3cret!'", "db_password = '«secret»'"),
            ("password: hunter2-FAKE", "password: «secret»"), // publish-check: ok, fake fixture
        ];
        for (src, want) in cases {
            assert_eq!(redact(src), want, "{src}");
        }
    }

    #[test]
    fn leaves_ordinary_code_alone() {
        for src in [
            "let token = \"ident\";",
            "if token == \"abc123xyz\" {",
            "fn password_hash(p: &str) -> String {",
            "pub password: String,",
            "pub token: Option<String>,",
            "// the token kind is Ident",
            "let task = \"task-force-aaaaaaaaaaaaaaaaaaaaaaaa\";", // publish-check: ok, fake fixture
            "password = env::var(\"PASSWORD\")",
            "const HASH: &str = \"3b7e6d5a8c1f4e9a0b2d4c6e8f0a1b3c5d7e9f10\";",
            "api_key = \"your-api-key-here\"",
            "secret = \"/etc/app/secret\"",
            "let tokens = vec![1, 2, 3];",
            "let q_token = req.uri().query().and_then(|q| q.strip_prefix(\"token=\"));",
            "let info = json!({\"token\": *app.token});",
            "let token = event_loop.handle().insert_source(a, b);",
            "static const char b64[] = \"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/\";",
            "let token_type = \"bearer_token\";",
        ] {
            assert_eq!(redact(src), src);
        }
    }

    #[test]
    fn pem_block_is_masked_whole_and_lines_are_kept() {
        let head = concat!("-----BEGIN RSA ", "PRIVATE KEY-----");
        let t = format!("a\n{head}\nMIIEow\nIBAAKC\n-----END RSA PRIVATE KEY-----\nb");
        let r = redact(&t);
        assert_eq!(r.lines().count(), t.lines().count());
        assert!(!r.contains("MIIEow") && r.starts_with("a\n") && r.ends_with("\nb"));
    }

    #[test]
    fn findings_name_the_line_and_never_the_value() {
        let f = findings("ok\nlet a = 1;\nTOKEN=ghp_FAKE0123456789abcdefghij\n"); // publish-check: ok, fake fixture
        assert_eq!(f, vec![(3, "github token")]);
    }

    #[test]
    fn sensitive_files() {
        for p in [".env", "a/.env.local", "x/server.pem", "id_ed25519", "deploy/credentials.json"] {
            assert!(sensitive_file(p), "{p}");
        }
        for p in ["src/secrets.rs", "main.rs", "env.rs"] {
            assert!(!sensitive_file(p), "{p}");
        }
    }
}
