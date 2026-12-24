//! TypeScript declarations for the gateway's tools, made from their JSON Schemas (the Cloudflare Code Mode idea):
//! the model reads `declare const tools: {...}` and writes code against it, and `check` lets Deno prove the code fits.

use std::fmt::Write;

use serde_json::Value;

use crate::bridge::Gateway;

fn ident(s: &str) -> bool {
    !s.is_empty() && !s.as_bytes()[0].is_ascii_digit() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
}

/// A property or method name as TypeScript writes it.
fn key(s: &str) -> String {
    if ident(s) { s.to_string() } else { Value::String(s.to_string()).to_string() }
}

/// One line that is safe inside `/** */`.
fn doc(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").replace("*/", "* /")
}

fn union(parts: Vec<String>) -> String {
    let mut seen: Vec<String> = Vec::new();
    for p in parts {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    if seen.is_empty() { "unknown".into() } else { seen.join(" | ") }
}

fn wrap(t: String) -> String {
    if t.contains(" | ") || t.contains(" & ") { format!("({t})") } else { t }
}

/// A JSON Schema as a TypeScript type. `root` resolves `#/$defs/...`; `depth` stops a recursive schema.
pub fn ts(s: &Value, root: &Value, depth: u8) -> String {
    if depth > 8 {
        return "unknown".into();
    }
    let Some(o) = s.as_object() else { return "unknown".into() };
    if let Some(r) = o.get("$ref").and_then(Value::as_str) {
        let target = r.strip_prefix('#').map(|p| root.pointer(p)).unwrap_or(None);
        return target.map(|t| ts(t, root, depth + 1)).unwrap_or_else(|| "unknown".into());
    }
    if let Some(c) = o.get("const") {
        return c.to_string();
    }
    if let Some(e) = o.get("enum").and_then(Value::as_array) {
        return union(e.iter().map(|v| v.to_string()).collect());
    }
    for k in ["anyOf", "oneOf"] {
        if let Some(a) = o.get(k).and_then(Value::as_array) {
            return union(a.iter().map(|x| ts(x, root, depth + 1)).collect());
        }
    }
    if let Some(a) = o.get("allOf").and_then(Value::as_array) {
        return a.iter().map(|x| wrap(ts(x, root, depth + 1))).collect::<Vec<_>>().join(" & ");
    }
    let types: Vec<&str> = match o.get("type") {
        Some(Value::String(t)) => vec![t],
        Some(Value::Array(a)) => a.iter().filter_map(Value::as_str).collect(),
        _ if o.contains_key("properties") => vec!["object"],
        _ => return "unknown".into(),
    };
    union(types.into_iter().map(|t| one(t, o, root, depth)).collect())
}

fn one(t: &str, o: &serde_json::Map<String, Value>, root: &Value, depth: u8) -> String {
    match t {
        "string" => "string".into(),
        "integer" | "number" => "number".into(),
        "boolean" => "boolean".into(),
        "null" => "null".into(),
        "array" => match o.get("items") {
            Some(i) => format!("{}[]", wrap(ts(i, root, depth + 1))),
            None => "unknown[]".into(),
        },
        "object" => {
            let props = o.get("properties").and_then(Value::as_object);
            let req: Vec<&str> = o.get("required").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            let extra = match o.get("additionalProperties") {
                Some(Value::Bool(false)) => None,
                Some(v) if v.is_object() => Some(ts(v, root, depth + 1)),
                _ if props.is_none() => Some("unknown".into()),
                _ => None,
            };
            let mut out = String::from("{");
            for (k, v) in props.into_iter().flatten() {
                if let Some(d) = v.get("description").and_then(Value::as_str) {
                    let _ = write!(out, " /** {} */", doc(d));
                }
                let _ = write!(out, " {}{}: {};", key(k), if req.contains(&k.as_str()) { "" } else { "?" }, ts(v, root, depth + 1));
            }
            if let Some(e) = extra {
                let _ = write!(out, " [key: string]: {e};");
            }
            out.push_str(if out.len() > 1 { " }" } else { "}" });
            out
        }
        _ => "unknown".into(),
    }
}

/// One tool as a method line, from a `describe` answer.
fn method(d: &Value, name: &str) -> String {
    let input = d.get("inputSchema").filter(|v| v.is_object()).map(|s| ts(s, s, 0)).unwrap_or_else(|| "Record<string, unknown>".into());
    // a call without arguments may leave them out only when nothing is required
    let optional = d.pointer("/inputSchema/required").and_then(Value::as_array).is_none_or(|r| r.is_empty());
    let out = d.get("outputSchema").filter(|v| v.is_object()).map(|s| ts(s, s, 0)).unwrap_or_else(|| "string".into());
    let mut s = String::new();
    if let Some(t) = d.get("description").and_then(Value::as_str) {
        let _ = writeln!(s, "    /** {} */", doc(t));
    }
    let _ = write!(s, "    {}(args{}: {input}): Promise<{out}>;", key(name), if optional { "?" } else { "" });
    s
}

/// `declare const tools` for the servers given: `(server, about, [(tool, describe answer)])`.
pub fn declare(servers: &[(String, String, Vec<(String, Value)>)]) -> String {
    let mut s = String::from("declare const tools: {\n");
    for (name, about, tools) in servers {
        if !about.is_empty() {
            let _ = writeln!(s, "  /** {} */", doc(about));
        }
        let _ = writeln!(s, "  {}: {{", key(name));
        for (t, d) in tools {
            let _ = writeln!(s, "{}", method(d, t));
        }
        s.push_str("  };\n");
    }
    s.push_str(&crate::store::dts_block());
    s.push_str("};\n/** The `args` of the run: JSON from the `args` parameter. */\ndeclare const args: any;\n/** The omniapi library: llm, media, api, services (model providers; keys stay outside the sandbox). */\ndeclare const omni: typeof import(\"./omniapi/mod.ts\");\n/** The adapters: gmail, outlook, notion, obsidian, hosting, coderabbit, jev, websearch, license, ... adapters.list() names them. */\ndeclare const adapters: typeof import(\"./adapters/mod.ts\");\n");
    s
}

/// The servers a piece of code names: `tools.graphify.` or `tools["mxp"]`.
pub fn used_servers<'a>(code: &str, known: impl Iterator<Item = &'a str>) -> Vec<String> {
    known
        .filter(|n| code.contains(&format!("tools.{n}")) || code.contains(&format!("tools[\"{n}\"]")) || code.contains(&format!("tools['{n}']")))
        .map(String::from)
        .collect()
}

