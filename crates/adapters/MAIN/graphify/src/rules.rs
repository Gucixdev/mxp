//! Cross-language rules the original graphify does not have. They read the source line by line (no grammar), so one
//! rule works in every language that writes the construct the same way, and each one only adds refs and a few
//! symbols: the resolver in index.rs turns them into edges.
//!
//!   requires_env   function -> the constant, YAML key or Dockerfile `ENV` that names the variable it reads
//!   handles        route -> the function that serves it (also OpenAPI `operationId` -> function)
//!   emits/listens  function -> event symbol (an `event` symbol is made where `emit(...)` is written)
//!   registers      function -> both types of a DI registration (`AddScoped<IFoo, Foo>`, `{provide, useClass}`)
//!   tests          test function -> the function or type its name says it checks
//!   reads_config   function -> the config section or constant named by the key it reads

use crate::extract::{Lang, Parsed, Ref, Sym};

/// first quoted string in `s` and the byte offset just after it
fn quoted(s: &str) -> Option<(String, usize)> {
    let (i, q) = s.char_indices().find(|(_, c)| matches!(c, '"' | '\'' | '`'))?;
    let rest = &s[i + 1..];
    let j = rest.find(q)?;
    Some((rest[..j].to_string(), i + 1 + j + 1))
}

fn ident_at(s: &str) -> &str {
    let end = s.char_indices().find(|(_, c)| !(c.is_alphanumeric() || *c == '_')).map(|x| x.0).unwrap_or(s.len());
    &s[..end]
}

fn is_env_name(s: &str) -> bool {
    s.len() >= 2 && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') && s.chars().next().is_some_and(|c| c.is_ascii_uppercase() || c == '_')
}

/// innermost callable or type around `line`, by the line ranges the parser gave
fn owner(out: &Parsed, line: u32) -> Option<usize> {
    out.syms
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.kind, "fn" | "method" | "class" | "struct" | "impl" | "macro") && s.line <= line && line <= s.end)
        .min_by_key(|(_, s)| s.end - s.line)
        .map(|x| x.0)
}

fn is_test_path(path: &str) -> bool {
    let p = path.to_ascii_lowercase();
    let base = p.rsplit('/').next().unwrap_or(&p);
    p.contains("/test/") || p.contains("/tests/") || p.contains("/spec/") || p.contains("__tests__") || base.starts_with("test_") || base.contains("_test.") || base.contains(".test.") || base.contains(".spec.") || base.ends_with("test.java") || base.ends_with("tests.cs") || base.ends_with("test.cs") || base.ends_with("test.kt")
}

/// `get_user` / `GetUser` / `getUser` -> the words in lower case
fn subject_of(name: &str) -> Option<String> {
    let n = name.trim_start_matches('_');
    let low = n.to_ascii_lowercase();
    let rest = if low.starts_with("test_") {
        &n[5..]
    } else if let Some(r) = n.strip_prefix("Test").or_else(|| n.strip_prefix("test")).filter(|r| r.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')) {
        r
    } else if let Some(r) = n.strip_suffix("_test").or_else(|| n.strip_suffix("Test")) {
        r
    } else {
        return None;
    };
    // `TestFoo_Bar` and `test_foo_returns_none`: the first word group names the subject only when it is the whole name
    let rest = rest.trim_start_matches('_');
    // Go style `TestFoo_Bar`: keep what is before the first underscore when the first char is upper case
    let rest = if rest.starts_with(|c: char| c.is_ascii_uppercase()) { rest.split('_').next().unwrap_or(rest) } else { rest };
    (rest.len() >= 3).then(|| rest.to_string())
}

