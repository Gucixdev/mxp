//! Rust to the flow IR. Same shape as `lower_c`: expressions are pure trees, calls and control flow become
//! instructions and blocks. Integer types come from annotations, suffixes, `as` casts and signatures of the same file;
//! everything else stays unknown and is never reported on.

use std::collections::HashMap;

use tree_sitter::Node;

use super::ir::*;
use super::lower::*;

pub struct Facts;

pub fn ret_type(src: &str, n: Node) -> Ty {
    rs_type(src, n)
}

fn rs_type(src: &str, n: Node) -> Ty {
    match n.kind() {
        "primitive_type" | "type_identifier" => prim(text(src, n)).unwrap_or(Ty::UNK),
        // a raw pointer keeps its element type; references are never NULL and carry no memory state here
        "pointer_type" => n.child_by_field_name("type").map(|t| Ty::ptr_to(rs_type(src, t))).unwrap_or(Ty::UNK),
        // `&[u8]`, `[u8; 4]`, `Vec<u8>`: what an index into it yields is known, the container is not tracked
        "reference_type" => {
            let inner = n.child_by_field_name("type").map(|t| rs_type(src, t)).unwrap_or(Ty::UNK);
            if inner.k == K::Ptr { inner } else { Ty::UNK }
        }
        "slice_type" | "array_type" => {
            let el = n.child_by_field_name("element").map(|t| rs_type(src, t)).unwrap_or(Ty::UNK);
            if el.k == K::Int && el.bits > 0 { Ty::ptr_to(el) } else { Ty::UNK }
        }
        "generic_type" => {
            let base = n.child_by_field_name("type").map(|t| text(src, t)).unwrap_or("");
            let el = n.child_by_field_name("type_arguments").and_then(|a| a.named_child(0)).map(|t| rs_type(src, t)).unwrap_or(Ty::UNK);
            if base == "Vec" && el.k == K::Int && el.bits > 0 { Ty::ptr_to(el) } else { Ty::UNK }
        }
        _ => Ty::UNK,
    }
}

fn array_bytes(src: &str, n: Node, consts: &HashMap<String, i128>) -> Option<(Ty, i64)> {
    if n.kind() != "array_type" {
        return None;
    }
    let el = rs_type(src, n.child_by_field_name("element")?);
    let len = n.child_by_field_name("length")?;
    let l = parse_int(text(src, len)).map(|x| x.0).or_else(|| consts.get(text(src, len)).copied())?;
    if el.k != K::Int || l < 0 || l > 1 << 24 {
        return None;
    }
    Some((el, l as i64 * (el.bits as i64 / 8).max(1)))
}

impl Facts {
    /// constants, field types and function signatures of the file
    pub fn collect(root: Node, src: &str) -> FileFacts {
        let mut f = FileFacts::default();
        let mut stack = vec![root];
        while let Some(n) = stack.pop() {
            match n.kind() {
                "const_item" | "static_item" => {
                    if let (Some(nm), Some(v)) = (n.child_by_field_name("name"), n.child_by_field_name("value")) {
                        if let Some((x, _)) = parse_int(text(src, v)) {
                            f.consts.insert(text(src, nm).to_string(), x);
                        }
                    }
                }
                "field_declaration" => {
                    if let (Some(nm), Some(t)) = (n.child_by_field_name("name"), n.child_by_field_name("type")) {
                        let ty = rs_type(src, t);
                        if ty.k != K::Unk {
                            f.fields.entry(text(src, nm).to_string()).or_insert(ty);
                        }
                    }
                }
                "function_item" => {
                    if let Some(nm) = n.child_by_field_name("name") {
                        let ret = n.child_by_field_name("return_type").map(|t| rs_type(src, t)).unwrap_or(Ty::UNK);
                        let mut ps = Vec::new();
                        if let Some(pl) = n.child_by_field_name("parameters") {
                            let mut c = pl.walk();
                            for p in pl.named_children(&mut c) {
                                ps.push(p.child_by_field_name("type").map(|t| rs_type(src, t)).unwrap_or(Ty::UNK));
                            }
                        }
                        f.funcs.insert(text(src, nm).to_string(), (ret, ps));
                    }
                }
                _ => {}
            }
            let mut c = n.walk();
            for k in n.children(&mut c) {
                stack.push(k);
            }
        }
        f
    }
}

