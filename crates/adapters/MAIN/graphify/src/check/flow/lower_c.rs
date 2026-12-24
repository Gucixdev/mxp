//! tree-sitter C and C++ to the flow IR. Gaps are chosen to lose findings, not to invent them: an expression the
//! lowering does not understand becomes `Ex::Unk`, a statement it does not know is skipped.

use std::collections::{HashMap, HashSet};

use tree_sitter::Node;

use super::ir::*;
use super::lower::*;

pub const MAX_NODES: usize = 20000;
pub const MAX_BLOCKS: usize = 3000;

/// C type words to a type: `unsigned long long` -> u64
pub fn c_type(t: &str) -> Ty {
    let words: Vec<&str> = t.split(|c: char| c.is_whitespace() || c == '*').filter(|w| !w.is_empty() && !matches!(*w, "const" | "volatile" | "static" | "register" | "extern" | "struct" | "union" | "enum" | "restrict" | "inline" | "signed_" | "typename")).collect();
    let word = words.last().copied().unwrap_or("");
    let n = |w: &str| words.iter().filter(|x| **x == w).count();
    let unsigned = words.contains(&"unsigned");
    let named = match word {
        "size_t" | "uintptr_t" | "uint64_t" | "u64" | "__u64" | "uint_fast64_t" | "uint_least64_t" | "uintmax_t" | "DWORD64" | "ULONGLONG" | "UINT64" | "uint64" => Some(Ty::int(64, false)),
        "ssize_t" | "ptrdiff_t" | "intptr_t" | "int64_t" | "i64" | "__s64" | "off_t" | "time_t" | "intmax_t" | "LONGLONG" | "INT64" | "int64" | "off64_t" | "loff_t" | "SSIZE_T" => Some(Ty::int(64, true)),
        "uint32_t" | "u32" | "__u32" | "uint_fast32_t" | "uint_least32_t" | "socklen_t" | "DWORD" | "UINT" | "ULONG" | "UINT32" | "uint32" | "uid_t" | "gid_t" | "mode_t" | "pid_t_" => Some(Ty::int(32, false)),
        "int32_t" | "i32" | "__s32" | "int_fast32_t" | "wchar_t" | "LONG" | "INT32" | "int32" | "pid_t" | "BOOL" | "HRESULT" | "char32_t" => Some(Ty::int(32, true)),
        "uint16_t" | "u16" | "__u16" | "WORD" | "USHORT" | "UINT16" | "uint16" | "char16_t" => Some(Ty::int(16, false)),
        "int16_t" | "i16" | "__s16" | "SHORT" | "INT16" | "int16" => Some(Ty::int(16, true)),
        "uint8_t" | "u8" | "__u8" | "BYTE" | "UCHAR" | "UINT8" | "uint8" | "uchar" => Some(Ty::int(8, false)),
        "int8_t" | "i8" | "__s8" | "INT8" | "int8" => Some(Ty::int(8, true)),
        "bool" | "_Bool" => Some(Ty::int(8, false)),
        "uint" => Some(Ty::int(32, false)),
        "ulong" => Some(Ty::int(64, false)),
        "ushort" => Some(Ty::int(16, false)),
        _ => None,
    };
    if let Some(t) = named {
        return t;
    }
    let longs = n("long");
    if words.contains(&"char") {
        return Ty::int(8, !unsigned);
    }
    if words.contains(&"short") {
        return Ty::int(16, !unsigned);
    }
    if longs >= 1 {
        return Ty::int(64, !unsigned);
    }
    if words.contains(&"int") || (unsigned && words.iter().all(|w| matches!(*w, "unsigned" | "signed"))) || word == "signed" {
        return Ty::int(32, !unsigned);
    }
    Ty::UNK
}

pub struct Facts;