pub fn apply(lang: Lang, text: &str, path: &str, out: &mut Parsed) {
    if matches!(lang, Lang::Markdown | Lang::Sql | Lang::Toc | Lang::Robot | Lang::Liquid | Lang::Cobol | Lang::Sln | Lang::DmData | Lang::Css) {
        return;
    }
    let data = matches!(lang, Lang::Yaml | Lang::Json | Lang::Toml | Lang::Xml);
    let lines: Vec<&str> = text.lines().collect();
    let mut events: Vec<String> = Vec::new();
    let mut pending_route: Option<(String, u32)> = None;
    let test_file = is_test_path(path);
    for (i, raw) in lines.iter().enumerate() {
        let ln = i as u32 + 1;
        let t = raw.trim();
        if t.is_empty() || t.len() > 400 {
            continue;
        }
        let comment = t.starts_with("//") || t.starts_with('#') && !t.starts_with("#[") || t.starts_with("--") || t.starts_with("/*") || t.starts_with('*');
        if comment {
            continue;
        }
        let me = owner(out, ln);
        if data {
            if lang == Lang::Yaml {
                // GitHub Actions: `uses: ./.github/actions/setup` is a local file the workflow runs
                if let Some(v) = t.trim_start_matches("- ").strip_prefix("uses:") {
                    let v = v.trim().trim_matches(['"', '\'']);
                    if v.starts_with("./") {
                        out.imports.push((v.to_string(), ln));
                    }
                }
                // OpenAPI: the operation is served by a function of that name
                if let Some(v) = t.strip_prefix("operationId:") {
                    let v = v.trim().trim_matches(['"', '\'']);
                    if !v.is_empty() {
                        out.refs.push(Ref { src: None, name: v.to_string(), kind: "handles", line: ln, method: false });
                    }
                }
            }
            continue;
        }
        // environment variables
        for (needle, ident) in [
            ("os.environ[", false), ("os.environ.get(", false), ("os.getenv(", false), ("environ.get(", false), ("getenv(", false), ("env::var(", false), ("env::var_os(", false), ("env!(", false), ("option_env!(", false),
            ("process.env[", false), ("Deno.env.get(", false), ("System.getenv(", false), ("os.Getenv(", false), ("os.LookupEnv(", false), ("GetEnvironmentVariable(", false), ("ENV[", false), ("ENV.fetch(", false), ("$_ENV[", false), ("$_SERVER[", false),
            ("process.env.", true), ("import.meta.env.", true), ("Sys.getenv(", false), ("System.get_env(", false), ("os.environ.setdefault(", false), ("std::getenv(", false),
        ] {
            let Some(p) = t.find(needle) else { continue };
            let after = &t[p + needle.len()..];
            let name = if ident { ident_at(after).to_string() } else { quoted(after).map(|q| q.0).unwrap_or_default() };
            if is_env_name(&name) {
                out.refs.push(Ref { src: me, name, kind: "requires_env", line: ln, method: false });
            }
        }
        // HTTP routes: handler written next to the path
        if let Some((verb, path_s, handler)) = route_inline(t, lang) {
            let rs = push_route(out, &verb, &path_s, ln);
            if let Some(h) = handler {
                out.refs.push(Ref { src: Some(rs), name: h, kind: "handles", line: ln, method: false });
            }
        }
        // routes declared by a decorator or attribute above the handler
        if let Some((verb, path_s)) = route_decorator(t, lang) {
            pending_route = Some((format!("{verb} {path_s}"), ln));
            continue;
        }
        if let Some((label, l0)) = pending_route.clone() {
            if ln - l0 <= 6 && !t.starts_with('@') && !t.starts_with("#[") {
                if let Some(h) = fn_name_in(t) {
                    let (verb, p) = label.split_once(' ').unwrap_or(("GET", &label));
                    let rs = push_route(out, verb, p, l0);
                    out.refs.push(Ref { src: Some(rs), name: h, kind: "handles", line: ln, method: false });
                    pending_route = None;
                }
            } else if ln - l0 > 6 {
                pending_route = None;
            }
        }
        // events
        for needle in [".emit(", ".emit_signal(", "emit_signal(", ".publish(", ".dispatchEvent(", ".trigger(", ".fire("] {
            if let Some(p) = t.find(needle) {
                let name = quoted(&t[p + needle.len()..]).map(|q| q.0).unwrap_or_default();
                if event_name(&name) {
                    if !events.contains(&name) {
                        events.push(name.clone());
                        out.syms.push(Sym { kind: "event", name: name.clone(), line: ln, end: ln, sig: t.chars().take(160).collect(), parent: None, doc: String::new() });
                    }
                    out.refs.push(Ref { src: me, name, kind: "emits", line: ln, method: false });
                }
                break;
            }
        }
        for needle in [".on(", ".once(", ".addEventListener(", ".subscribe(", ".listen(", ".connect(", ".addListener(", ".bind("] {
            if let Some(p) = t.find(needle) {
                let name = quoted(&t[p + needle.len()..]).map(|q| q.0).unwrap_or_default();
                if event_name(&name) {
                    out.refs.push(Ref { src: me, name, kind: "listens", line: ln, method: false });
                }
                break;
            }
        }
        // dependency injection
        for needle in ["AddScoped<", "AddTransient<", "AddSingleton<", "TryAddScoped<", "TryAddSingleton<", "TryAddTransient<", "wire.Bind(", "container.bind<", "bind<"] {
            if let Some(p) = t.find(needle) {
                let after = &t[p + needle.len()..];
                let inner = after.split(['>', ')']).next().unwrap_or("");
                for part in inner.split(',') {
                    let n = part.trim().trim_start_matches("new(").trim_start_matches('*').trim_start_matches("typeof ");
                    let n = ident_at(n.rsplit('.').next().unwrap_or(n));
                    if n.len() > 1 {
                        out.refs.push(Ref { src: me, name: n.to_string(), kind: "registers", line: ln, method: false });
                    }
                }
                break;
            }
        }
        if let Some(p) = t.find("useClass:") {
            let n = ident_at(t[p + 9..].trim());
            if !n.is_empty() {
                out.refs.push(Ref { src: me, name: n.to_string(), kind: "registers", line: ln, method: false });
            }
            if let Some(q) = t.find("provide:") {
                let n = ident_at(t[q + 8..].trim());
                if !n.is_empty() {
                    out.refs.push(Ref { src: me, name: n.to_string(), kind: "registers", line: ln, method: false });
                }
            }
        }
        // config keys
        for needle in ["config.get(", "config.get_string(", "config.getString(", "config.getInt(", "cfg.get(", "settings.get(", "viper.GetString(", "viper.GetInt(", "viper.GetBool(", "viper.Get(", "getProperty(", "@Value(\"${", "config[", "cfg[", "settings[", "conf.get("] {
            if let Some(p) = t.find(needle) {
                let after = &t[p + needle.len()..];
                // `@Value("${a.b}")` ends the needle inside the string; the others open a quote after it
                let key = if needle.ends_with('{') { after.split('}').next().unwrap_or("").to_string() } else { quoted(after).map(|q| q.0).unwrap_or_default() };
                let key = key.as_str();
                // the whole key first (sections are named `server.timeout`), the last part when the file keeps it flat
                if key.len() >= 2 && key.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.')) {
                    out.refs.push(Ref { src: me, name: key.to_string(), kind: "reads_config", line: ln, method: false });
                }
                break;
            }
        }
        // JS test blocks: describe('Foo', ...) names its subject
        if (test_file || path.contains("test")) && (t.starts_with("describe(") || t.starts_with("describe.only(")) && let Some((name, _)) = quoted(t) {
            let n = ident_at(name.trim());
            if n.len() >= 3 && n.starts_with(|c: char| c.is_alphabetic()) {
                out.refs.push(Ref { src: me, name: n.to_string(), kind: "tests", line: ln, method: false });
            }
        }
    }
    // tests: a function named after what it checks
    let tests: Vec<(usize, String)> = out
        .syms
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s.kind, "fn" | "method"))
        .filter_map(|(i, s)| subject_of(&s.name).filter(|_| test_file || s.name.starts_with("test") || s.name.starts_with("Test")).map(|x| (i, x)))
        .collect();
    for (i, subject) in tests {
        let line = out.syms[i].line;
        // `test_get_user` -> get_user, and the camel form -> getUser, GetUser
        let mut names = vec![subject.clone()];
        if subject.starts_with(|c: char| c.is_ascii_uppercase()) {
            let mut c = subject.chars();
            names.push(c.next().map(|f| f.to_ascii_lowercase().to_string() + c.as_str()).unwrap_or_default());
        }
        for n in names {
            out.refs.push(Ref { src: Some(i), name: n, kind: "tests", line, method: false });
        }
    }
}