pub struct RL<'a> {
    pub b: B<'a>,
}

impl<'a> RL<'a> {
    pub fn new(b: B<'a>) -> RL<'a> {
        RL { b }
    }

    fn t(&self, n: Node) -> &'a str {
        text(self.b.src, n)
    }

    fn tmp_call(&mut self, name: &str, recv: Option<Ex>, args: Vec<Ex>, n: Node, ret: Ty, chain: String) -> Ex {
        let site = self.b.site();
        let d = self.b.tmp(ret, line(n));
        self.b.emit(I::Call(CallI { dst: Some(d), name: name.to_string(), recv, args, at: at(n), site, chain, ret }));
        Ex::Var(d)
    }

    pub fn params(&mut self, f: Node<'a>) {
        let Some(pl) = f.child_by_field_name("parameters") else { return };
        let mut c = pl.walk();
        let ps: Vec<Node> = pl.named_children(&mut c).collect();
        for (i, p) in ps.into_iter().enumerate() {
            if p.kind() != "parameter" {
                continue;
            }
            let ty = p.child_by_field_name("type").map(|t| rs_type(self.b.src, t)).unwrap_or(Ty::UNK);
            let Some(pat) = p.child_by_field_name("pattern") else { continue };
            let name = if pat.kind() == "identifier" { self.t(pat).to_string() } else { format!("_p{i}") };
            let v = self.b.declare(&name, ty, -1, line(p));
            self.b.cfg.vars[v].param = Some(i.min(47) as u8);
            let declared = p.child_by_field_name("type").map(|t| self.t(t)).unwrap_or("");
            self.b.cfg.vars[v].plain = ty.k == K::Int || matches!(declared, "f32" | "f64" | "bool" | "char");
            self.b.cfg.nparams += 1;
        }
    }

    // ---- expressions ----

    pub fn expr(&mut self, n: Node<'a>) -> Ex {
        self.b.cfg.nodes += 1;
        match n.kind() {
            "integer_literal" => match parse_int(self.t(n)) {
                Some((v, suf)) => Ex::Num(v, prim(&suf).unwrap_or(Ty::LIT)),
                None => Ex::Unk,
            },
            "boolean_literal" => Ex::Num(if self.t(n) == "true" { 1 } else { 0 }, Ty::LIT),
            "char_literal" => Ex::Num(self.t(n).trim_matches('\'').chars().next().map(|c| c as i128).unwrap_or(0), Ty::int(32, false)),
            "string_literal" | "raw_string_literal" => Ex::Str(self.t(n).len().saturating_sub(2) as u32),
            "identifier" => {
                let t = self.t(n);
                if let Some(v) = self.b.lookup(t) {
                    return Ex::Var(v);
                }
                if let Some(v) = self.b.facts.consts.get(t) {
                    return Ex::Num(*v, Ty::LIT);
                }
                Ex::Var(self.b.var(t, line(n)))
            }
            "scoped_identifier" => {
                let t: String = self.t(n).chars().filter(|c| !c.is_whitespace()).collect();
                let short = t.strip_prefix("std::").or_else(|| t.strip_prefix("core::")).unwrap_or(&t);
                if let Some((v, ty)) = limit(short).or_else(|| limit(&short.rsplit("::").take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("::"))) {
                    return Ex::Num(v, ty);
                }
                match t.rsplit("::").next().and_then(|l| self.b.facts.consts.get(l)) {
                    Some(v) => Ex::Num(*v, Ty::LIT),
                    None => Ex::Unk,
                }
            }
            "parenthesized_expression" => n.named_child(0).map(|c| self.expr(c)).unwrap_or(Ex::Unk),
            "binary_expression" => self.binary(n),
            "unary_expression" => {
                let Some(a) = n.named_child(0) else { return Ex::Unk };
                let op = n.child(0).map(|c| self.t(c)).unwrap_or("");
                let e = self.expr(a);
                match op {
                    "-" => Ex::Neg(Box::new(e)),
                    "*" => Ex::Deref(Box::new(e), at(n)),
                    // `!x` on an integer is a bitwise complement: not modelled
                    _ => Ex::Unk,
                }
            }
            "reference_expression" => {
                let Some(v) = n.child_by_field_name("value") else { return Ex::Unk };
                let mutable = n.children(&mut n.walk()).any(|c| c.kind() == "mutable_specifier");
                let e = self.expr(v);
                // a mutable borrow may change the variable behind the callee's back
                if mutable && matches!(e, Ex::Var(_)) { Ex::Addr(Box::new(e)) } else { e }
            }
            "type_cast_expression" => {
                let (Some(t), Some(v)) = (n.child_by_field_name("type"), n.child_by_field_name("value")) else { return Ex::Unk };
                let ty = rs_type(self.b.src, t);
                let e = self.expr(v);
                if ty.k == K::Unk { Ex::Unk } else { Ex::Cast(ty, Box::new(e), at(n)) }
            }
            "call_expression" => self.call(n),
            "macro_invocation" => self.macro_call(n),
            "index_expression" => {
                let (Some(a), Some(i)) = (n.named_child(0), n.named_child(1)) else { return Ex::Unk };
                let (b, i) = (self.expr(a), self.expr(i));
                Ex::Index(Box::new(b), Box::new(i), at(n))
            }
            "field_expression" => {
                let (Some(a), Some(f)) = (n.child_by_field_name("value"), n.child_by_field_name("field")) else { return Ex::Unk };
                let base = self.expr(a);
                let path: String = self.t(n).chars().filter(|c| !c.is_whitespace()).collect();
                let pv = if simple_path(&path) {
                    let bv = if let Ex::Var(v) = &base { Some(*v) } else { None };
                    Some(self.b.field_var(&path, bv, self.t(f), line(n)))
                } else {
                    None
                };
                Ex::Field(Box::new(base), false, pv, at(n))
            }
            "assignment_expression" | "compound_assignment_expr" => self.assign(n),
            "try_expression" | "await_expression" => n.named_child(0).map(|c| self.expr(c)).unwrap_or(Ex::Unk),
            "if_expression" | "match_expression" | "block" | "unsafe_block" | "loop_expression" | "while_expression" | "for_expression" => {
                let t = self.b.tmp(Ty::UNK, line(n));
                self.value_of(n, Some(t));
                Ex::Var(t)
            }
            "return_expression" | "break_expression" | "continue_expression" => {
                self.stmt(n);
                Ex::Unk
            }
            _ => Ex::Unk,
        }
    }