/// Declarations for these servers, schemas read through the gateway (a cold server is started once to tell them).
pub async fn for_servers(gw: &Gateway, names: &[String]) -> Result<String, String> {
    let cat = gw.catalog().await?;
    let mut out = Vec::new();
    for n in names {
        let Some(sv) = cat.get(n) else { return Err(format!("no server {n:?}; servers: {}", cat.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(", ")).unwrap_or_default())) };
        let tools: Vec<String> = sv["tools"].as_array().into_iter().flatten().filter_map(|t| t["name"].as_str().map(String::from)).collect();
        let mut got = Vec::new();
        for t in tools {
            let d = gw.describe(&format!("{n}.{t}")).await?;
            got.push((t, d));
        }
        out.push((n.clone(), sv["about"].as_str().unwrap_or("").to_string(), got));
    }
    Ok(declare(&out))
}

pub async fn server_names(gw: &Gateway) -> Result<Vec<String>, String> {
    Ok(gw.catalog().await?.as_object().map(|o| o.keys().cloned().collect()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn types_from_schemas() {
        let s = json!({"type":"object","required":["name"],"properties":{
            "name":{"type":"string","description":"what */ to find"},
            "limit":{"type":["integer","null"]},
            "mode":{"enum":["a","b"]},
            "tags":{"type":"array","items":{"anyOf":[{"type":"string"},{"type":"number"}]}},
            "deep":{"$ref":"#/$defs/D"},
            "free":{}
        },"$defs":{"D":{"type":"object","properties":{"x":{"type":"boolean"}},"required":["x"]}}});
        let t = ts(&s, &s, 0);
        assert!(t.contains("name: string;"), "{t}");
        assert!(t.contains("/** what * / to find */"), "{t}");
        assert!(t.contains("limit?: number | null;"), "{t}");
        assert!(t.contains("mode?: \"a\" | \"b\";"), "{t}");
        assert!(t.contains("tags?: (string | number)[];"), "{t}");
        assert!(t.contains("deep?: { x: boolean; };"), "{t}");
        assert!(t.contains("free?: unknown;"), "{t}");
    }

    #[test]
    fn recursion_stops() {
        let s = json!({"$defs":{"T":{"type":"object","properties":{"c":{"$ref":"#/$defs/T"}}}},"$ref":"#/$defs/T"});
        assert!(ts(&s, &s, 0).contains("unknown"));
    }

    #[test]
    fn declaration_and_names() {
        let d = json!({"description":"find a symbol","inputSchema":{"type":"object","properties":{"q":{"type":"string"}}}});
        let r = json!({"inputSchema":{"type":"object","required":["id"],"properties":{"id":{"type":"integer"}}},"outputSchema":{"type":"object","properties":{"n":{"type":"number"}}}});
        let s = declare(&[("my-server".into(), "gateway".into(), vec![("find".into(), d), ("get-it".into(), r)])]);
        assert!(s.contains("\"my-server\": {"), "{s}");
        assert!(s.contains("find(args?: { q?: string; }): Promise<string>;"), "{s}");
        assert!(s.contains("\"get-it\"(args: { id: number; }): Promise<{ n?: number; }>;"), "{s}");
        assert_eq!(used_servers("await tools[\"my-server\"].x(); tools.graphify.find()", ["graphify", "my-server", "nope"].into_iter()), vec!["graphify", "my-server"]);
    }
}