impl Facts {
    /// field types, function return types, globals and constants of the file
    pub fn collect(root: Node, src: &str) -> FileFacts {
        let mut f = FileFacts::default();
        let mut bad: HashSet<String> = HashSet::new();
        let mut stack = vec![root];
        let mut enum_next: i128;
        while let Some(n) = stack.pop() {
            match n.kind() {
                "field_declaration" => {
                    if let Some(t) = n.child_by_field_name("type") {
                        let base = c_type(text(src, t));
                        let mut cur = n.walk();
                        for d in n.children_by_field_name("declarator", &mut cur) {
                            if let Some((name, ptr, arr)) = decl_shape(d, src) {
                                let ty = if ptr > 0 { Ty::ptr_to(wrap_ptr(base, ptr - 1)) } else if arr { Ty::ptr_to(base) } else { base };
                                if f.fields.get(&name).is_some_and(|o| *o != ty) {
                                    bad.insert(name.clone());
                                }
                                f.fields.insert(name, ty);
                            }
                        }
                    }
                }
                "function_definition" => {
                    if let (Some(t), Some(d)) = (n.child_by_field_name("type"), n.child_by_field_name("declarator")) {
                        if let Some((name, ptr, _)) = decl_shape(d, src) {
                            let base = c_type(text(src, t));
                            let ty = if ptr > 0 { Ty::ptr_to(wrap_ptr(base, ptr - 1)) } else { base };
                            f.funcs.insert(name, (ty, Vec::new()));
                        }
                    }
                }
                "preproc_def" => {
                    if let (Some(nm), Some(v)) = (n.child_by_field_name("name"), n.child_by_field_name("value")) {
                        let vt = text(src, v).trim().trim_matches(|c| c == '(' || c == ')');
                        if let Some((x, _)) = parse_int(vt) {
                            f.consts.insert(text(src, nm).to_string(), x);
                        }
                    }
                }
                "enumerator_list" => {
                    enum_next = 0;
                    let mut cur = n.walk();
                    for e in n.named_children(&mut cur) {
                        if e.kind() != "enumerator" {
                            continue;
                        }
                        if let Some(v) = e.child_by_field_name("value") {
                            if let Some((x, _)) = parse_int(text(src, v)) {
                                enum_next = x;
                            }
                        }
                        if let Some(nm) = e.child_by_field_name("name") {
                            f.consts.insert(text(src, nm).to_string(), enum_next);
                        }
                        enum_next += 1;
                    }
                }
                "translation_unit" => {
                    let mut cur = n.walk();
                    for d in n.named_children(&mut cur) {
                        if d.kind() == "declaration" {
                            if let Some(t) = d.child_by_field_name("type") {
                                let base = c_type(text(src, t));
                                let mut c2 = d.walk();
                                for dc in d.children_by_field_name("declarator", &mut c2) {
                                    let inner = if dc.kind() == "init_declarator" { dc.child_by_field_name("declarator").unwrap_or(dc) } else { dc };
                                    if let Some((name, ptr, arr)) = decl_shape(inner, src) {
                                        if inner.kind() == "function_declarator" {
                                            continue;
                                        }
                                        let ty = if ptr > 0 { Ty::ptr_to(wrap_ptr(base, ptr - 1)) } else if arr { Ty::ptr_to(base) } else { base };
                                        f.globals.insert(name, ty);
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            let mut cur = n.walk();
            for c in n.children(&mut cur) {
                stack.push(c);
            }
        }
        for b in bad {
            f.fields.remove(&b);
        }
        f
    }
}

fn wrap_ptr(base: Ty, depth: usize) -> Ty {
    let mut t = base;
    for _ in 0..depth {
        t = Ty::ptr_to(t);
    }
    t
}

/// name, pointer depth and whether it is an array, of a declarator
fn decl_shape(d: Node, src: &str) -> Option<(String, usize, bool)> {
    let mut ptr = 0;
    let mut arr = false;
    let mut cur = d;
    loop {
        match cur.kind() {
            "pointer_declarator" => {
                ptr += 1;
                cur = cur.child_by_field_name("declarator")?;
            }
            "array_declarator" => {
                arr = true;
                cur = cur.child_by_field_name("declarator")?;
            }
            "function_declarator" | "reference_declarator" | "init_declarator" => {
                cur = cur.child_by_field_name("declarator").or_else(|| cur.named_child(0))?;
            }
            "parenthesized_declarator" => cur = cur.named_child(0)?,
            "identifier" | "field_identifier" | "type_identifier" => return Some((text(src, cur).to_string(), ptr, arr)),
            "qualified_identifier" => {
                let n = cur.child_by_field_name("name")?;
                return Some((text(src, n).to_string(), ptr, arr));
            }
            _ => return None,
        }
    }
}

pub struct CL<'a> {
    pub b: B<'a>,
    cpp: bool,
}

impl<'a> CL<'a> {
    pub fn new(b: B<'a>, cpp: bool) -> CL<'a> {
        CL { b, cpp }
    }

    fn t(&self, n: Node) -> &'a str {
        text(self.b.src, n)
    }

    fn base_ty(&self, n: Option<Node>) -> Ty {
        n.map(|t| c_type(self.t(t))).unwrap_or(Ty::UNK)
    }

    // ---- declarators ----

    /// (name, type, array bytes) from a declarator and the base type
    fn declarator(&mut self, d: Node<'a>, base: Ty) -> Option<(String, Ty, i64, Option<Node<'a>>)> {
        let mut ptr = 0;
        let mut dims: Vec<Node<'a>> = Vec::new();
        let mut cur = d;
        let mut init = None;
        loop {
            match cur.kind() {
                "init_declarator" => {
                    init = cur.child_by_field_name("value");
                    cur = cur.child_by_field_name("declarator")?;
                }
                "pointer_declarator" => {
                    ptr += 1;
                    cur = cur.child_by_field_name("declarator")?;
                }
                "array_declarator" => {
                    if let Some(s) = cur.child_by_field_name("size") {
                        dims.push(s);
                    } else {
                        dims.push(cur);
                    }
                    cur = cur.child_by_field_name("declarator")?;
                }
                "reference_declarator" | "parenthesized_declarator" | "function_declarator" => {
                    cur = cur.child_by_field_name("declarator").or_else(|| cur.named_child(0))?;
                }
                "identifier" | "field_identifier" => break,
                _ => return None,
            }
        }
        let name = self.t(cur).to_string();
        let elem = wrap_ptr(base, ptr);
        let mut bytes: i64 = -1;
        let mut ty = elem;
        if !dims.is_empty() {
            let esz: i64 = match elem.k {
                K::Int => elem.bits as i64 / 8,
                K::Ptr => 8,
                _ => 0,
            };
            let mut total: i128 = esz as i128;
            for d in dims.iter().rev() {
                if d.kind() == "array_declarator" {
                    total = -1;
                    break;
                }
                match self.const_of(*d) {
                    Some(n) if n >= 0 && total >= 0 => total = total.saturating_mul(n),
                    _ => {
                        total = -1;
                        break;
                    }
                }
            }
            if esz > 0 && total >= 0 && total < (1 << 40) {
                bytes = total as i64;
            } else {
                // an array whose size is a macro or an expression the analysis cannot fold: still an array
                bytes = ARR_UNKNOWN;
            }
            ty = Ty::ptr_to(elem);
        }
        Some((name, ty, bytes, init))
    }

    /// a constant integer expression written as a number, a known macro or a product of those
    fn const_of(&self, n: Node) -> Option<i128> {
        match n.kind() {
            "number_literal" => parse_int(self.t(n)).map(|x| x.0),
            "identifier" => self.b.facts.consts.get(self.t(n)).copied().or_else(|| limit(self.t(n)).map(|x| x.0)),
            "parenthesized_expression" => self.const_of(n.named_child(0)?),
            "binary_expression" => {
                let (a, b) = (self.const_of(n.child_by_field_name("left")?)?, self.const_of(n.child_by_field_name("right")?)?);
                match self.t(n.child_by_field_name("operator")?) {
                    "+" => Some(a + b),
                    "-" => Some(a - b),
                    "*" => Some(a * b),
                    "/" if b != 0 => Some(a / b),
                    "<<" if (0..40).contains(&b) => Some(a << b),
                    _ => None,
                }
            }
            "sizeof_expression" => self.sizeof_val(n),
            _ => None,
        }
    }

    fn sizeof_val(&self, n: Node) -> Option<i128> {
        if let Some(t) = n.child_by_field_name("type") {
            let tx = self.t(t);
            let ty = c_type(tx);
            if tx.contains('*') {
                return Some(8);
            }
            return if ty.k == K::Int { Some(ty.bits as i128 / 8) } else if matches!(tx.trim(), "double" | "long double") { Some(8) } else if tx.trim() == "float" { Some(4) } else { None };
        }
        let mut v = n.child_by_field_name("value")?;
        while v.kind() == "parenthesized_expression" {
            v = v.named_child(0)?;
        }
        if v.kind() == "identifier" {
            let vi = self.b.lookup(self.t(v))?;
            let info = self.b.cfg.vars.get(vi)?;
            if info.arr >= 0 {
                return Some(info.arr as i128);
            }
            return match info.ty.k {
                K::Int => Some(info.ty.bits as i128 / 8),
                K::Ptr => Some(8),
                _ => None,
            };
        }
        None
    }

    // ---- expressions ----

    fn tmp_call(&mut self, name: &str, recv: Option<Ex>, args: Vec<Ex>, n: Node, ret: Ty) -> Ex {
        let site = self.b.site();
        let d = self.b.tmp(ret, line(n));
        let c = CallI { dst: Some(d), name: name.to_string(), recv, args, at: at(n), site, chain: String::new(), ret };
        self.b.emit(I::Call(c));
        Ex::Var(d)
    }

    pub fn expr(&mut self, n: Node<'a>) -> Ex {
        self.b.cfg.nodes += 1;
        match n.kind() {
            "number_literal" => match parse_int(self.t(n)) {
                Some((v, suf)) => {
                    let u = suf.contains(['u', 'U']);
                    let l = suf.contains(['l', 'L']);
                    let ty = if l { Ty::int(64, !u) } else if u { if v <= u32::MAX as i128 { Ty::int(32, false) } else { Ty::int(64, false) } } else if v <= i32::MAX as i128 { Ty::int(32, true) } else if v <= i64::MAX as i128 { Ty::int(64, true) } else { Ty::int(64, false) };
                    Ex::Num(v, ty)
                }
                None => Ex::Unk,
            },
            "char_literal" => {
                let t = self.t(n).trim_matches('\'');
                let c = if let Some(r) = t.strip_prefix('\\') {
                    match r.chars().next() {
                        Some('n') => 10,
                        Some('t') => 9,
                        Some('r') => 13,
                        Some('0') => 0,
                        Some(c) => c as i128,
                        None => 0,
                    }
                } else {
                    t.chars().next().map(|c| c as i128).unwrap_or(0)
                };
                Ex::Num(c, Ty::int(32, true))
            }
            "string_literal" | "concatenated_string" | "raw_string_literal" => {
                let t = self.t(n);
                let esc = t.matches('\\').count();
                Ex::Str(t.len().saturating_sub(2).saturating_sub(esc) as u32)
            }
            "true" => Ex::Num(1, Ty::int(32, true)),
            "false" => Ex::Num(0, Ty::int(32, true)),
            "null" | "nullptr" => Ex::Null,
            "identifier" => {
                let t = self.t(n);
                if t == "NULL" || t == "nullptr" {
                    return Ex::Null;
                }
                if let Some(v) = self.b.lookup(t) {
                    return Ex::Var(v);
                }
                if let Some((v, ty)) = limit(t) {
                    return Ex::Num(v, ty);
                }
                if let Some(v) = self.b.facts.consts.get(t) {
                    return Ex::Num(*v, Ty::int(32, true));
                }
                Ex::Var(self.b.var(t, line(n)))
            }
            "parenthesized_expression" => n.named_child(0).map(|c| self.expr(c)).unwrap_or(Ex::Unk),
            "binary_expression" => self.binary(n),
            "unary_expression" => {
                let (Some(op), Some(a)) = (n.child_by_field_name("operator"), n.child_by_field_name("argument")) else { return Ex::Unk };
                let e = self.expr(a);
                match self.t(op) {
                    "-" => Ex::Neg(Box::new(e)),
                    "!" => Ex::Not(Box::new(e)),
                    "+" => e,
                    _ => Ex::Unk,
                }
            }
            "pointer_expression" => {
                let (Some(op), Some(a)) = (n.child_by_field_name("operator"), n.child_by_field_name("argument")) else { return Ex::Unk };
                let e = self.expr(a);
                if self.t(op) == "*" { Ex::Deref(Box::new(e), at(n)) } else { Ex::Addr(Box::new(e)) }
            }
            "cast_expression" => {
                let (Some(t), Some(v)) = (n.child_by_field_name("type"), n.child_by_field_name("value")) else { return Ex::Unk };
                let tx = self.t(t);
                let ty = if tx.contains('*') { Ty::ptr_to(c_type(tx)) } else { c_type(tx) };
                let e = self.expr(v);
                if ty.k == K::Unk { e } else { Ex::Cast(ty, Box::new(e), at(n)) }
            }
            "sizeof_expression" => match self.sizeof_val(n) {
                Some(v) => Ex::Num(v, Ty::int(64, false)),
                None => Ex::Unk,
            },
            "call_expression" => self.call(n),
            "subscript_expression" => {
                let (Some(a), Some(i)) = (n.child_by_field_name("argument"), n.child_by_field_name("index")) else { return Ex::Unk };
                let (b, i) = (self.expr(a), self.expr(i));
                Ex::Index(Box::new(b), Box::new(i), at(n))
            }
            "field_expression" => {
                let (Some(a), Some(f)) = (n.child_by_field_name("argument"), n.child_by_field_name("field")) else { return Ex::Unk };
                // `((T *) p)->f` is the field `p->f`: a cast to a pointer type does not change which pointer it is
                let mut a = a;
                loop {
                    if a.kind() == "parenthesized_expression" && a.named_child_count() == 1 {
                        if let Some(x) = a.named_child(0) {
                            a = x;
                            continue;
                        }
                    }
                    if a.kind() == "cast_expression" && n.child_by_field_name("operator").is_some_and(|o| self.t(o) == "->") {
                        if let (Some(t), Some(x)) = (a.child_by_field_name("type"), a.child_by_field_name("value")) {
                            if self.t(t).contains('*') {
                                a = x;
                                continue;
                            }
                        }
                    }
                    break;
                }
                let base = self.expr(a);
                let arrow = n.child_by_field_name("operator").map(|o| self.t(o) == "->").unwrap_or(false);
                let path: String = format!("{}{}{}", self.t(a), if arrow { "->" } else { "." }, self.t(f)).chars().filter(|c| !c.is_whitespace()).collect();
                let pv = if simple_path(&path) {
                    let bv = if let Ex::Var(v) = &base { Some(*v) } else { None };
                    Some(self.b.field_var(&path, bv, self.t(f), line(n)))
                } else {
                    None
                };
                Ex::Field(Box::new(base), arrow, pv, at(n))
            }
            "assignment_expression" => self.assign(n),
            "update_expression" => self.update(n, true),
            "conditional_expression" => {
                let (Some(c), Some(a), Some(b)) = (n.child_by_field_name("condition"), n.child_by_field_name("consequence"), n.child_by_field_name("alternative")) else { return Ex::Unk };
                let t = self.b.tmp(Ty::UNK, line(n));
                let (bt, bf, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.cond(c, bt, bf);
                self.b.cur = bt;
                let e = self.expr(a);
                let cur = self.b.cur;
                self.b.emit(I::Set(Lv::Var(t), e, at(a)));
                let _ = cur;
                self.b.jump(end);
                self.b.cur = bf;
                let e = self.expr(b);
                self.b.emit(I::Set(Lv::Var(t), e, at(b)));
                self.b.jump(end);
                self.b.cur = end;
                Ex::Var(t)
            }
            "comma_expression" => {
                let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) else { return Ex::Unk };
                self.expr_stmt(l);
                self.expr(r)
            }
            "new_expression" => {
                let arr = self.t(n).contains('[');
                let mut args = Vec::new();
                if let Some(a) = n.child_by_field_name("arguments") {
                    let mut cur = a.walk();
                    for c in a.named_children(&mut cur) {
                        args.push(self.expr(c));
                    }
                }
                self.tmp_call(if arr { "new[]" } else { "new" }, None, args, n, Ty::ptr_to(Ty::UNK))
            }
            "delete_expression" => {
                let arr = self.t(n).starts_with("delete[") || self.t(n).replace(' ', "").starts_with("delete[]");
                if let Some(a) = n.named_child(0) {
                    let e = self.expr(a);
                    self.tmp_call(if arr { "delete[]" } else { "delete" }, None, vec![e], n, Ty::UNK);
                }
                Ex::Unk
            }
            _ => Ex::Unk,
        }
    }

    fn binary(&mut self, n: Node<'a>) -> Ex {
        let (Some(l), Some(r), Some(o)) = (n.child_by_field_name("left"), n.child_by_field_name("right"), n.child_by_field_name("operator")) else { return Ex::Unk };
        // `(gpointer) &key` parses as a bitwise and when the parser does not know `gpointer` is a type: a lower case name
        // that is no variable, constant or global of this file, followed by `&`, is a cast of an address
        if self.t(o) == "&" && l.kind() == "parenthesized_expression" && r.kind() == "identifier" {
            if let Some(i) = l.named_child(0).filter(|i| i.kind() == "identifier" && l.named_child_count() == 1) {
                let name = self.t(i);
                let known = self.b.lookup(name).is_some() || self.b.facts.globals.contains_key(name) || self.b.facts.consts.contains_key(name) || limit(name).is_some();
                if !known && !name.bytes().any(|c| c.is_ascii_uppercase()) {
                    let e = self.expr(r);
                    return Ex::Addr(Box::new(e));
                }
            }
        }
        let op = match self.t(o) {
            "+" => Op::Add,
            "-" => Op::Sub,
            "*" => Op::Mul,
            "/" => Op::Div,
            "%" => Op::Rem,
            "<<" => Op::Shl,
            ">>" => Op::Shr,
            "&" => Op::And,
            "|" => Op::Or,
            "^" => Op::Xor,
            "<" => Op::Lt,
            "<=" => Op::Le,
            ">" => Op::Gt,
            ">=" => Op::Ge,
            "==" => Op::Eq,
            "!=" => Op::Ne,
            "&&" | "||" => {
                // value context: both sides run for their effects, the result is 0 or 1
                let a = self.expr(l);
                let b = self.expr(r);
                return Ex::Bin(Op::Lt, Box::new(a), Box::new(b), at(n));
            }
            _ => return Ex::Unk,
        };
        let a = self.expr(l);
        let b = self.expr(r);
        Ex::Bin(op, Box::new(a), Box::new(b), at(n))
    }

    fn call(&mut self, n: Node<'a>) -> Ex {
        let Some(f) = n.child_by_field_name("function") else { return Ex::Unk };
        let mut recv = None;
        let name = match f.kind() {
            "identifier" => self.t(f).to_string(),
            "qualified_identifier" | "template_function" => self.t(f).split('<').next().unwrap_or("").to_string(),
            "field_expression" => {
                if let Some(a) = f.child_by_field_name("argument") {
                    recv = Some(self.expr(a));
                }
                f.child_by_field_name("field").map(|x| self.t(x).to_string()).unwrap_or_default()
            }
            _ => "<indirect>".to_string(),
        };
        // glib and C assertions: the condition holds after the call, or the function has returned
        if recv.is_none() && matches!(name.as_str(), "g_return_if_fail" | "g_return_val_if_fail" | "g_assert" | "assert") {
            if let Some(c) = n.child_by_field_name("arguments").and_then(|a| a.named_child(0)) {
                let (ok, fail) = (self.b.blk(), self.b.blk());
                self.cond(c, ok, fail);
                self.b.cur = fail;
                let rv = if name == "g_return_val_if_fail" { n.child_by_field_name("arguments").and_then(|a| a.named_child(1)).map(|v| self.expr(v)) } else { None };
                self.b.emit(I::Ret(rv, at(n)));
                self.b.cur = ok;
                return Ex::Unk;
            }
        }
        if recv.is_none() && matches!(name.as_str(), "g_return_if_reached" | "g_return_val_if_reached" | "g_assert_not_reached") {
            let rv = if name == "g_return_val_if_reached" { n.child_by_field_name("arguments").and_then(|a| a.named_child(0)).map(|v| self.expr(v)) } else { None };
            self.b.emit(I::Ret(rv, at(n)));
            self.b.unreachable();
            return Ex::Unk;
        }
        let mut args = Vec::new();
        if let Some(a) = n.child_by_field_name("arguments") {
            let mut cur = a.walk();
            for c in a.named_children(&mut cur) {
                if c.kind() == "comment" {
                    continue;
                }
                args.push(self.expr(c));
            }
        }
        let ret = self.b.facts.funcs.get(&name).map(|f| f.0).unwrap_or(Ty::UNK);
        self.tmp_call(&name, recv, args, n, ret)
    }

    fn lvalue(&mut self, n: Node<'a>) -> Option<Lv> {
        match self.expr(n) {
            Ex::Var(v) => Some(Lv::Var(v)),
            Ex::Index(b, i, _) => Some(Lv::Index(*b, *i)),
            Ex::Deref(p, _) => Some(Lv::Deref(*p)),
            Ex::Field(b, arrow, pv, _) => Some(Lv::Field(*b, arrow, pv)),
            _ => None,
        }
    }

    fn lv_ex(lv: &Lv, a: At) -> Ex {
        match lv {
            Lv::Var(v) => Ex::Var(*v),
            Lv::Index(b, i) => Ex::Index(Box::new(b.clone()), Box::new(i.clone()), a),
            Lv::Deref(p) => Ex::Deref(Box::new(p.clone()), a),
            Lv::Field(b, arrow, pv) => Ex::Field(Box::new(b.clone()), *arrow, *pv, a),
        }
    }

    fn assign(&mut self, n: Node<'a>) -> Ex {
        let (Some(l), Some(r), Some(o)) = (n.child_by_field_name("left"), n.child_by_field_name("right"), n.child_by_field_name("operator")) else { return Ex::Unk };
        let opt = self.t(o);
        let Some(lv) = self.lvalue(l) else {
            self.expr(r);
            return Ex::Unk;
        };
        let rhs = self.expr(r);
        let a = at(n);
        let val = if opt == "=" {
            rhs
        } else {
            let op = match opt {
                "+=" => Op::Add,
                "-=" => Op::Sub,
                "*=" => Op::Mul,
                "/=" => Op::Div,
                "%=" => Op::Rem,
                "<<=" => Op::Shl,
                ">>=" => Op::Shr,
                "&=" => Op::And,
                "|=" => Op::Or,
                "^=" => Op::Xor,
                _ => return Ex::Unk,
            };
            Ex::Bin(op, Box::new(Self::lv_ex(&lv, a)), Box::new(rhs), a)
        };
        let back = Self::lv_ex(&lv, a);
        self.b.emit(I::Set(lv, val, a));
        back
    }

    fn update(&mut self, n: Node<'a>, value: bool) -> Ex {
        let (Some(a), Some(o)) = (n.child_by_field_name("argument"), n.child_by_field_name("operator")) else { return Ex::Unk };
        let Some(lv) = self.lvalue(a) else { return Ex::Unk };
        let op = if self.t(o) == "++" { Op::Add } else { Op::Sub };
        let x = at(n);
        let cur = Self::lv_ex(&lv, x);
        let post = n.child(0).map(|c| c.id() == a.id()).unwrap_or(false);
        let old = if value && post {
            let t = self.b.tmp(Ty::UNK, line(n));
            self.b.emit(I::Set(Lv::Var(t), cur.clone(), x));
            Some(t)
        } else {
            None
        };
        self.b.emit(I::Set(lv, Ex::Bin(op, Box::new(cur.clone()), Box::new(Ex::Num(1, Ty::int(32, true))), x), x));
        match old {
            Some(t) => Ex::Var(t),
            None => cur,
        }
    }

    /// an expression whose value is dropped
    fn expr_stmt(&mut self, n: Node<'a>) {
        match n.kind() {
            "update_expression" => {
                self.update(n, false);
            }
            "comma_expression" => {
                if let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) {
                    self.expr_stmt(l);
                    self.expr_stmt(r);
                }
            }
            _ => {
                self.expr(n);
            }
        }
    }

    // ---- conditions ----

    pub fn cond(&mut self, n: Node<'a>, t: usize, f: usize) {
        let mut n = n;
        while matches!(n.kind(), "parenthesized_expression" | "condition_clause") {
            match n.named_child(0) {
                Some(c) => n = c,
                None => break,
            }
        }
        if n.kind() == "binary_expression" {
            if let (Some(l), Some(r), Some(o)) = (n.child_by_field_name("left"), n.child_by_field_name("right"), n.child_by_field_name("operator")) {
                match self.t(o) {
                    "&&" => {
                        let mid = self.b.blk();
                        self.cond(l, mid, f);
                        self.b.cur = mid;
                        self.cond(r, t, f);
                        return;
                    }
                    "||" => {
                        let mid = self.b.blk();
                        self.cond(l, t, mid);
                        self.b.cur = mid;
                        self.cond(r, t, f);
                        return;
                    }
                    _ => {}
                }
            }
        }
        if n.kind() == "unary_expression" && n.child_by_field_name("operator").map(|o| self.t(o) == "!").unwrap_or(false) {
            if let Some(a) = n.child_by_field_name("argument") {
                self.cond(a, f, t);
                return;
            }
        }
        let e = self.expr(n);
        let cur = self.b.cur;
        self.b.edge(cur, t, Some((e.clone(), true)));
        self.b.edge(cur, f, Some((e, false)));
    }

    // ---- statements ----

    pub fn stmt(&mut self, n: Node<'a>) {
        if self.b.over {
            return;
        }
        self.b.cfg.nodes += 1;
        match n.kind() {
            "compound_statement" => self.block(n),
            "declaration" => self.declaration(n),
            "expression_statement" => {
                if let Some(c) = n.named_child(0) {
                    self.expr_stmt(c);
                }
            }
            "if_statement" => {
                let (Some(c), Some(th)) = (n.child_by_field_name("condition"), n.child_by_field_name("consequence")) else { return };
                let (bt, bf, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.cond(c, bt, bf);
                self.b.cur = bt;
                self.scoped(th);
                self.b.jump(end);
                self.b.cur = bf;
                if let Some(a) = n.child_by_field_name("alternative") {
                    let inner = if a.kind() == "else_clause" { a.named_child(0) } else { Some(a) };
                    if let Some(i) = inner {
                        self.scoped(i);
                    }
                }
                self.b.jump(end);
                self.b.cur = end;
            }
            "while_statement" => {
                let (Some(c), Some(body)) = (n.child_by_field_name("condition"), n.child_by_field_name("body")) else { return };
                let (head, bb, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.b.jump(head);
                self.b.cur = head;
                self.cond(c, bb, end);
                self.b.loops.push((end, head));
                self.b.cur = bb;
                self.scoped(body);
                self.b.jump(head);
                self.b.loops.pop();
                self.b.cur = end;
            }
            "do_statement" => {
                let (Some(c), Some(body)) = (n.child_by_field_name("condition"), n.child_by_field_name("body")) else { return };
                let (bb, test, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.b.jump(bb);
                self.b.cur = bb;
                self.b.loops.push((end, test));
                self.scoped(body);
                self.b.jump(test);
                self.b.loops.pop();
                self.b.cur = test;
                self.cond(c, bb, end);
                self.b.cur = end;
            }
            "for_statement" => self.for_loop(n),
            "for_range_loop" => {
                let Some(body) = n.child_by_field_name("body") else { return };
                self.b.scopes.push(HashMap::new());
                if let Some(d) = n.child_by_field_name("declarator") {
                    let base = self.base_ty(n.child_by_field_name("type"));
                    if let Some((name, ty, _, _)) = self.declarator(d, base) {
                        let v = self.b.declare(&name, ty, -1, line(n));
                        self.b.emit(I::Decl(v));
                        self.b.emit(I::Set(Lv::Var(v), Ex::Unk, at(n)));
                    }
                }
                let (head, bb, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.b.jump(head);
                self.b.cur = head;
                let cur = self.b.cur;
                self.b.edge(cur, bb, None);
                self.b.edge(cur, end, None);
                self.b.loops.push((end, head));
                self.b.cur = bb;
                self.scoped(body);
                self.b.jump(head);
                self.b.loops.pop();
                self.b.cur = end;
                self.b.scopes.pop();
            }
            "switch_statement" => self.switch(n),
            "return_statement" => {
                let e = n.named_child(0).map(|c| self.expr(c));
                self.b.emit(I::Ret(e, at(n)));
                self.b.unreachable();
            }
            "break_statement" => {
                if let Some(&(brk, _)) = self.b.loops.last() {
                    self.b.jump(brk);
                }
                self.b.unreachable();
            }
            "continue_statement" => {
                if let Some(&(_, cont)) = self.b.loops.last() {
                    self.b.jump(cont);
                }
                self.b.unreachable();
            }
            "goto_statement" => {
                if let Some(l) = n.child_by_field_name("label") {
                    let cur = self.b.cur;
                    let name = self.t(l).to_string();
                    self.b.gotos.push((cur, name));
                }
                self.b.unreachable();
            }
            "labeled_statement" => {
                if let Some(l) = n.child_by_field_name("label") {
                    let nb = self.b.blk();
                    self.b.jump(nb);
                    self.b.cur = nb;
                    let name = self.t(l).to_string();
                    self.b.labels.insert(name, nb);
                }
                let mut cur = n.walk();
                let kids: Vec<Node> = n.named_children(&mut cur).filter(|c| c.kind() != "statement_identifier").collect();
                for k in kids {
                    self.stmt(k);
                }
            }
            "try_statement" => {
                let start = self.b.cur;
                let end = self.b.blk();
                if let Some(b) = n.child_by_field_name("body") {
                    self.stmt(b);
                }
                self.b.jump(end);
                let mut cur = n.walk();
                let catches: Vec<Node> = n.named_children(&mut cur).filter(|c| c.kind() == "catch_clause").collect();
                for c in catches {
                    let cb = self.b.blk();
                    self.b.edge(start, cb, None);
                    self.b.cur = cb;
                    if let Some(b) = c.child_by_field_name("body") {
                        self.stmt(b);
                    }
                    self.b.jump(end);
                }
                self.b.cur = end;
            }
            "preproc_if" | "preproc_ifdef" | "preproc_else" | "preproc_elif" | "linkage_specification" | "declaration_list" => {
                let mut cur = n.walk();
                let kids: Vec<Node> = n.named_children(&mut cur).collect();
                for k in kids {
                    self.stmt(k);
                }
            }
            "case_statement" => {
                let mut cur = n.walk();
                let kids: Vec<Node> = n.named_children(&mut cur).filter(|c| Some(c.id()) != n.child_by_field_name("value").map(|v| v.id())).collect();
                for k in kids {
                    self.stmt(k);
                }
            }
            _ => {}
        }
    }

    fn scoped(&mut self, n: Node<'a>) {
        self.b.scopes.push(HashMap::new());
        self.stmt(n);
        self.b.scopes.pop();
    }

    fn block(&mut self, n: Node<'a>) {
        self.b.scopes.push(HashMap::new());
        let mut cur = n.walk();
        let kids: Vec<Node> = n.named_children(&mut cur).collect();
        for k in kids {
            self.stmt(k);
            if self.b.over {
                break;
            }
        }
        self.b.scopes.pop();
    }

    fn declaration(&mut self, n: Node<'a>) {
        let Some(t) = n.child_by_field_name("type") else { return };
        let tx = self.t(t);
        let base = c_type(tx);
        let is_static = {
            let mut cur = n.walk();
            let r = n.children(&mut cur).any(|c| c.kind() == "storage_class_specifier" && (self.t(c) == "static" || self.t(c) == "extern"));
            r
        };
        let mut cur = n.walk();
        let ds: Vec<Node> = n.children_by_field_name("declarator", &mut cur).collect();
        for d in ds {
            if d.kind() == "function_declarator" {
                continue;
            }
            let Some((name, ty, bytes, init)) = self.declarator(d, base) else { continue };
            // initialiser first: `int x = x + 1` reads the outer x, but that case is rare and wrong either way
            let initex = init.map(|i| match i.kind() {
                "initializer_list" | "argument_list" => Ex::Unk,
                _ => self.expr(i),
            });
            let v = self.b.declare(&name, ty, bytes, line(d));
            if is_static {
                self.b.cfg.vars[v].global = true;
            }
            self.b.emit(I::Decl(v));
            if let Some(e) = initex {
                self.b.emit(I::Set(Lv::Var(v), e, at(d)));
            } else if is_static {
                self.b.emit(I::Set(Lv::Var(v), Ex::Unk, at(d)));
            } else if self.cpp && ty.k == K::Unk {
                self.b.emit(I::Set(Lv::Var(v), Ex::Unk, at(d)));
            }
        }
    }

    fn for_loop(&mut self, n: Node<'a>) {
        let Some(body) = n.child_by_field_name("body") else { return };
        self.b.scopes.push(HashMap::new());
        if let Some(i) = n.child_by_field_name("initializer") {
            if i.kind() == "declaration" {
                self.declaration(i);
            } else {
                self.expr_stmt(i);
            }
        }
        let (head, bb, step, end) = (self.b.blk(), self.b.blk(), self.b.blk(), self.b.blk());
        self.b.jump(head);
        self.b.cur = head;
        match n.child_by_field_name("condition") {
            Some(c) => self.cond(c, bb, end),
            None => {
                let cur = self.b.cur;
                self.b.edge(cur, bb, None);
            }
        }
        self.b.loops.push((end, step));
        self.b.cur = bb;
        self.scoped(body);
        self.b.jump(step);
        self.b.loops.pop();
        self.b.cur = step;
        if let Some(u) = n.child_by_field_name("update") {
            self.expr_stmt(u);
        }
        self.b.jump(head);
        self.b.cur = end;
        self.b.scopes.pop();
    }

    fn switch(&mut self, n: Node<'a>) {
        let (Some(c), Some(body)) = (n.child_by_field_name("condition"), n.child_by_field_name("body")) else { return };
        let ce = match c.kind() {
            "condition_clause" | "parenthesized_expression" => c.named_child(0).map(|x| self.expr(x)).unwrap_or(Ex::Unk),
            _ => self.expr(c),
        };
        let t = self.b.tmp(Ty::UNK, line(n));
        self.b.emit(I::Set(Lv::Var(t), ce, at(c)));
        let head = self.b.cur;
        let end = self.b.blk();
        let outer_cont = self.b.loops.last().map(|l| l.1).unwrap_or(end);
        self.b.loops.push((end, outer_cont));
        let mut has_default = false;
        let mut cur = body.walk();
        let cases: Vec<Node> = body.named_children(&mut cur).collect();
        let mut first = true;
        for cs in cases {
            if cs.kind() != "case_statement" {
                self.stmt(cs);
                continue;
            }
            let nb = self.b.blk();
            if !first {
                self.b.jump(nb);
            }
            first = false;
            match cs.child_by_field_name("value") {
                Some(v) => {
                    let ve = self.expr(v);
                    self.b.edge(head, nb, Some((Ex::Bin(Op::Eq, Box::new(Ex::Var(t)), Box::new(ve), at(cs)), true)));
                }
                None => {
                    has_default = true;
                    self.b.edge(head, nb, None);
                }
            }
            self.b.cur = nb;
            self.stmt(cs);
        }
        if first {
            self.b.edge(head, end, None);
        } else {
            self.b.jump(end);
            if !has_default {
                self.b.edge(head, end, None);
            }
        }
        self.b.loops.pop();
        self.b.cur = end;
    }

    /// parameters of the function become the first variables
    pub fn params(&mut self, decl: Node<'a>) {
        let mut cur = decl;
        loop {
            match cur.kind() {
                "function_declarator" => break,
                "pointer_declarator" | "reference_declarator" | "parenthesized_declarator" => match cur.child_by_field_name("declarator").or_else(|| cur.named_child(0)) {
                    Some(c) => cur = c,
                    None => return,
                },
                _ => return,
            }
        }
        let Some(pl) = cur.child_by_field_name("parameters") else { return };
        let mut c = pl.walk();
        let ps: Vec<Node> = pl.named_children(&mut c).filter(|p| p.kind() == "parameter_declaration").collect();
        for (i, p) in ps.into_iter().enumerate() {
            let base = self.base_ty(p.child_by_field_name("type"));
            let Some(d) = p.child_by_field_name("declarator") else { continue };
            let Some((name, ty, _, _)) = self.declarator(d, base) else { continue };
            let v = self.b.declare(&name, ty, -1, line(p));
            self.b.cfg.vars[v].param = Some(i.min(47) as u8);
            self.b.cfg.nparams += 1;
        }
    }
}