    fn binary(&mut self, n: Node<'a>) -> Ex {
        let (Some(l), Some(r), Some(o)) = (n.child_by_field_name("left"), n.child_by_field_name("right"), n.child_by_field_name("operator")) else { return Ex::Unk };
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
        let Some(mut f) = n.child_by_field_name("function") else { return Ex::Unk };
        if f.kind() == "generic_function" {
            if let Some(g) = f.child_by_field_name("function") {
                f = g;
            }
        }
        let mut recv = None;
        let name = match f.kind() {
            // a closure or function pointer held in a variable is not the library function of the same name
            "identifier" if self.b.lookup(self.t(f)).is_some() => format!("${}", self.t(f)),
            "identifier" => self.t(f).to_string(),
            "scoped_identifier" => self.t(f).chars().filter(|c| !c.is_whitespace()).collect(),
            "field_expression" => {
                if let Some(v) = f.child_by_field_name("value") {
                    recv = Some(self.expr(v));
                }
                f.child_by_field_name("field").map(|x| self.t(x).to_string()).unwrap_or_default()
            }
            _ => "<indirect>".to_string(),
        };
        // `buf.len()` is the variable `buf.len`: a guard on it can be told to a later subtraction, and a call that changes
        // `buf` resets it
        if name == "len" && n.child_by_field_name("arguments").is_some_and(|a| a.named_child_count() == 0) {
            let bv = match &recv {
                Some(Ex::Var(v)) => Some(*v),
                Some(Ex::Field(_, _, Some(p), _)) => Some(*p),
                _ => None,
            };
            if let (Some(b), Some(r)) = (bv, recv.clone()) {
                let path = format!("{}.len", self.b.cfg.vars[b].name);
                let fv = self.b.field_var(&path, Some(b), "len", line(n));
                self.b.cfg.vars[fv].ty = Ty::int(64, false);
                return Ex::Field(Box::new(r), false, Some(fv), at(n));
            }
        }
        let mut args = Vec::new();
        if let Some(a) = n.child_by_field_name("arguments") {
            let mut cur = a.walk();
            for c in a.named_children(&mut cur) {
                if c.kind() != "line_comment" && c.kind() != "block_comment" {
                    args.push(self.expr(c));
                }
            }
        }
        let own = self.b.facts.funcs.get(&name).map(|f| f.0);
        let ret = own.unwrap_or(Ty::UNK);
        let txt = self.t(n);
        let chain = if matches!(name.as_str(), "arg" | "args" | "status" | "output" | "spawn") || name.ends_with("Command::new") { txt.chars().take(300).collect() } else { String::new() };
        self.tmp_call(&name, recv, args, n, ret, chain)
    }