fn event_name(n: &str) -> bool {
    n.len() >= 2 && n.len() <= 80 && n.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | ':' | '.' | '-' | '/'))
}

fn push_route(out: &mut Parsed, verb: &str, path: &str, line: u32) -> usize {
    let name = format!("{} {}", verb.to_ascii_uppercase(), path);
    if let Some(i) = out.syms.iter().position(|s| s.kind == "route" && s.name == name) {
        return i;
    }
    out.syms.push(Sym { kind: "route", name, line, end: line, sig: String::new(), parent: None, doc: String::new() });
    out.syms.len() - 1
}

const VERBS: [&str; 8] = ["get", "post", "put", "delete", "patch", "head", "options", "all"];

/// `app.get('/x', handler)`, `r.HandleFunc("/x", h)`, `.route("/x", get(h))`, Rails `get '/x', to: 'c#a'`
fn route_inline(t: &str, lang: Lang) -> Option<(String, String, Option<String>)> {
    match lang {
        Lang::Js | Lang::Ts | Lang::Tsx | Lang::Go | Lang::Rust | Lang::Php | Lang::Kotlin | Lang::Java | Lang::Cs | Lang::Python | Lang::Ruby | Lang::Swift | Lang::Scala | Lang::Dart | Lang::Elixir => {}
        _ => return None,
    }
    // Rails / Phoenix style: `get '/x', to: 'users#index'`
    if matches!(lang, Lang::Ruby) {
        let v = ident_at(t);
        if VERBS.contains(&v) {
            let (p, end) = quoted(&t[v.len()..])?;
            if p.starts_with('/') {
                let handler = t[v.len() + end..].split("to:").nth(1).and_then(quoted).and_then(|(h, _)| h.rsplit('#').next().map(str::to_string));
                return Some((v.to_string(), p, handler));
            }
        }
        return None;
    }
    // `.route("/x", get(handler))` (axum)
    if let Some(p) = t.find(".route(") {
        let (path_s, end) = quoted(&t[p + 7..])?;
        if path_s.starts_with('/') {
            let rest = &t[p + 7 + end..];
            for v in VERBS {
                if let Some(q) = rest.find(&format!("{v}(")) {
                    let h = ident_at(rest[q + v.len() + 1..].rsplit("::").next().unwrap_or(""));
                    if !h.is_empty() {
                        return Some((v.to_string(), path_s, Some(h.to_string())));
                    }
                }
            }
        }
    }
    for (dot, verbs) in [(".", &VERBS[..]), (".", &["handlefunc", "handle", "route"][..])] {
        for v in verbs {
            let needle = format!("{dot}{v}(");
            let low = t.to_ascii_lowercase();
            let Some(p) = low.find(&needle) else { continue };
            let args = &t[p + needle.len()..];
            let (path_s, end) = quoted(args)?;
            if !path_s.starts_with('/') {
                continue;
            }
            let verb = if matches!(*v, "handlefunc" | "handle" | "route") { "ANY".to_string() } else { v.to_string() };
            // handler: last plain identifier before the closing paren, `ctrl.list` names `list`
            let rest = &args[end..];
            let rest = rest.rsplit_once(')').map(|x| x.0).unwrap_or(rest);
            let last = rest.rsplit(',').next().unwrap_or("").trim();
            let h = ident_at(last.rsplit('.').next().unwrap_or(last).trim_start_matches('&'));
            let handler = (!h.is_empty() && !h.chars().next().is_some_and(|c| c.is_ascii_digit()) && !matches!(h, "async" | "function" | "req" | "ctx" | "request")).then(|| h.to_string());
            return Some((verb, path_s, handler));
        }
    }
    None
}