    /// `format!(..)` and friends: the identifiers inside the token tree are the arguments
    fn macro_call(&mut self, n: Node<'a>) -> Ex {
        let Some(m) = n.child_by_field_name("macro") else { return Ex::Unk };
        let name = self.t(m).rsplit("::").next().unwrap_or("").to_string();
        if matches!(name.as_str(), "panic" | "unreachable" | "todo" | "unimplemented") {
            self.b.emit(I::Exit);
            self.b.unreachable();
            return Ex::Unk;
        }
        let mut args = Vec::new();
        let mut stack: Vec<Node> = n.children(&mut n.walk()).filter(|c| c.kind() == "token_tree").collect();
        let mut first = true;
        while let Some(tt) = stack.pop() {
            let mut c = tt.walk();
            for k in tt.named_children(&mut c) {
                match k.kind() {
                    "string_literal" if first => {
                        first = false;
                        args.push(Ex::Str(self.t(k).len().saturating_sub(2) as u32));
                        // `{name}` and `{name:?}` in the format string read the variable `name`
                        for id in inline_names(self.t(k)) {
                            if let Some(v) = self.b.lookup(&id) {
                                args.push(Ex::Var(v));
                            }
                        }
                    }
                    "identifier" => {
                        if let Some(v) = self.b.lookup(self.t(k)) {
                            args.push(Ex::Var(v));
                        }
                    }
                    "token_tree" => stack.push(k),
                    _ => {}
                }
            }
        }
        if matches!(name.as_str(), "format" | "println" | "print" | "eprintln" | "eprint" | "write" | "writeln" | "vec") {
            let ty = Ty::UNK;
            return self.tmp_call(&name, None, args, n, ty, String::new());
        }
        Ex::Unk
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
        let (Some(l), Some(r)) = (n.child_by_field_name("left"), n.child_by_field_name("right")) else { return Ex::Unk };
        let opt = n.child_by_field_name("operator").map(|o| self.t(o)).unwrap_or("=");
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
        self.b.emit(I::Set(lv, val, a));
        Ex::Unk
    }

    // ---- conditions ----

    pub fn cond(&mut self, n: Node<'a>, t: usize, f: usize) {
        let mut n = n;
        while n.kind() == "parenthesized_expression" {
            match n.named_child(0) {
                Some(c) => n = c,
                None => break,
            }
        }
        match n.kind() {
            "binary_expression" => {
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
            "unary_expression" if n.child(0).map(|c| self.t(c) == "!").unwrap_or(false) => {
                if let Some(a) = n.named_child(0) {
                    self.cond(a, f, t);
                    return;
                }
            }
            "let_condition" => {
                // `if let Some(x) = e`: x gets the value of e, the branch is not decided
                if let Some(v) = n.child_by_field_name("value") {
                    let e = self.expr(v);
                    if let Some(p) = n.child_by_field_name("pattern") {
                        self.bind(p, &e);
                    }
                }
                let cur = self.b.cur;
                self.b.edge(cur, t, None);
                self.b.edge(cur, f, None);
                return;
            }
            "let_chain" => {
                let mut c = n.walk();
                let parts: Vec<Node> = n.named_children(&mut c).collect();
                let mut next = self.b.cur;
                for (i, p) in parts.iter().enumerate() {
                    self.b.cur = next;
                    if i + 1 == parts.len() {
                        self.cond(*p, t, f);
                    } else {
                        let mid = self.b.blk();
                        self.cond(*p, mid, f);
                        next = mid;
                    }
                }
                return;
            }
            _ => {}
        }
        // `p.is_null()` reads as the test `p == 0`: true means the pointer is NULL
        if n.kind() == "call_expression" {
            if let Some(func) = n.child_by_field_name("function") {
                if func.kind() == "field_expression" && func.child_by_field_name("field").map(|x| self.t(x) == "is_null").unwrap_or(false) {
                    if let Some(r) = func.child_by_field_name("value") {
                        let e = self.expr(r);
                        let cur = self.b.cur;
                        self.b.edge(cur, t, Some((e.clone(), false)));
                        self.b.edge(cur, f, Some((e, true)));
                        return;
                    }
                }
            }
        }
        // `s.is_char_boundary(i)` is true for 0, so a false answer means i > 0
        if n.kind() == "call_expression" {
            if let Some(func) = n.child_by_field_name("function") {
                if func.kind() == "field_expression" && func.child_by_field_name("field").map(|x| self.t(x) == "is_char_boundary").unwrap_or(false) {
                    let arg = n.child_by_field_name("arguments").and_then(|a| a.named_child(0));
                    if let Some(a) = arg {
                        let recv = func.child_by_field_name("value");
                        if let Some(r) = recv {
                            self.expr(r);
                        }
                        let i = self.expr(a);
                        let cur = self.b.cur;
                        let pos = Ex::Bin(Op::Gt, Box::new(i), Box::new(Ex::Num(0, Ty::LIT)), at(n));
                        self.b.edge(cur, t, None);
                        self.b.edge(cur, f, Some((pos, true)));
                        return;
                    }
                }
            }
        }
        let e = self.expr(n);
        let cur = self.b.cur;
        self.b.edge(cur, t, Some((e.clone(), true)));
        self.b.edge(cur, f, Some((e, false)));
    }

    /// names bound by a pattern take the value that was matched
    fn bind(&mut self, p: Node<'a>, val: &Ex) {
        let mut stack = vec![p];
        let mut names = Vec::new();
        while let Some(n) = stack.pop() {
            match n.kind() {
                "identifier" => {
                    let t = self.t(n);
                    if t.chars().next().is_some_and(|c| c.is_lowercase() || c == '_') {
                        names.push((t.to_string(), n));
                    }
                }
                "scoped_identifier" | "type_identifier" | "field_identifier" | "string_literal" | "integer_literal" => {}
                _ => {
                    let mut c = n.walk();
                    for k in n.named_children(&mut c) {
                        // the constructor in `Some(x)` is a path, its fields are the bindings
                        if n.kind() == "tuple_struct_pattern" && k.id() == n.child_by_field_name("type").map(|t| t.id()).unwrap_or(0) {
                            continue;
                        }
                        stack.push(k);
                    }
                }
            }
        }
        for (name, node) in names {
            let v = self.b.declare(&name, Ty::UNK, -1, line(node));
            self.b.emit(I::Decl(v));
            self.b.emit(I::Set(Lv::Var(v), val.clone(), at(node)));
        }
    }

    // ---- statements ----

    pub fn stmt(&mut self, n: Node<'a>) {
        if self.b.over {
            return;
        }
        self.b.cfg.nodes += 1;
        match n.kind() {
            "let_declaration" => self.let_decl(n),
            "expression_statement" => {
                if let Some(c) = n.named_child(0) {
                    self.stmt_expr(c);
                }
            }
            "const_item" | "static_item" => {
                if let (Some(nm), Some(v)) = (n.child_by_field_name("name"), n.child_by_field_name("value")) {
                    if let Some((x, _)) = parse_int(self.t(v)) {
                        let ty = n.child_by_field_name("type").map(|t| rs_type(self.b.src, t)).unwrap_or(Ty::LIT);
                        let var = self.b.declare(self.t(nm), ty, -1, line(n));
                        self.b.emit(I::Decl(var));
                        self.b.emit(I::Set(Lv::Var(var), Ex::Num(x, Ty::LIT), at(n)));
                    }
                }
            }
            _ => self.stmt_expr(n),
        }
    }

    /// an expression in statement position
    fn stmt_expr(&mut self, n: Node<'a>) {
        match n.kind() {
            "if_expression" | "match_expression" | "block" | "unsafe_block" | "loop_expression" | "while_expression" | "for_expression" => self.value_of(n, None),
            "return_expression" => {
                let e = n.named_child(0).map(|c| self.expr(c));
                self.b.emit(I::Ret(e, at(n)));
                self.b.unreachable();
            }
            "break_expression" => {
                if let Some(&(brk, _)) = self.b.loops.last() {
                    self.b.jump(brk);
                }
                self.b.unreachable();
            }
            "continue_expression" => {
                if let Some(&(_, cont)) = self.b.loops.last() {
                    self.b.jump(cont);
                }
                self.b.unreachable();
            }
            "let_declaration" | "const_item" | "static_item" => self.stmt(n),
            "line_comment" | "block_comment" | "empty_statement" | "function_item" | "struct_item" | "enum_item" | "impl_item" | "use_declaration" | "mod_item" | "attribute_item" | "macro_definition" | "type_item" | "trait_item" => {}
            _ => {
                self.expr(n);
            }
        }
    }

    fn let_decl(&mut self, n: Node<'a>) {
        let Some(p) = n.child_by_field_name("pattern") else { return };
        let ann = n.child_by_field_name("type");
        let mut ty = ann.map(|t| rs_type(self.b.src, t)).unwrap_or(Ty::UNK);
        let mut arr = -1;
        if let Some(t) = ann {
            if let Some((el, bytes)) = array_bytes(self.b.src, t, &self.b.facts.consts) {
                ty = Ty::ptr_to(el);
                arr = bytes;
            }
        }
        // `[0u8; 16]` declares a buffer of 16 elements of the literal's type
        let mut init = None;
        if let Some(v) = n.child_by_field_name("value") {
            if v.kind() == "array_expression" {
                if let Some(len) = v.child_by_field_name("length") {
                    let l = parse_int(self.t(len)).map(|x| x.0).or_else(|| self.b.facts.consts.get(self.t(len)).copied());
                    let el = v.named_child(0).filter(|c| c.id() != len.id()).map(|c| match self.expr(c) {
                        Ex::Num(_, t) if t.k == K::Int && !t.lit => t,
                        _ => Ty::int(8, false),
                    });
                    if let (Some(l), Some(el)) = (l, el) {
                        if (0..1 << 24).contains(&l) {
                            ty = Ty::ptr_to(el);
                            arr = l as i64 * (el.bits as i64 / 8).max(1);
                        }
                    }
                }
            } else {
                init = Some(self.expr(v));
            }
        }
        if p.kind() == "identifier" {
            let v = self.b.declare(self.t(p), ty, arr, line(n));
            self.b.emit(I::Decl(v));
            if let Some(e) = init {
                self.b.emit(I::Set(Lv::Var(v), e, at(n)));
            } else if arr < 0 && n.child_by_field_name("value").is_some() {
                self.b.emit(I::Set(Lv::Var(v), Ex::Unk, at(n)));
            }
        } else if let Some(e) = init {
            self.bind(p, &e);
        }
        if let Some(alt) = n.child_by_field_name("alternative") {
            // let-else: the else block diverges
            let (bt, end) = (self.b.blk(), self.b.blk());
            let cur = self.b.cur;
            self.b.edge(cur, bt, None);
            self.b.edge(cur, end, None);
            self.b.cur = bt;
            self.stmt_expr(alt);
            self.b.jump(end);
            self.b.cur = end;
        }
    }

    pub fn value_of_body(&mut self, body: Node<'a>, dst: V) {
        self.value_of(body, Some(dst));
    }

    /// control flow whose value, when `dst` is set, is the tail expression of the taken branch
    fn value_of(&mut self, n: Node<'a>, dst: Option<V>) {
        match n.kind() {
            "block" | "unsafe_block" => {
                let b = if n.kind() == "unsafe_block" { n.named_child(0).filter(|c| c.kind() == "block") } else { Some(n) };
                if let Some(b) = b {
                    self.block(b, dst);
                }
            }
            "if_expression" => {
                let Some(c) = n.child_by_field_name("condition") else { return };
                let (bt, bf, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.b.scopes.push(HashMap::new());
                self.cond(c, bt, bf);
                self.b.cur = bt;
                if let Some(th) = n.child_by_field_name("consequence") {
                    self.value_of(th, dst);
                }
                self.b.scopes.pop();
                self.b.jump(end);
                self.b.cur = bf;
                if let Some(a) = n.child_by_field_name("alternative") {
                    if let Some(i) = a.named_child(0) {
                        self.value_of(i, dst);
                    }
                }
                self.b.jump(end);
                self.b.cur = end;
            }
            "while_expression" => {
                let (Some(c), Some(body)) = (n.child_by_field_name("condition"), n.child_by_field_name("body")) else { return };
                let (head, bb, end) = (self.b.blk(), self.b.blk(), self.b.blk());
                self.b.jump(head);
                self.b.cur = head;
                self.b.scopes.push(HashMap::new());
                self.cond(c, bb, end);
                self.b.loops.push((end, head));
                self.b.cur = bb;
                self.value_of(body, None);
                self.b.jump(head);
                self.b.loops.pop();
                self.b.scopes.pop();
                self.b.cur = end;
            }
            "loop_expression" => {
                let Some(body) = n.child_by_field_name("body") else { return };
                let (head, end) = (self.b.blk(), self.b.blk());
                self.b.jump(head);
                self.b.cur = head;
                self.b.loops.push((end, head));
                self.value_of(body, None);
                self.b.jump(head);
                self.b.loops.pop();
                self.b.cur = end;
            }
            "for_expression" => self.for_loop(n),
            "match_expression" => self.match_expr(n, dst),
            _ => {
                let e = self.expr(n);
                if let Some(d) = dst {
                    self.b.emit(I::Set(Lv::Var(d), e, at(n)));
                }
            }
        }
    }

    fn block(&mut self, n: Node<'a>, dst: Option<V>) {
        self.b.scopes.push(HashMap::new());
        let mut cur = n.walk();
        let kids: Vec<Node> = n.named_children(&mut cur).filter(|c| !matches!(c.kind(), "line_comment" | "block_comment")).collect();
        let last = kids.len().saturating_sub(1);
        for (i, k) in kids.into_iter().enumerate() {
            if self.b.over {
                break;
            }
            if i == last && dst.is_some() {
                // the tail has no `;`: its value is the block's value
                let inner = if k.kind() == "expression_statement" && !self.t(k).trim_end().ends_with(';') { k.named_child(0).unwrap_or(k) } else { k };
                if !matches!(inner.kind(), "let_declaration" | "empty_statement") && !(k.kind() == "expression_statement" && self.t(k).trim_end().ends_with(';')) {
                    self.value_of(inner, dst);
                    continue;
                }
            }
            self.stmt(k);
        }
        self.b.scopes.pop();
    }

    fn for_loop(&mut self, n: Node<'a>) {
        let (Some(p), Some(v), Some(body)) = (n.child_by_field_name("pattern"), n.child_by_field_name("value"), n.child_by_field_name("body")) else { return };
        self.b.scopes.push(HashMap::new());
        let (head, bb, step, end) = (self.b.blk(), self.b.blk(), self.b.blk(), self.b.blk());
        let mut range = None;
        if v.kind() == "range_expression" && p.kind() == "identifier" {
            let (lo, hi) = (v.named_child(0), v.named_child(1));
            let incl = self.t(v).contains("..=");
            if let (Some(lo), Some(hi)) = (lo, hi) {
                let (l, h) = (self.expr(lo), self.expr(hi));
                // the counter has the type of the bound that has one
                let hty = match &h {
                    Ex::Var(x) => self.b.cfg.vars[*x].ty,
                    Ex::Num(_, t) => *t,
                    _ => Ty::UNK,
                };
                let ty = if hty.k == K::Int && !hty.lit { hty } else { Ty::UNK };
                let i = self.b.declare(self.t(p), ty, -1, line(p));
                self.b.emit(I::Decl(i));
                let lv = if ty.k == K::Int { Ex::Cast(ty, Box::new(l), at(lo)) } else { l };
                self.b.emit(I::Set(Lv::Var(i), lv, at(p)));
                range = Some((i, h, incl));
            }
        }
        if range.is_none() {
            let e = self.expr(v);
            if p.kind() == "identifier" {
                let i = self.b.declare(self.t(p), Ty::UNK, -1, line(p));
                self.b.emit(I::Decl(i));
                self.b.emit(I::Set(Lv::Var(i), Ex::Unk, at(p)));
            } else {
                self.bind(p, &e);
            }
        }
        self.b.jump(head);
        self.b.cur = head;
        if let Some((_, h, _)) = &range {
            let lo_const = n.child_by_field_name("value").and_then(|v| v.named_child(0)).is_some_and(|lo| parse_int(self.t(lo)).is_some());
            if lo_const && matches!(h, Ex::Num(..)) {
                self.b.cfg.blks[head].counted = true;
            }
        }
        match &range {
            Some((i, h, incl)) => {
                let e = Ex::Bin(if *incl { Op::Le } else { Op::Lt }, Box::new(Ex::Var(*i)), Box::new(h.clone()), at(n));
                let cur = self.b.cur;
                self.b.edge(cur, bb, Some((e.clone(), true)));
                self.b.edge(cur, end, Some((e, false)));
            }
            None => {
                let cur = self.b.cur;
                self.b.edge(cur, bb, None);
                self.b.edge(cur, end, None);
            }
        }
        self.b.loops.push((end, step));
        self.b.cur = bb;
        self.value_of(body, None);
        self.b.jump(step);
        self.b.loops.pop();
        self.b.cur = step;
        if let Some((i, _, _)) = &range {
            let a = at(n);
            self.b.emit(I::Set(Lv::Var(*i), Ex::Bin(Op::Add, Box::new(Ex::Var(*i)), Box::new(Ex::Num(1, Ty::LIT)), a), a));
        }
        self.b.jump(head);
        self.b.cur = end;
        self.b.scopes.pop();
    }

    fn match_expr(&mut self, n: Node<'a>, dst: Option<V>) {
        let (Some(v), Some(body)) = (n.child_by_field_name("value"), n.child_by_field_name("body")) else { return };
        let ve = self.expr(v);
        let t = self.b.tmp(Ty::UNK, line(n));
        self.b.emit(I::Set(Lv::Var(t), ve, at(v)));
        let head = self.b.cur;
        let end = self.b.blk();
        let mut c = body.walk();
        let arms: Vec<Node> = body.named_children(&mut c).filter(|a| a.kind() == "match_arm").collect();
        let mut wild = false;
        for arm in arms {
            let nb = self.b.blk();
            let pat = arm.child_by_field_name("pattern");
            // `0 => ..` narrows the scrutinee; a name or `_` matches everything
            let mut guard = None;
            if let Some(p) = pat {
                let mut inner = p;
                while matches!(inner.kind(), "match_pattern") {
                    match inner.named_child(0) {
                        Some(x) => inner = x,
                        None => break,
                    }
                }
                if inner.kind() == "integer_literal" {
                    if let Some((x, _)) = parse_int(self.t(inner)) {
                        guard = Some((Ex::Bin(Op::Eq, Box::new(Ex::Var(t)), Box::new(Ex::Num(x, Ty::LIT)), at(inner)), true));
                    }
                } else if matches!(inner.kind(), "identifier") || self.t(inner) == "_" {
                    wild = true;
                }
            }
            self.b.edge(head, nb, guard);
            self.b.cur = nb;
            self.b.scopes.push(HashMap::new());
            if let Some(p) = pat {
                self.bind(p, &Ex::Var(t));
            }
            if let Some(val) = arm.child_by_field_name("value") {
                self.value_of(val, dst);
            }
            self.b.scopes.pop();
            self.b.jump(end);
        }
        if !wild {
            self.b.edge(head, end, None);
        }
        self.b.cur = end;
    }
}

/// identifiers captured inside a format string: `{who}`, `{who:?}`, `{w:>width$}` (`{{` is a literal brace)
fn inline_names(lit: &str) -> Vec<String> {
    let b = lit.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'{' {
            if b.get(i + 1) == Some(&b'{') {
                i += 2;
                continue;
            }
            let mut j = i + 1;
            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'_') {
                j += 1;
            }
            if j > i + 1 && (b[i + 1].is_ascii_alphabetic() || b[i + 1] == b'_') && matches!(b.get(j), Some(b'}') | Some(b':')) {
                out.push(lit[i + 1..j].to_string());
            }
            i = j.max(i + 1);
        } else {
            i += 1;
        }
    }
    out
}