/// `@app.route("/x")`, `@GetMapping("/x")`, `#[get("/x")]`, `@Get('/x')` (Nest)
fn route_decorator(t: &str, lang: Lang) -> Option<(String, String)> {
    let (head, rest) = if let Some(r) = t.strip_prefix("#[") { (ident_at(r), r) } else if let Some(r) = t.strip_prefix('@') { (r.split(['(', '.']).next().unwrap_or(""), r) } else { return None };
    let low = head.to_ascii_lowercase();
    let verb = if let Some(v) = low.strip_suffix("mapping") { if v.is_empty() { "ANY".to_string() } else { v.to_string() } } else if VERBS.contains(&low.as_str()) {
        low.clone()
    } else if matches!(lang, Lang::Python) && matches!(low.as_str(), "app" | "router" | "bp" | "blueprint" | "api") {
        // `@app.route(...)` / `@router.get(...)`: the verb is the method name
        let m = rest.split('.').nth(1).map(ident_at).unwrap_or("route");
        if m == "route" { "GET".to_string() } else if VERBS.contains(&m) { m.to_string() } else { return None }
    } else {
        return None;
    };
    let (p, _) = quoted(rest)?;
    p.starts_with('/').then(|| (verb.to_ascii_uppercase(), p))
}

/// name of the function declared on this line (any of the usual keywords), if any
fn fn_name_in(t: &str) -> Option<String> {
    for kw in ["async def ", "def ", "fn ", "func ", "function ", "fun ", "async fn ", "pub fn ", "pub async fn "] {
        if let Some(p) = t.find(kw) {
            let n = ident_at(&t[p + kw.len()..]);
            if !n.is_empty() {
                return Some(n.to_string());
            }
        }
    }
    // Java / C# / TypeScript methods: `public User show(Long id) {` -> word before the paren
    let paren = t.find('(')?;
    let before = t[..paren].trim_end();
    let name = before.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("");
    (!name.is_empty() && before.contains(' ') && !matches!(name, "if" | "for" | "while" | "switch" | "return")).then(|| name.to_string())
}
