//! The engine: one forward fixpoint over a function's control-flow graph with the interval, memory and taint domains
//! side by side, then one more pass over the final states that reports. Every report is a may-finding: the engine
//! has no path conditions beyond branch narrowing, no aliasing beyond plain copies and no heap shape.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::time::Instant;

use super::dom::*;
use super::facts::{self, NKIND};
use super::ir::*;

pub const MAYBE: u8 = 1;
pub const LIKELY: u8 = 2;
pub const CERTAIN: u8 = 3;

#[derive(Clone, Debug)]
pub struct Hit {
    pub rule: &'static str,
    pub line: u32,
    pub text: String,
    pub note: String,
    pub conf: u8,
    pub trace: String,
}

/// What callers need to know about a function without reading its body
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub ret_alloc: bool,
    pub ret_null: bool,
    /// parameters (bit i) the function may free
    pub frees: u64,
    /// parameters that may be stored, returned or passed on: the callee may keep them
    pub esc: u64,
    /// bit i: the result carries taint of parameter i; T_DATA: the result is data from outside
    pub ret_taint: u64,
    /// per sink kind, the parameters that reach it
    pub sinks: [u64; NKIND],
    pub noreturn: bool,
    pub ret_range: Option<(Ty, Iv)>,
    /// the type of the `impl` block the function sits in, empty for a free function
    pub qual: String,
    /// the result is a tuple: a taint on it may belong to one element only
    pub tuple: bool,
}

#[derive(Default)]
pub struct Sums {
    pub by_name: HashMap<String, Vec<(String, Summary)>>,
    /// (caller file, line) -> callee file, from the index call edges
    pub edges: HashMap<(String, u32), String>,
}

impl Sums {
    /// `strict` (outside C): names such as `open`, `new` or `join` exist in the standard library and in this project.
    /// A call `Type::name` takes a summary of an `impl Type`, a method call takes one only where the project's call
    /// graph says it goes, a plain call takes a free function of the same file or the one the call graph names.
    pub fn get(&self, name: &str, file: &str, line: u32, strict: bool, method: bool) -> Option<&Summary> {
        let (last, two) = facts::segs(name);
        let v = self.by_name.get(last)?;
        if !strict {
            if v.len() == 1 {
                return Some(&v[0].1);
            }
            if let Some((_, s)) = v.iter().find(|(f, _)| f == file) {
                return Some(s);
            }
            let want = self.edges.get(&(file.to_string(), line))?;
            return v.iter().find(|(f, _)| f == want).map(|(_, s)| s);
        }
        let want = self.edges.get(&(file.to_string(), line));
        let qual = if two != last { two.split("::").next().unwrap_or("") } else { "" };
        let ok = |s: &Summary| if !qual.is_empty() && qual != "Self" && qual != "self" { s.qual == qual } else if method { !s.qual.is_empty() } else { s.qual.is_empty() || qual == "Self" };
        let pick = v.iter().filter(|(_, s)| ok(s));
        let cands: Vec<&(String, Summary)> = pick.collect();
        if !method {
            if let Some((_, s)) = cands.iter().find(|(f, _)| f == file) {
                return Some(s);
            }
        }
        if let Some(w) = want {
            if let Some((_, s)) = cands.iter().find(|(f, _)| f == w) {
                return Some(s);
            }
        }
        if !qual.is_empty() && cands.len() == 1 && qual != "Self" {
            return Some(&cands[0].1);
        }
        None
    }
}

pub struct Budget {
    pub deadline: Instant,
    pub cells: usize,
}

pub struct Eng<'a> {
    cfg: &'a Cfg,
    src: &'a str,
    file: &'a str,
    sums: &'a Sums,
    report: bool,
    pub hits: Vec<Hit>,
    pub sum: Summary,
    tops: Vec<Iv>,
    site_line: Vec<u32>,
    site_name: Vec<String>,
    resettable: Vec<V>,
    is_main: bool,
    ptr_params: Vec<V>,
    /// parameters that can hold text (all but the numbers and flags of a Rust signature)
    text_params: u64,
    /// every loop of the function is counted: values built from constants alone are exact enough to report
    det_ok: bool,
    /// evaluations spent on splitting a variable that occurs twice in one expression
    splits: usize,
}

fn quote(src: &str, at: At) -> String {
    let (s, e) = (at.s as usize, at.e as usize);
    let t = src.get(s..e.min(src.len())).unwrap_or("");
    let one: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > 60 { format!("{}...", one.chars().take(57).collect::<String>()) } else { one }
}

/// the value is known to lie in at most half of its type's range, or is a constant
fn constrained(v: &Val) -> bool {
    if v.iv.is_const() {
        return true;
    }
    // the interval type clamps at +-BIG: a bound at the clamp means no bound is known
    if v.iv.hi >= BIG / 2 || v.iv.lo <= -(BIG / 2) {
        return false;
    }
    let full: i128 = match v.ty.range() {
        Some((l, h)) => h - l + 1,
        None => 1i128 << 64,
    };
    (v.iv.hi - v.iv.lo + 1).saturating_mul(2) < full
}

fn sure(v: &Val) -> bool {
    constrained(v) || v.taint & T_EXT != 0 || v.det
}

fn num(iv: Iv, ty: Ty) -> Val {
    Val::new(iv, ty, OTHER)
}

fn is_c(f: Fam) -> bool {
    f == Fam::C
}

impl<'a> Eng<'a> {
    fn new(cfg: &'a Cfg, src: &'a str, file: &'a str, sums: &'a Sums) -> Eng<'a> {
        let tops = cfg.vars.iter().map(|v| if v.ty.k == K::Int { Iv::of(v.ty) } else { Iv::TOP }).collect();
        let mut site_line = vec![0; cfg.nsites.max(1)];
        let mut site_name = vec![String::new(); cfg.nsites.max(1)];
        for b in &cfg.blks {
            for i in &b.ins {
                if let I::Call(c) = i {
                    if let Some(l) = site_line.get_mut(c.site as usize) {
                        *l = c.at.line;
                        site_name[c.site as usize] = c.name.clone();
                    }
                }
            }
        }
        let resettable = cfg.vars.iter().enumerate().filter(|(_, v)| v.global || v.base.is_some()).map(|(i, _)| i).collect();
        Eng { cfg, src, file, sums, report: false, hits: Vec::new(), sum: Summary::default(), tops, site_line, site_name, resettable, is_main: cfg.name == "main", ptr_params: cfg.vars.iter().enumerate().filter(|(_, v)| v.param.is_some() && v.ty.k == K::Ptr).map(|(i, _)| i).collect(), splits: 0, det_ok: false, text_params: cfg.vars.iter().filter(|v| !v.plain).filter_map(|v| v.param).fold(0u64, |m, p| m | 1u64 << p.min(47)) }
    }

    fn init(&self) -> St {
        let v = self
            .cfg
            .vars
            .iter()
            .enumerate()
            .map(|(i, vi)| {
                let mut x = Val::new(self.tops[i], vi.ty, OTHER);
                x.def = vi.line;
                if let Some(p) = vi.param {
                    x.taint = 1u64 << (p.min(47) as u32);
                    x.tl = vi.line;
                    if vi.ext || (self.is_main && matches!(vi.name.as_str(), "argv" | "envp" | "args")) {
                        x.taint |= T_DATA;
                    }
                }
                x
            })
            .collect();
        let n = self.cfg.nsites.max(1) + self.ptr_params.len();
        let mut st = St { v, tok: vec![0; n], tfl: vec![0; n], le: Vec::new(), nn: Vec::new() };
        // a pointer parameter gets a token of its own, so that `free(p); p->x` inside the function is seen
        for (k, &pv) in self.ptr_params.iter().enumerate() {
            let x = &mut st.v[pv];
            x.tok = (self.cfg.nsites.max(1) + k + 1) as u16;
            x.mem = OTHER | HEAP;
        }
        st
    }

    fn hit(&mut self, rule: &'static str, at: At, conf: u8, note: String, trace: String) {
        if !self.report {
            return;
        }
        let text = quote(self.src, at);
        if self.hits.iter().any(|h| h.rule == rule && h.line == at.line && h.text == text) {
            return;
        }
        self.hits.push(Hit { rule, line: at.line, text, note, conf, trace });
    }

    // ---- traces ----

    fn vars_in(e: &Ex, out: &mut Vec<V>) {
        match e {
            Ex::Var(v) => {
                if !out.contains(v) {
                    out.push(*v)
                }
            }
            Ex::Bin(_, a, b, _) | Ex::Index(a, b, _) => {
                Self::vars_in(a, out);
                Self::vars_in(b, out);
            }
            Ex::Neg(a) | Ex::Not(a) | Ex::Cast(_, a, _) | Ex::Deref(a, _) | Ex::Addr(a) => Self::vars_in(a, out),
            Ex::Field(a, _, pv, _) => {
                if let Some(p) = pv {
                    if !out.contains(p) {
                        out.push(*p)
                    }
                } else {
                    Self::vars_in(a, out)
                }
            }
            _ => {}
        }
    }

    /// `12: n in [0,4294967295]  14: guard`, one entry per variable the expression reads
    fn trace(&self, st: &St, es: &[&Ex], last: &str) -> String {
        let mut vs = Vec::new();
        for e in es {
            Self::vars_in(e, &mut vs);
        }
        let mut parts: Vec<String> = Vec::new();
        for v in vs.into_iter().take(4) {
            let (Some(vi), Some(x)) = (self.cfg.vars.get(v), st.v.get(v)) else { continue };
            if vi.temp {
                continue;
            }
            if vi.ty.k != K::Int && !(x.mem & NUL != 0 && x.mem != NUL) {
                continue;
            }
            let mut s = if x.def > 0 { format!("{}: {} in {}", x.def, vi.name, x.iv.show()) } else { format!("{} in {}", vi.name, x.iv.show()) };
            if x.guard > 0 {
                s += &format!(" (narrowed by the branch at {})", x.guard);
            }
            if x.taint & T_EXT != 0 && x.tl > 0 {
                s += &format!(" (from outside, line {})", x.tl);
            }
            if x.mem & NUL != 0 && x.mem != NUL && x.def > 0 && vi.ty.k == K::Ptr {
                s += " (may be NULL)";
            }
            parts.push(s);
        }
        parts.push(last.to_string());
        parts.join("  ")
    }

    // ---- expressions ----

    fn unify(&self, a: Ty, b: Ty) -> Ty {
        if a.k != K::Int || b.k != K::Int {
            return Ty::UNK;
        }
        if is_c(self.cfg.fam) {
            if a.lit || b.lit || a.bits == 0 || b.bits == 0 {
                return if a.bits == 0 { b } else { a };
            }
            let p = |t: Ty| if t.bits < 32 { Ty::int(32, true) } else { t };
            let (a, b) = (p(a), p(b));
            return if a.bits == b.bits { Ty::int(a.bits, a.signed && b.signed) } else if a.bits > b.bits { a } else { b };
        }
        if a.lit && !b.lit {
            b
        } else if a.lit && b.lit {
            Ty::LIT
        } else {
            a
        }
    }

    fn eval(&mut self, st: &mut St, e: &Ex) -> Val {
        match e {
            Ex::Num(n, ty) => {
                let mut r = num(Iv::c(*n), *ty);
                r.det = self.det_ok;
                r
            }
            Ex::Str(n) => {
                let mut v = Val::new(Iv::TOP, Ty::ptr_to(Ty::int(8, true)), STATIC);
                v.size = *n as i64 + 1;
                v
            }
            Ex::Null => Val::new(Iv::c(0), Ty::ptr_to(Ty::UNK), NUL),
            Ex::Unk => Val::new(Iv::TOP, Ty::UNK, OTHER),
            Ex::Var(v) => self.read(st, *v, None),
            Ex::Neg(a) => {
                let x = self.eval(st, a);
                let ty = if x.ty.lit { x.ty } else { self.unify(x.ty, x.ty) };
                let mut r = num(x.iv.neg(), ty);
                r.taint = x.taint;
                r.tl = x.tl;
                if let Some((l, h)) = ty.range() {
                    r.iv = if r.iv.within(Iv { lo: l, hi: h }) { r.iv } else { Iv::of(ty) };
                }
                r
            }
            Ex::Not(a) => {
                let x = self.eval(st, a);
                let mut r = num(Iv { lo: 0, hi: 1 }, Ty::int(32, true));
                r.taint = x.taint;
                r
            }
            Ex::Bin(op, a, b, at) => {
                let x = self.eval(st, a);
                let y = self.eval(st, b);
                self.binary(st, *op, x, y, *at, a, b)
            }
            Ex::Cast(to, a, at) => {
                let x = self.eval(st, a);
                self.cast(st, x, *to, *at, true, a)
            }
            Ex::Index(b, i, at) => {
                let base = self.eval(st, b);
                let idx = self.eval(st, i);
                self.deref_check(st, &base, *at, b);
                self.index_check(st, &base, &idx, *at, false, b, i);
                let el = base.ty.elem();
                let mut r = Val::new(if el.k == K::Int { Iv::of(el) } else { Iv::TOP }, if base.ty.k == K::Ptr && base.ty.bits == 0 && base.ty.esz == 8 { Ty::ptr_to(Ty::UNK) } else { el }, OTHER);
                r.taint = base.taint;
                r.tl = base.tl;
                r
            }
            Ex::Deref(a, at) => {
                let p = self.eval(st, a);
                self.deref_check(st, &p, *at, a);
                let el = p.ty.elem();
                let mut r = Val::new(if el.k == K::Int { Iv::of(el) } else { Iv::TOP }, el, OTHER);
                r.taint = p.taint;
                r.tl = p.tl;
                r
            }
            Ex::Field(b, arrow, pv, at) => {
                let base = self.eval(st, b);
                if *arrow {
                    self.deref_check(st, &base, *at, b);
                }
                match pv {
                    Some(p) => {
                        let mut r = st.v.get(*p).cloned().unwrap_or_else(|| num(Iv::TOP, Ty::UNK));
                        // the length of a value in memory is bounded by that memory, whoever chose its content
                        if !self.cfg.vars[*p].name.ends_with(".len") {
                            r.taint |= base.taint & T_EXT;
                        }
                        if r.tl == 0 {
                            r.tl = base.tl;
                        }
                        r.mem &= !UNINIT;
                        r
                    }
                    None => {
                        let mut r = num(Iv::TOP, Ty::UNK);
                        r.taint = base.taint;
                        r
                    }
                }
            }
            Ex::Addr(a) => self.addr_of(st, a),
        }
    }

    fn addr_of(&mut self, st: &mut St, a: &Ex) -> Val {
        match a {
            Ex::Var(v) => {
                let vi = &self.cfg.vars[*v];
                let g = vi.global;
                let (arr, ty) = (vi.arr, vi.ty);
                let cur = st.v[*v].clone();
                st.v[*v].mem &= !UNINIT;
                if st.v[*v].mem == 0 {
                    st.v[*v].mem = OTHER;
                }
                let mut r = Val::new(Iv::TOP, Ty::ptr_to(ty), if g { OTHER } else { STACK });
                r.size = if arr >= 0 { arr } else { ty.range().map(|_| ty.bits as i64 / 8).unwrap_or(-1) };
                r.taint = cur.taint;
                r.tl = cur.tl;
                r
            }
            Ex::Field(b, _, pv, _) => {
                let base = self.eval(st, b);
                if let Some(p) = pv {
                    st.v[*p].mem &= !UNINIT;
                }
                let mut r = Val::new(Iv::TOP, Ty::ptr_to(Ty::UNK), base.mem & (STACK | OTHER | HEAP));
                r.taint = base.taint;
                r.tok = base.tok;
                r
            }
            Ex::Index(b, i, _) => {
                let base = self.eval(st, b);
                let idx = self.eval(st, i);
                let mut r = base.clone();
                r.size = if base.size >= 0 && idx.iv.is_const() && base.ty.esz > 0 { (base.size - idx.iv.lo as i64 * base.ty.esz as i64).max(-1) } else { -1 };
                r.taint |= idx.taint;
                r
            }
            other => {
                let x = self.eval(st, other);
                let mut r = Val::new(Iv::TOP, Ty::ptr_to(x.ty), OTHER);
                r.taint = x.taint;
                r
            }
        }
    }

    /// a variable read: an uninitialised local is reported here
    fn read(&mut self, st: &mut St, v: V, at: Option<At>) -> Val {
        let x = st.v[v].clone();
        let vi = &self.cfg.vars[v];
        let mut r = x.clone();
        if vi.arr != -1 {
            r.mem = if vi.global { STATIC } else { STACK };
            r.size = vi.arr.max(-1);
            r.ty = vi.ty;
        }
        if x.mem & UNINIT != 0 && !vi.temp && vi.arr == -1 {
            let line = at.map(|a| a.line).unwrap_or(x.def);
            let conf = if x.mem == UNINIT { CERTAIN } else { LIKELY };
            let tr = format!("{}: {} declared without a value{}", vi.line, vi.name, if conf == LIKELY { "; some path assigns it, another does not" } else { "" });
            let atx = at.unwrap_or(At { line, s: 0, e: 0 });
            if self.report {
                let text = vi.name.clone();
                if !self.hits.iter().any(|h| h.rule == "mem-uninit" && h.line == atx.line && h.text == text) {
                    self.hits.push(Hit { rule: "mem-uninit", line: atx.line, text, note: "read before any assignment".into(), conf, trace: tr });
                }
            }
            r.mem &= !UNINIT;
            if r.mem == 0 {
                r.mem = OTHER;
            }
        }
        r
    }

    fn deref_check(&mut self, st: &mut St, p: &Val, at: At, ex: &Ex) {
        if !self.report {
            return;
        }
        if p.ty.k == K::Int && p.ty.bits > 0 && p.mem == OTHER {
            return;
        }
        if p.mem & NUL != 0 {
            let conf = if p.mem & !NUL == 0 { CERTAIN } else { LIKELY };
            let tr = self.trace(st, &[ex], &format!("{}: {} dereferenced without a check", at.line, quote(self.src, at)));
            self.hit("mem-null-deref", at, conf, "pointer may be NULL here".into(), tr);
        }
        if p.mem & HEAP != 0 && p.tok != 0 && p.tok != TOK_MANY {
            let t = (p.tok - 1) as usize;
            if st.tok.get(t).copied().unwrap_or(0) & FREED != 0 {
                let only = st.tok[t] & !(FREED) == 0 && p.mem & !(HEAP) == 0;
                let tr = format!("{}: allocated  {}: freed  {}: used", self.site_line.get(t).copied().unwrap_or(0), st.tfl.get(t).copied().unwrap_or(0), at.line);
                self.hit("mem-uaf", at, if only { CERTAIN } else { LIKELY }, "memory used after it was freed".into(), tr);
            }
        }
    }

    fn index_check(&mut self, st: &mut St, base: &Val, idx: &Val, at: At, write: bool, bex: &Ex, iex: &Ex) {
        if !self.report {
            return;
        }
        if idx.wrap > 0 {
            let tr = self.trace(st, &[iex], &format!("{}: wrapped at line {}, used as index", at.line, idx.wrap));
            self.hit("int-size-wrap", at, idx.wconf.max(MAYBE), "value that may have wrapped is used as an index".into(), tr);
        }
        let esz = if base.ty.esz > 0 { base.ty.esz as i64 } else { 1 };
        // a Rust index is a usize: a negative interval comes from a lost type, not from the program
        let mut idx = idx.clone();
        if matches!(self.cfg.fam, Fam::Rust) && idx.iv.lo < 0 {
            idx.iv = Iv::new(0, idx.iv.hi.max(0));
        }
        let idx = &idx;
        if base.size >= 0 {
            let n = (base.size / esz) as i128;
            if idx.iv.hi >= n || idx.iv.lo < 0 {
                let all_out = idx.iv.lo >= n || idx.iv.hi < 0;
                let conf = if all_out { CERTAIN } else if sure(idx) { LIKELY } else { MAYBE };
                let last = format!("{}: {} index in {} outside [0,{}]", at.line, quote(self.src, at), idx.iv.show(), n - 1);
                let tr = self.trace(st, &[bex, iex], &last);
                self.hit("idx-oob", at, conf, format!("{} of a buffer with {} elements", if write { "write" } else { "read" }, n), tr);
            }
        } else if idx.taint & T_EXT != 0 && !constrained(idx) && !matches!(self.cfg.fam, Fam::Rust | Fam::Go) {
            let tr = self.trace(st, &[iex], &format!("{}: {} index comes from outside and has no bound check", at.line, quote(self.src, at)));
            self.hit("idx-unchecked", at, LIKELY, "index from outside used without a bound check".into(), tr);
        }
    }

    fn binary(&mut self, st: &mut St, op: Op, x: Val, y: Val, at: At, ea: &Ex, eb: &Ex) -> Val {
        if x.ty.k == K::Ptr || y.ty.k == K::Ptr {
            if matches!(op, Op::Add | Op::Sub) && !(x.ty.k == K::Ptr && y.ty.k == K::Ptr) {
                let (p, i) = if x.ty.k == K::Ptr { (&x, &y) } else { (&y, &x) };
                let mut r = p.clone();
                r.def = 0;
                r.taint |= i.taint;
                if p.size >= 0 && i.iv.is_const() && p.ty.esz > 0 {
                    let off = i.iv.lo as i64 * p.ty.esz as i64 * if op == Op::Sub { -1 } else { 1 };
                    r.size = if p.size - off >= 0 { p.size - off } else { -1 };
                } else {
                    r.size = -1;
                }
                return r;
            }
            let mut r = num(if op.cmp() { Iv { lo: 0, hi: 1 } } else { Iv::TOP }, if op.cmp() { Ty::int(32, true) } else { Ty::int(64, true) });
            r.taint = x.taint | y.taint;
            return r;
        }
        let taint = x.taint | y.taint;
        let tl = if x.taint & T_EXT != 0 { x.tl } else { y.tl };
        if op.cmp() {
            let mut r = num(Iv { lo: 0, hi: 1 }, Ty::int(32, true));
            r.taint = taint & T_EXT;
            return r;
        }
        let ty = if matches!(op, Op::Shl | Op::Shr) {
            let l = self.unify(x.ty, x.ty);
            if l.lit && !y.ty.lit { y.ty } else { l }
        } else {
            self.unify(x.ty, y.ty)
        };
        let known = ty.k == K::Int && ty.bits > 0 && !ty.lit;
        let rng = ty.range().map(|(l, h)| Iv { lo: l, hi: h });
        let mut exact = match op {
            Op::Add => x.iv.add(y.iv),
            Op::Sub => x.iv.sub(y.iv),
            Op::Mul => x.iv.mul(y.iv),
            Op::Div => x.iv.div(y.iv),
            Op::Rem => x.iv.rem(y.iv),
            Op::Shl => x.iv.shl(y.iv),
            Op::Shr => x.iv.shr(y.iv),
            Op::And => x.iv.and(y.iv),
            Op::Or | Op::Xor => x.iv.orx(y.iv),
            _ => Iv::TOP,
        };
        // `a - b` after a guard that told b <= a cannot go below 0
        if op == Op::Sub && !exact.empty() {
            if let (Some(a), Some(b)) = (self.lv_var(ea), self.lv_var(eb)) {
                if st.le.contains(&(b, a)) {
                    exact.lo = exact.lo.max(0);
                }
            }
        }
        let mut r = num(exact, ty);
        r.taint = taint;
        r.tl = tl;
        r.det = x.det && y.det && !matches!(op, Op::Div | Op::Rem | Op::Shl | Op::Shr | Op::And | Op::Or | Op::Xor);
        r.wrap = x.wrap.max(y.wrap);
        r.wconf = x.wconf.max(y.wconf);
        if matches!(op, Op::Div | Op::Rem) && ty.k != K::Unk && y.iv.has(0) && !y.nz && !(y.ty.k == K::Unk) {
            let conf = if y.iv.is_const() { CERTAIN } else if sure(&y) || y.guard > 0 { LIKELY } else { MAYBE };
            let last = format!("{}: {} divisor in {}", at.line, quote(self.src, at), y.iv.show());
            let tr = self.trace(st, &[eb], &last);
            self.hit("div-zero", at, conf, format!("divisor can be 0 ({})", y.iv.show()), tr);
        }
        if matches!(op, Op::Shl | Op::Shr) && known {
            let width = if is_c(self.cfg.fam) { ty.bits.max(32) as i128 } else { ty.bits as i128 };
            if y.iv.hi >= width || y.iv.lo < 0 {
                let all = y.iv.lo >= width || y.iv.hi < 0;
                let conf = if all { CERTAIN } else if sure(&y) { LIKELY } else { MAYBE };
                let last = format!("{}: {} shift count in {} for a {}-bit value", at.line, quote(self.src, at), y.iv.show(), width);
                let tr = self.trace(st, &[eb], &last);
                self.hit("int-shift", at, conf, "shift count can be negative or at least the width".into(), tr);
            }
        }
        if let (true, Some(rg)) = (known && matches!(op, Op::Add | Op::Sub | Op::Mul | Op::Shl), rng) {
            let skip_unsigned_shl = op == Op::Shl && !ty.signed;
            if !exact.within(rg) && !skip_unsigned_shl && !exact.empty() {
                let pair = Ex::Bin(op, Box::new(ea.clone()), Box::new(eb.clone()), at);
                if let Some(iv) = self.split_eval(st, &pair) {
                    if iv.within(rg) {
                        r.iv = iv;
                        return r;
                    }
                }
                let all_out = exact.lo > rg.hi || exact.hi < rg.lo;
                // an unsigned subtraction of a number from outside underflows whatever the left side is
                let all_sure = ((sure(&x) || ty.lit) && (sure(&y) || ty.lit)) || (op == Op::Sub && !ty.signed && y.taint & T_EXT != 0);
                let conf = if all_out { CERTAIN } else if all_sure { LIKELY } else { MAYBE };
                let (below, above) = (exact.lo < rg.lo, exact.hi > rg.hi);
                // a subtraction that can leave the range on both sides is reported as the underflow it usually is
                let under = if op == Op::Sub { below } else { below && !above };
                let rule = if under { "int-underflow" } else { "int-overflow" };
                let limit = match (below, above) {
                    (true, true) => format!("outside {}", Iv { lo: rg.lo, hi: rg.hi }.show()),
                    (true, false) => format!("< {} min", ty.name()),
                    _ => format!("> {} max", ty.name()),
                };
                let last = format!("{}: {} in {} {}", at.line, quote(self.src, at), exact.show(), limit);
                let tr = self.trace(st, &[ea, eb], &last);
                let note = match (self.cfg.fam, ty.signed) {
                    (Fam::Rust, _) => "wraps in a release build and panics in a debug build".to_string(),
                    (_, true) => "signed overflow is undefined behaviour".to_string(),
                    _ => "unsigned arithmetic wraps around".to_string(),
                };
                self.hit(rule, at, conf, note, tr);
                r.wrap = at.line;
                r.wconf = conf;
                let m = exact.meet(rg);
                r.iv = if m.empty() { rg } else { m };
            }
        } else if let Some(rg) = rng {
            if !r.iv.within(rg) {
                r.iv = r.iv.meet(rg);
                if r.iv.empty() {
                    r.iv = rg;
                }
            }
        }
        r
    }

    fn occurrences(e: &Ex, out: &mut Vec<V>) {
        match e {
            Ex::Var(v) => out.push(*v),
            Ex::Bin(_, a, b, _) | Ex::Index(a, b, _) => {
                Self::occurrences(a, out);
                Self::occurrences(b, out);
            }
            Ex::Neg(a) | Ex::Not(a) | Ex::Cast(_, a, _) | Ex::Deref(a, _) | Ex::Addr(a) => Self::occurrences(a, out),
            Ex::Field(a, _, pv, _) => {
                if let Some(p) = pv {
                    out.push(*p);
                }
                Self::occurrences(a, out);
            }
            _ => {}
        }
    }

    /// The interval of `ex` when each variable that occurs twice in it is tried one value at a time. `c*a + p*(255-a)`
    /// with `a` in 0..255 is at most 255*255, not 2*255*255: an interval treats the two `a` as unrelated. Sound for any
    /// expression, because every value of the variable is covered; gives up on wide variables.
    fn split_eval(&mut self, st: &St, ex: &Ex) -> Option<Iv> {
        let mut occ = Vec::new();
        Self::occurrences(ex, &mut occ);
        let mut twice: Vec<V> = occ.iter().copied().filter(|v| occ.iter().filter(|w| *w == v).count() >= 2).collect();
        twice.sort_unstable();
        twice.dedup();
        let mut result: Option<Iv> = None;
        let old = std::mem::replace(&mut self.report, false);
        for v in twice.into_iter().take(3) {
            let x = &st.v[v];
            let wide = x.iv.hi - x.iv.lo;
            if x.ty.k != K::Int || x.iv.empty() || wide < 1 || wide > 300 || self.splits + wide as usize > 6000 {
                continue;
            }
            self.splits += wide as usize + 1;
            let mut acc = Iv::BOT;
            for c in x.iv.lo..=x.iv.hi {
                let mut s2 = st.clone();
                s2.v[v].iv = Iv::c(c);
                let r = self.eval(&mut s2, ex);
                acc = acc.join(r.iv);
            }
            result = Some(match result {
                Some(p) => p.meet(acc),
                None => acc,
            });
        }
        self.report = old;
        result.filter(|r| !r.empty())
    }

    /// conversion to `to`; reports a value that does not fit. `explicit` is a cast in the source.
    fn cast(&mut self, st: &mut St, x: Val, to: Ty, at: At, explicit: bool, ex: &Ex) -> Val {
        if to.k == K::Ptr {
            let mut r = x.clone();
            r.ty = to;
            if x.ty.k == K::Int {
                r.mem = if x.iv == Iv::c(0) { NUL } else { OTHER };
                r.size = -1;
                r.tok = 0;
            }
            return r;
        }
        if to.k != K::Int || to.bits == 0 {
            let mut r = x;
            r.ty = to;
            return r;
        }
        if x.ty.k == K::Ptr {
            let mut r = num(Iv::of(to), to);
            r.taint = x.taint;
            return r;
        }
        let mut r = x.clone();
        r.ty = to;
        let rg = Iv::of(to);
        if x.ty.k != K::Int || x.ty.lit || x.ty.bits == 0 {
            // source type unknown or an untyped literal: only the interval can tell
            if !x.iv.within(rg) && x.ty.k == K::Int && x.ty.bits == 0 && !x.iv.is_const() {
                r.iv = rg;
            } else if !x.iv.within(rg) {
                if x.iv.is_const() && self.report && explicit {
                    let tr = self.trace(st, &[ex], &format!("{}: {} = {} does not fit {}", at.line, quote(self.src, at), x.iv.lo, to.name()));
                    self.hit("int-trunc", at, CERTAIN, format!("constant {} does not fit {}", x.iv.lo, to.name()), tr);
                }
                r.iv = rg;
            }
            return r;
        }
        if x.iv.within(rg) {
            return r;
        }
        if let Some(iv) = self.split_eval(st, ex) {
            if iv.within(rg) {
                r.iv = iv;
                return r;
            }
        }
        let all_out = x.iv.disjoint(rg);
        // a range that is the clamp left by an arithmetic step that only may have wrapped says nothing about the cast
        let clamped = x.wrap != 0 && x.wconf < LIKELY;
        let conf = if all_out { CERTAIN } else if sure(&x) && !clamped { LIKELY } else { MAYBE };
        let narrowing = to.bits < x.ty.bits;
        let (rule, why) = if narrowing { ("int-trunc", "narrowing") } else { ("int-sign", "sign change") };
        let last = format!("{}: {} from {} {} to {}: {} does not fit {}", at.line, quote(self.src, at), x.ty.name(), why, to.name(), x.iv.show(), Iv::of(to).show());
        let tr = self.trace(st, &[ex], &last);
        let note = format!("{} {} to {}{}", if explicit { "cast" } else { "implicit conversion" }, x.ty.name(), to.name(), if narrowing { " drops high bits" } else { " changes the value of negative or large numbers" });
        self.hit(rule, at, conf, note, tr);
        r.iv = rg;
        r
    }

    // ---- narrowing on branches ----

    fn lv_var(&self, e: &Ex) -> Option<V> {
        match e {
            Ex::Var(v) => Some(*v),
            Ex::Field(_, _, Some(p), _) => Some(*p),
            Ex::Cast(to, a, _) => {
                let v = self.lv_var(a)?;
                let from = self.cfg.vars.get(v)?.ty;
                if to.k == K::Int && from.k == K::Int && (to.bits >= from.bits && (to.signed == from.signed || to.bits > from.bits)) { Some(v) } else { None }
            }
            Ex::Addr(a) => self.lv_var(a),
            _ => None,
        }
    }

    fn narrow(&self, st: &mut St, v: V, op: Op, o: Iv, line: u32) -> bool {
        let x = &mut st.v[v];
        let before = x.iv;
        match op {
            Op::Lt => x.iv.hi = x.iv.hi.min(o.hi - 1),
            Op::Le => x.iv.hi = x.iv.hi.min(o.hi),
            Op::Gt => x.iv.lo = x.iv.lo.max(o.lo + 1),
            Op::Ge => x.iv.lo = x.iv.lo.max(o.lo),
            Op::Eq => x.iv = x.iv.meet(o),
            Op::Ne => {
                if o.is_const() {
                    if o.lo == 0 {
                        x.nz = true;
                    }
                    if x.iv.lo == o.lo {
                        x.iv.lo += 1
                    } else if x.iv.hi == o.lo {
                        x.iv.hi -= 1
                    }
                }
            }
            _ => {}
        }
        if x.iv != before {
            x.guard = line;
            x.def = if x.def == 0 { 0 } else { x.def };
        }
        !x.iv.empty()
    }

    /// narrow the state along an edge taken when `c` evaluates to `pol`; false when no run can take that edge
    fn refine(&mut self, st: &mut St, c: &Ex, pol: bool) -> bool {
        let ok = self.refine_in(st, c, pol);
        if ok {
            for (t, q) in st.nn.clone() {
                // t is not 0 itself, or equal to a variable that is not 0
                let nonzero = !st.v[t].iv.has(0) || st.le.iter().any(|&(x, u)| x == t && st.le.contains(&(u, t)) && !st.v[u].iv.has(0));
                if nonzero && st.v[q].mem & NUL != 0 {
                    st.v[q].mem &= !NUL;
                    if st.v[q].mem == 0 {
                        st.v[q].mem = OTHER;
                    }
                }
            }
        }
        ok
    }

    fn refine_in(&mut self, st: &mut St, c: &Ex, pol: bool) -> bool {
        match c {
            Ex::Not(a) => self.refine(st, a, !pol),
            Ex::Num(n, _) => (*n != 0) == pol,
            Ex::Bin(op, a, b, at) if op.cmp() => {
                let op = if pol { *op } else { op.negate() };
                let old = std::mem::replace(&mut self.report, false);
                let va = self.eval(st, a);
                let vb = self.eval(st, b);
                self.report = old;
                if va.ty.k == K::Ptr || vb.ty.k == K::Ptr || matches!(**a, Ex::Null) || matches!(**b, Ex::Null) {
                    let (pv, other) = if va.ty.k == K::Ptr && !matches!(**a, Ex::Null) { (self.lv_var(a), &vb) } else { (self.lv_var(b), &va) };
                    let null_cmp = other.mem == NUL || (other.iv == Iv::c(0) && other.ty.k == K::Int);
                    if let (Some(v), true) = (pv, null_cmp) {
                        return match op {
                            Op::Eq => self.null_branch(st, v),
                            Op::Ne => self.nonnull_branch(st, v),
                            _ => true,
                        };
                    }
                    return true;
                }
                let line = at.line;
                if let Some(v) = self.lv_var(a) {
                    if !self.narrow(st, v, op, vb.iv, line) {
                        return false;
                    }
                }
                if let Some(v) = self.lv_var(b) {
                    if !self.narrow(st, v, op.swap(), va.iv, line) {
                        return false;
                    }
                }
                if let (Some(x), Some(y)) = (self.lv_var(a), self.lv_var(b)) {
                    if x != y {
                        let mut add = |lo: usize, hi: usize| {
                            if !st.le.contains(&(lo, hi)) && st.le.len() < 16 {
                                st.le.push((lo, hi));
                            }
                        };
                        match op {
                            Op::Lt | Op::Le => add(x, y),
                            Op::Gt | Op::Ge => add(y, x),
                            Op::Eq => {
                                add(x, y);
                                add(y, x);
                            }
                            _ => {}
                        }
                    }
                }
                if va.iv.is_const() && vb.iv.is_const() {
                    let (l, r) = (va.iv.lo, vb.iv.lo);
                    return match op {
                        Op::Lt => l < r,
                        Op::Le => l <= r,
                        Op::Gt => l > r,
                        Op::Ge => l >= r,
                        Op::Eq => l == r,
                        _ => l != r,
                    };
                }
                true
            }
            other => {
                let Some(v) = self.lv_var(other) else { return true };
                let vi_ptr = self.cfg.vars[v].ty.k == K::Ptr || st.v[v].ty.k == K::Ptr;
                if vi_ptr {
                    if pol { self.nonnull_branch(st, v) } else { self.null_branch(st, v) }
                } else {
                    self.narrow(st, v, if pol { Op::Ne } else { Op::Eq }, Iv::c(0), 0)
                }
            }
        }
    }

    fn nonnull_branch(&self, st: &mut St, v: V) -> bool {
        let x = &mut st.v[v];
        if x.mem == NUL {
            return false;
        }
        x.mem &= !NUL;
        if x.mem == 0 {
            x.mem = OTHER;
        }
        true
    }

    fn null_branch(&self, st: &mut St, v: V) -> bool {
        let tok = st.v[v].tok;
        let had_heap = st.v[v].mem & HEAP != 0;
        let only_heap = st.v[v].mem & !(HEAP | NUL) == 0;
        if st.v[v].mem & (NUL | OTHER) == 0 && !had_heap {
            return false;
        }
        if had_heap && tok != 0 && tok != TOK_MANY && only_heap {
            // the allocation failed on this path: nothing was allocated
            if let Some(t) = st.tok.get_mut((tok - 1) as usize) {
                *t = (*t & !LIVE) | GONE;
            }
        }
        let x = &mut st.v[v];
        x.mem = NUL;
        x.iv = Iv::c(0);
        true
    }

    // ---- instructions ----

    fn set_var(&mut self, st: &mut St, v: V, mut r: Val, at: At, ex: &Ex) {
        let vi = &self.cfg.vars[v];
        let dty = if vi.ty.k != K::Unk && !(vi.ty.k == K::Int && vi.ty.lit) { vi.ty } else { Ty::UNK };
        if dty.k == K::Int && dty.bits > 0 && r.ty.k == K::Int && r.ty != dty {
            r = self.cast(st, r, dty, at, false, ex);
        } else if dty.k == K::Ptr {
            if r.ty.k == K::Int {
                r.mem = if r.iv == Iv::c(0) { NUL } else { OTHER };
                r.size = -1;
                r.tok = 0;
            }
            if r.ty.k == K::Ptr && r.ty.bits == 0 && dty.bits > 0 {
                r.ty = dty;
            } else if r.ty.k != K::Ptr {
                r.ty = dty;
            }
            if dty.k == K::Ptr && r.ty.k == K::Ptr && r.ty.bits != dty.bits {
                r.ty = dty;
            }
        } else if dty.k != K::Unk {
            r.ty = dty;
        }
        if vi.arr != -1 {
            r.mem = if vi.global { STATIC } else { STACK };
            r.size = vi.arr.max(-1);
        }
        if r.mem == 0 {
            r.mem = OTHER;
        }
        r.mem &= !UNINIT;
        r.def = at.line;
        r.guard = 0;
        if r.ty.k == K::Int && r.ty.bits > 0 && !r.ty.lit {
            r.iv = r.iv.meet(Iv::of(r.ty));
            if r.iv.empty() {
                r.iv = Iv::of(r.ty);
            }
        }
        // the old value held a freed block that no other variable points to: nothing can use it any more, so the
        // freed state must not leak into a join with a path where this variable still holds a live block
        let old = st.v[v].tok;
        if old != 0 && old != TOK_MANY && old != r.tok {
            let t = (old - 1) as usize;
            if st.tok.get(t).is_some_and(|s| s & FREED != 0) && !st.v.iter().enumerate().any(|(i, x)| i != v && x.tok == old) {
                st.tok[t] = GONE;
            }
        }
        st.v[v] = r;
        st.le.retain(|p| p.0 != v && p.1 != v);
        let from: Vec<usize> = match ex {
            Ex::Var(s) if *s != v => st.nn.iter().filter(|p| p.0 == *s).map(|p| p.1).collect(),
            _ => Vec::new(),
        };
        st.nn.retain(|p| p.0 != v && p.1 != v);
        for q in from {
            if q != v {
                st.nn.push((v, q));
            }
        }
    }

    fn escape_val(&mut self, st: &mut St, r: &Val) {
        if r.tok != 0 && r.tok != TOK_MANY {
            if let Some(t) = st.tok.get_mut((r.tok - 1) as usize) {
                *t |= ESC;
            }
        }
        // a value that joined several blocks (match arms, if branches) may be any of them: every live one is handed on
        if r.tok == TOK_MANY && r.mem & HEAP != 0 {
            for t in st.tok.iter_mut() {
                if *t & LIVE != 0 {
                    *t |= ESC;
                }
            }
        }
        if r.ty.k == K::Ptr && self.report {
            self.sum.esc |= r.taint & T_PARAMS;
        }
    }

    /// is `e` a plain pointer value made of one variable
    fn exec(&mut self, st: &mut St, i: &I) -> bool {
        match i {
            I::Decl(v) => {
                let vi = &self.cfg.vars[*v];
                let mut x = Val::new(self.tops[*v], vi.ty, if vi.ty.k == K::Int || vi.ty.k == K::Ptr { UNINIT } else { OTHER });
                if vi.arr != -1 {
                    x.mem = if vi.global { STATIC } else { STACK };
                    x.size = vi.arr.max(-1);
                }
                if self.cfg.fam != Fam::C {
                    x.mem = OTHER;
                }
                x.def = vi.line;
                st.v[*v] = x;
                true
            }
            I::Set(lv, e, at) => {
                match lv {
                    Lv::Var(v) => {
                        let r = self.eval(st, e);
                        self.set_var(st, *v, r, *at, e);
                    }
                    Lv::Index(b, ix) => {
                        let base = self.eval(st, b);
                        let idx = self.eval(st, ix);
                        let r = self.eval(st, e);
                        self.deref_check(st, &base, *at, b);
                        self.index_check(st, &base, &idx, *at, true, b, ix);
                        self.escape_val(st, &r);
                        if let Some(v) = self.lv_var(b) {
                            st.v[v].taint |= r.taint;
                            if st.v[v].tl == 0 {
                                st.v[v].tl = r.tl;
                            }
                        }
                    }
                    Lv::Deref(p) => {
                        let base = self.eval(st, p);
                        let r = self.eval(st, e);
                        self.deref_check(st, &base, *at, p);
                        self.escape_val(st, &r);
                        if let Some(v) = self.lv_var(p) {
                            st.v[v].taint |= r.taint;
                        }
                    }
                    Lv::Field(b, arrow, pv) => {
                        let base = self.eval(st, b);
                        let r = self.eval(st, e);
                        if *arrow {
                            self.deref_check(st, &base, *at, b);
                        }
                        self.escape_val(st, &r);
                        if let Some(bv) = self.lv_var(b) {
                            st.v[bv].taint |= r.taint & T_EXT;
                        }
                        if let Some(p) = pv {
                            self.set_var(st, *p, r, *at, e);
                        }
                    }
                }
                true
            }
            I::Ret(e, at) => {
                let r = match e {
                    Some(x) => Some(self.eval(st, x)),
                    None => None,
                };
                if let (Some(r), Some(x)) = (&r, e) {
                    self.ret_effects(st, r, x, *at);
                }
                self.leak_check(st, *at);
                false
            }
            I::Exit => false,
            I::Call(c) => self.call(st, c),
        }
    }

    fn ret_effects(&mut self, st: &mut St, r: &Val, ex: &Ex, at: At) {
        if r.mem & STACK != 0 && r.ty.k == K::Ptr && self.report {
            let conf = if r.mem & !STACK == 0 { CERTAIN } else { LIKELY };
            let tr = self.trace(st, &[ex], &format!("{}: {} is returned but lives on this function's stack", at.line, quote(self.src, at)));
            self.hit("mem-stack-escape", at, conf, "address of a local variable is returned".into(), tr);
        }
        self.escape_val(st, r);
        if self.report {
            if r.mem & HEAP != 0 && (r.tok == TOK_MANY || (r.tok != 0 && (r.tok as usize) <= self.cfg.nsites.max(1))) {
                self.sum.ret_alloc = true;
                if r.mem & NUL != 0 {
                    self.sum.ret_null = true;
                }
            }
            self.sum.ret_taint |= r.taint & (T_PARAMS | T_EXT);
            self.sum.esc |= if r.ty.k == K::Ptr { r.taint & T_PARAMS } else { 0 };
            let rr = match self.sum.ret_range {
                None if r.ty.k == K::Int => Some((r.ty, r.iv)),
                Some((t, iv)) if r.ty.k == K::Int => Some((t, iv.join(r.iv))),
                _ => self.sum.ret_range,
            };
            self.sum.ret_range = rr;
        }
    }

    fn leak_check(&mut self, st: &mut St, at: At) {
        if !self.report {
            return;
        }
        for t in 0..self.cfg.nsites {
            let s = st.tok.get(t).copied().unwrap_or(0);
            if s & LIVE != 0 && s & (ESC | GONE) == 0 {
                let aline = self.site_line.get(t).copied().unwrap_or(0);
                let name = self.site_name.get(t).cloned().unwrap_or_default();
                let conf = if s & FREED == 0 { CERTAIN } else { LIKELY };
                let a = At { line: aline, s: 0, e: 0 };
                let text = format!("{}() at line {}", facts::segs(&name).0, aline);
                if self.hits.iter().any(|h| h.rule == "mem-leak" && h.line == aline && h.text == text) {
                    continue;
                }
                let tr = format!("{aline}: {name}() allocates  {}: returns without freeing{}", at.line, if s & FREED != 0 { " (another path frees it)" } else { "" });
                self.hits.push(Hit { rule: "mem-leak", line: a.line, text, note: format!("memory from {}() is not freed on the path that returns at line {}", facts::segs(&name).0, at.line), conf, trace: tr });
            }
        }
    }

    fn free_val(&mut self, st: &mut St, p: &Val, at: At, ex: &Ex, how: &str) {
        if p.mem & (STACK | STATIC) != 0 && p.ty.k != K::Int {
            let conf = if p.mem & !(STACK | STATIC) == 0 { CERTAIN } else if p.mem & HEAP == 0 { LIKELY } else { MAYBE };
            if conf >= LIKELY {
                let tr = self.trace(st, &[ex], &format!("{}: {}({}) on memory that is not from the heap", at.line, how, quote(self.src, at)));
                self.hit("mem-free-nonheap", at, conf, "frees a stack array, local variable or string literal".into(), tr);
            }
        }
        if p.mem & HEAP != 0 && p.tok != 0 && p.tok != TOK_MANY {
            let t = (p.tok - 1) as usize;
            let cur = st.tok.get(t).copied().unwrap_or(0);
            if cur & FREED != 0 {
                let conf = if cur & !FREED == 0 && p.mem & !(HEAP | NUL) == 0 { CERTAIN } else { LIKELY };
                let tr = format!("{}: allocated  {}: freed  {}: freed again", self.site_line.get(t).copied().unwrap_or(0), st.tfl.get(t).copied().unwrap_or(0), at.line);
                self.hit("mem-double-free", at, conf, "memory is freed twice".into(), tr);
            }
            if let Some(s) = st.tok.get_mut(t) {
                *s = FREED;
            }
            if let Some(l) = st.tfl.get_mut(t) {
                *l = at.line;
            }
        }
        if p.mem & HEAP != 0 && p.tok == TOK_MANY {
            for s in st.tok.iter_mut() {
                if *s & LIVE != 0 {
                    *s |= GONE;
                }
            }
        }
        if self.report && p.ty.k == K::Ptr {
            self.sum.frees |= p.taint & T_PARAMS;
        }
    }

    fn call(&mut self, st: &mut St, c: &CallI) -> bool {
        let at = c.at;
        let recv = c.recv.as_ref().map(|r| self.eval(st, r));
        let args: Vec<Val> = c.args.iter().map(|a| self.eval(st, a)).collect();
        let (last, two) = facts::segs(&c.name);
        let (last, two) = (last.to_string(), two);
        let mut ret = Val::new(Iv::TOP, Ty::UNK, OTHER);
        ret.def = at.line;
        let mut ext_args = args.iter().fold(recv.as_ref().map(|r| r.taint).unwrap_or(0), |a, x| a | x.taint);
        let tl = args.iter().chain(recv.iter()).find(|x| x.taint & T_EXT != 0).map(|x| x.tl).unwrap_or(0);
        let sum = self.sums.get(&c.name, self.file, at.line, !is_c(self.cfg.fam), c.recv.is_some()).cloned();
        let local = self.cfg.vars.len();
        let _ = local;
        let known_lib = facts::alloc(&c.name).is_some() || facts::free_arg(&c.name).is_some() || facts::copy(&c.name).is_some() || facts::nonescape(&c.name) || !facts::sinks(&c.name).is_empty() || facts::source(&c.name).is_some();

        // numbers parsed from text, and sanitisers
        if facts::sanitizer(&c.name) {
            ext_args = 0;
        } else if facts::num_parse(&c.name) && ext_args & (T_DATA | self.text_params) != 0 {
            // a number parsed from text the program made itself is not a number from outside
            ext_args = (ext_args & !T_DATA) | T_NUM;
        }
        ret.taint = ext_args;
        ret.tl = tl;
        // a project function that only ever returns a tuple, not resolved to one body: the taint may belong to one element
        if sum.is_none() && self.cfg.fam == Fam::Rust && self.sums.by_name.get(last.as_str()).is_some_and(|v| !v.is_empty() && v.iter().all(|(_, s)| s.tuple)) && ret.taint & (T_EXT | T_PARAMS) != 0 {
            ret.taint |= T_PART;
        }
        // the length of a value that already sits in memory is bounded by that memory, whoever chose its content
        if c.recv.is_some() && matches!(last.as_str(), "len" | "count" | "capacity") {
            ret.taint &= !(T_DATA | T_NUM);
        }
        if let Some((ty, iv)) = facts::ret_range(&c.name) {
            ret.ty = ty;
            ret.iv = iv;
        } else if c.ret.k != K::Unk {
            ret.ty = c.ret;
            ret.iv = if c.ret.k == K::Int { Iv::of(c.ret) } else { Iv::TOP };
        }
        // integer methods that bound or wrap their result: the result has the receiver's type and a known range
        if let Some(r) = recv.as_ref().filter(|r| r.ty.k == K::Int && r.ty.bits > 0 && !r.ty.lit) {
            match (last.as_str(), args.first()) {
                ("min", Some(a)) if a.ty.k == K::Int => {
                    ret.ty = r.ty;
                    ret.iv = Iv::new(r.iv.lo.min(a.iv.lo), r.iv.hi.min(a.iv.hi));
                }
                ("max", Some(a)) if a.ty.k == K::Int => {
                    ret.ty = r.ty;
                    ret.iv = Iv::new(r.iv.lo.max(a.iv.lo), r.iv.hi.max(a.iv.hi));
                }
                ("clamp", Some(lo)) if args.len() == 2 && lo.ty.k == K::Int => {
                    ret.ty = r.ty;
                    ret.iv = Iv::new(lo.iv.lo, args[1].iv.hi).meet(Iv::of(r.ty));
                }
                (l, _) if l.starts_with("saturating_") || l.starts_with("wrapping_") || l == "abs_diff" || l == "rem_euclid" || l == "pow" => {
                    ret.ty = r.ty;
                    ret.iv = Iv::of(r.ty);
                }
                _ => {}
            }
        }
        if let Some(s) = &sum {
            if let Some((t, iv)) = s.ret_range {
                if ret.ty.k == K::Unk || ret.ty.lit {
                    ret.ty = t;
                    ret.iv = iv;
                }
            }
        }

        if sum.is_none() && facts::null_ret(&c.name) {
            ret.mem |= NUL;
            ret.ty = Ty::ptr_to(Ty::UNK);
        }
        // library calls read through their pointer arguments
        for &i in facts::derefs(&c.name) {
            if let (Some(a), Some(e)) = (args.get(i), c.args.get(i)) {
                self.deref_check(st, a, at, e);
            }
        }

        // an upper-case call is a macro whose body is not in the file: it may test and return on a NULL argument
        if self.cfg.fam == Fam::C && c.recv.is_none() && c.name.len() > 2 && c.name.chars().all(|ch| ch.is_ascii_uppercase() || ch.is_ascii_digit() || ch == '_') {
            for e in &c.args {
                if let Some(v) = self.lv_var(e) {
                    let x = &mut st.v[v];
                    if x.ty.k == K::Ptr && x.mem & NUL != 0 && x.mem != NUL {
                        x.mem &= !NUL;
                    }
                }
            }
        }

        // sources
        if let Some((src, bits)) = facts::source(&c.name) {
            match src {
                facts::Src::Ret => {
                    ret.taint |= bits;
                    ret.tl = at.line;
                }
                facts::Src::Args(i, rest) => {
                    for j in i..if rest { c.args.len() } else { (i + 1).min(c.args.len()) } {
                        if let Some(v) = c.args.get(j).and_then(|e| self.lv_var(e)) {
                            let x = &mut st.v[v];
                            x.taint |= bits;
                            x.tl = at.line;
                            x.mem &= !UNINIT;
                            if x.mem == 0 {
                                x.mem = OTHER;
                            }
                            if self.cfg.vars[v].ty.k == K::Int {
                                x.iv = Iv::of(self.cfg.vars[v].ty);
                            }
                            x.def = at.line;
                        }
                    }
                    if let Some(r) = &recv {
                        if let Some(v) = c.recv.as_ref().and_then(|e| self.lv_var(e)) {
                            let _ = r;
                            st.v[v].taint |= bits;
                            st.v[v].tl = at.line;
                        }
                    }
                }
            }
        }
        if facts::copy(&c.name).is_some_and(|cp| cp.reads_ext) && facts::segs(&c.name).0 != "fgets" {
            ret.taint |= T_NUM;
            ret.tl = at.line;
        }
        if two == "env::args" || two == "env::var" {
            ret.taint |= T_DATA;
            ret.tl = at.line;
        }

        // sinks of text from outside
        let mut sink_hits: Vec<(usize, usize, String)> = Vec::new();
        for &(kind, ai) in facts::sinks(&c.name) {
            if self.cfg.fam == Fam::Rust && two == "Command::new" {
                continue;
            }
            // the file functions are named after libc; a Rust method of that name (`map.remove(k)`, `v.truncate(n)`) is a
            // collection call, except `open` (`OpenOptions::new().open(path)`)
            if self.cfg.fam == Fam::Rust && kind == facts::PATH && c.recv.is_some() && last != "open" {
                continue;
            }
            sink_hits.push((kind, ai, c.name.clone()));
        }
        if self.cfg.fam == Fam::Rust && (two == "Command::new" || last == "arg" || last == "args") && c.chain.contains("Command::new") {
            let shell = c.chain.contains("\"sh\"") || c.chain.contains("\"bash\"") || c.chain.contains("\"/bin/sh\"") || c.chain.contains("\"cmd\"") || c.chain.contains("\"/bin/bash\"");
            if two == "Command::new" {
                sink_hits.push((facts::CMD, 0, c.name.clone()));
            } else if shell {
                for j in 0..args.len() {
                    sink_hits.push((facts::CMD, j, "shell -c".into()));
                }
            }
        }
        if self.cfg.fam == Fam::Go && (last == "Command" || last == "CommandContext") {
            let a0 = c.chain.contains("\"sh\"") || c.chain.contains("\"bash\"") || c.chain.contains("\"/bin/sh\"");
            if a0 {
                for j in 1..args.len() {
                    sink_hits.push((facts::CMD, j, "shell -c".into()));
                }
            }
        }
        for (kind, ai, who) in sink_hits {
            let Some(a) = args.get(ai) else { continue };
            if self.report && a.taint & T_PART == 0 {
                self.sum.sinks[kind] |= a.taint & T_PARAMS;
            }
            let bad = if kind == facts::FMT && matches!(c.args.get(ai), Some(Ex::Str(_))) { false } else { a.taint & T_DATA != 0 };
            if bad {
                let rule = ["taint-command", "taint-sql", "taint-path", "taint-format", "taint-size", "taint-eval"][kind];
                let conf = if a.taint & T_PART != 0 { MAYBE } else { LIKELY };
                let ex = c.args.get(ai).cloned().unwrap_or(Ex::Unk);
                let tr = self.trace(st, &[&ex], &format!("{}: {}() receives it as {} argument", at.line, who, kind_word(kind)));
                self.hit(rule, at, conf, format!("text from outside reaches {}() unchanged by any sanitiser the analysis knows", who), tr);
            }
        }
        // summaries of callees: sinks inside them
        if let Some(s) = &sum {
            for kind in 0..NKIND {
                for (j, a) in args.iter().enumerate() {
                    if s.sinks[kind] & (1 << j.min(47)) != 0 {
                        if self.report && a.taint & T_PART == 0 {
                            self.sum.sinks[kind] |= a.taint & T_PARAMS;
                        }
                        if a.taint & T_DATA != 0 {
                            let rule = ["taint-command", "taint-sql", "taint-path", "taint-format", "taint-size", "taint-eval"][kind];
                            let ex = c.args.get(j).cloned().unwrap_or(Ex::Unk);
                            let tr = self.trace(st, &[&ex], &format!("{}: {}() passes argument {} to a {} sink", at.line, c.name, j + 1, facts::kind_name(kind)));
                            let conf = if a.taint & T_PART != 0 { MAYBE } else { LIKELY };
                            self.hit(rule, at, conf, format!("{}() uses argument {} in a {} sink; the value comes from outside", c.name, j + 1, facts::kind_name(kind)), tr);
                        }
                    }
                }
            }
        }
        // sizes from outside
        for &ai in facts::size_args(&c.name) {
            let Some(a) = args.get(ai) else { continue };
            if self.report {
                self.sum.sinks[facts::SIZE] |= a.taint & T_PARAMS;
            }
            if a.taint & T_EXT != 0 && !constrained(a) {
                let ex = c.args.get(ai).cloned().unwrap_or(Ex::Unk);
                let tr = self.trace(st, &[&ex], &format!("{}: {}() allocates a size read from outside", at.line, last));
                self.hit("taint-size", at, LIKELY, "size from outside with no upper bound reaches an allocator".into(), tr);
            }
            if a.wrap > 0 {
                let ex = c.args.get(ai).cloned().unwrap_or(Ex::Unk);
                let tr = self.trace(st, &[&ex], &format!("{}: wrapped at line {}, then passed to {}()", at.line, a.wrap, last));
                self.hit("int-size-wrap", at, a.wconf.max(MAYBE), format!("size passed to {}() may have wrapped around", last), tr);
            }
            if a.ty.k == K::Int && a.ty.signed && a.iv.lo < 0 && is_c(self.cfg.fam) {
                let ex = c.args.get(ai).cloned().unwrap_or(Ex::Unk);
                let conf = if a.iv.hi < 0 { CERTAIN } else if sure(a) { LIKELY } else { MAYBE };
                let tr = self.trace(st, &[&ex], &format!("{}: {}() takes size_t; {} converts to a huge value", at.line, last, a.iv.show()));
                self.hit("int-sign", at, conf, format!("signed value that can be negative becomes a huge size in {}()", last), tr);
            }
        }

        // allocation
        let mut handled = false;
        if let Some(al) = facts::alloc(&c.name) {
            handled = true;
            let mut r = Val::new(Iv::TOP, Ty::ptr_to(Ty::UNK), HEAP | if al.nullable { NUL } else { 0 });
            r.tok = c.site + 1;
            r.def = at.line;
            if let Some(t) = st.tok.get_mut(c.site as usize) {
                *t = LIVE;
            }
            if let Some(l) = st.tfl.get_mut(c.site as usize) {
                *l = 0;
            }
            let szs: Option<i128> = match (al.size.and_then(|i| args.get(i)), al.count.and_then(|i| args.get(i))) {
                (Some(s), None) if s.iv.is_const() => Some(s.iv.lo),
                (Some(s), Some(n)) if s.iv.is_const() && n.iv.is_const() => Some(s.iv.lo * n.iv.lo),
                _ => None,
            };
            if let Some(n) = szs {
                r.size = n.clamp(0, i64::MAX as i128 / 2) as i64;
            }
            if al.moves {
                if let Some(old) = args.first() {
                    if old.tok != 0 && old.tok != TOK_MANY {
                        if let Some(t) = st.tok.get_mut((old.tok - 1) as usize) {
                            *t = GONE;
                        }
                    }
                }
            }
            if c.name == "new" || c.name == "new[]" {
                r.mem = HEAP;
            }
            ret = r;
        }
        // free
        if let Some(ai) = facts::free_arg(&c.name).filter(|_| c.recv.is_none() || !c.name.starts_with("delete")) {
            handled = true;
            if let (Some(p), Some(ex)) = (args.get(ai), c.args.get(ai)) {
                let p = p.clone();
                self.free_val(st, &p, at, ex, &last);
            }
        }
        // copies into buffers
        if let Some(cp) = facts::copy(&c.name) {
            handled = true;
            self.copy_effects(st, c, &args, cp, at);
        }
        // length arguments
        for &li in facts::len_args(&c.name) {
            if let (Some(a), Some(ex)) = (args.get(li), c.args.get(li)) {
                if a.wrap > 0 && self.report {
                    let tr = self.trace(st, &[ex], &format!("{}: wrapped at line {}, then used as the length in {}()", at.line, a.wrap, last));
                    self.hit("int-size-wrap", at, a.wconf.max(MAYBE), format!("length for {}() may have wrapped around", last), tr);
                }
                if a.ty.k == K::Int && a.ty.signed && a.iv.lo < 0 && is_c(self.cfg.fam) && facts::copy(&c.name).is_some() {
                    let conf = if a.iv.hi < 0 { CERTAIN } else if sure(a) { LIKELY } else { MAYBE };
                    let tr = self.trace(st, &[ex], &format!("{}: length in {} becomes size_t", at.line, a.iv.show()));
                    self.hit("int-sign", at, conf, format!("signed length that can be negative becomes a huge size in {}()", last), tr);
                }
            }
        }
        // function summaries
        if let Some(s) = &sum {
            if !handled {
                handled = true;
                if s.ret_alloc {
                    let mut r = Val::new(Iv::TOP, Ty::ptr_to(Ty::UNK), HEAP | if s.ret_null { NUL } else { 0 });
                    r.tok = c.site + 1;
                    r.def = at.line;
                    if let Some(t) = st.tok.get_mut(c.site as usize) {
                        *t = LIVE;
                    }
                    ret.mem = r.mem;
                    ret.tok = r.tok;
                    ret.ty = r.ty;
                }
                for (j, a) in args.iter().enumerate() {
                    let bit = 1u64 << j.min(47);
                    if s.frees & bit != 0 {
                        if let Some(ex) = c.args.get(j) {
                            let a = a.clone();
                            self.free_val(st, &a, at, ex, &c.name);
                        }
                    } else if s.esc & bit != 0 {
                        let a = a.clone();
                        self.escape_val(st, &a);
                    }
                }
                let mut t = s.ret_taint & T_EXT;
                for (j, a) in args.iter().enumerate() {
                    if s.ret_taint & (1u64 << j.min(47)) != 0 {
                        t |= a.taint & T_EXT;
                    }
                }
                ret.taint = t;
                if s.tuple && ret.taint & T_EXT != 0 {
                    ret.taint |= T_PART;
                }
                if let Some(tt) = s.ret_range {
                    let _ = tt;
                }
                if s.noreturn {
                    return false;
                }
            }
        }
        // anything else: pointer arguments may be kept or freed, `&x` arguments are written
        // (a callee with a summary writes through `&x` too: the summary does not say what it stores there)
        if !handled || sum.is_some() || !known_lib {
            for (j, a) in args.iter().enumerate() {
                if a.tok != 0 && a.tok != TOK_MANY && !facts::nonescape(&c.name) && sum.is_none() && !(facts::alloc(&c.name).is_some() || facts::free_arg(&c.name).is_some()) {
                    if let Some(t) = st.tok.get_mut((a.tok - 1) as usize) {
                        *t |= ESC;
                    }
                }
                // `(gpointer *) &key` is an out parameter as well
                let mut ae = c.args.get(j);
                while let Some(Ex::Cast(_, b, _)) = ae {
                    ae = Some(&**b);
                }
                if let Some(Ex::Addr(inner)) = ae {
                    if let Some(v) = self.lv_var(inner) {
                        let vi = &self.cfg.vars[v];
                        let x = &mut st.v[v];
                        x.mem &= !UNINIT;
                        if x.mem == 0 {
                            x.mem = OTHER;
                        }
                        if vi.ty.k == K::Int {
                            x.iv = Iv::of(vi.ty);
                        }
                        st.le.retain(|p| p.0 != v && p.1 != v);
                        st.nn.retain(|p| p.0 != v && p.1 != v);
                        // `T *p = NULL; make(&p)`: the callee may have stored a pointer, NULL is no longer known
                        if vi.ty.k == K::Ptr && vi.arr == -1 {
                            x.mem = OTHER;
                            x.tok = 0;
                            x.size = -1;
                        }
                        x.taint |= ext_args & T_EXT;
                        x.def = at.line;
                    }
                }
            }
            if self.report && sum.is_none() {
                for a in args.iter() {
                    if a.ty.k == K::Ptr && !facts::nonescape(&c.name) {
                        self.sum.esc |= a.taint & T_PARAMS;
                    }
                }
            }
        }
        // callee may change globals and fields of what it was given
        if sum.is_some() || !known_lib {
            let mut touched: Vec<V> = Vec::new();
            for e in c.args.iter().chain(c.recv.iter()) {
                Self::vars_in(e, &mut touched);
            }
            for &g in &self.resettable.clone() {
                let vi = &self.cfg.vars[g];
                let reset = vi.global || vi.base.is_some_and(|b| touched.contains(&b));
                if reset && !vi.temp {
                    let keep = st.v[g].taint;
                    let mut x = Val::new(self.tops[g], vi.ty, OTHER);
                    x.taint = keep;
                    st.v[g] = x;
                    st.le.retain(|p| p.0 != g && p.1 != g);
                    st.nn.retain(|p| p.0 != g && p.1 != g);
                }
            }
        }
        if facts::noreturn(&c.name) {
            return false;
        }
        if let Some(d) = c.dst {
            let ex = Ex::Unk;
            self.set_var(st, d, ret, at, &ex);
        }
        true
    }

    fn copy_effects(&mut self, st: &mut St, c: &CallI, args: &[Val], cp: facts::CopySpec, at: At) {
        let Some(dst) = args.get(cp.dst) else { return };
        let dex = c.args.get(cp.dst).cloned().unwrap_or(Ex::Unk);
        self.deref_check(st, dst, at, &dex);
        let last = facts::segs(&c.name).0.to_string();
        if let Some(src) = cp.src.and_then(|i| args.get(i)) {
            if let Some(sex) = cp.src.and_then(|i| c.args.get(i)) {
                self.deref_check(st, src, at, sex);
            }
        }
        // the length, in bytes
        let mut len: Option<Val> = cp.len.and_then(|i| args.get(i)).cloned();
        if let (Some(l), Some(i2)) = (&len, cp.len2.and_then(|i| args.get(i))) {
            let mut m = l.clone();
            m.iv = l.iv.mul(i2.iv);
            len = Some(m);
        }
        if let Some(l) = &len {
            let esz = 1i128;
            if dst.size >= 0 && l.iv.hi * esz > dst.size as i128 {
                let all = l.iv.lo > dst.size as i128;
                let conf = if all { CERTAIN } else if sure(l) { LIKELY } else { MAYBE };
                let lex = cp.len.and_then(|i| c.args.get(i)).cloned().unwrap_or(Ex::Unk);
                let last_t = format!("{}: {}() copies up to {} bytes into a buffer of {} bytes", at.line, last, if l.iv.hi >= BIG { "an unbounded number of".to_string() } else { l.iv.hi.to_string() }, dst.size);
                let tr = self.trace(st, &[&dex, &lex], &last_t);
                self.hit("mem-overflow", at, conf, format!("length {} can exceed the {} byte destination", l.iv.show(), dst.size), tr);
            }
        }
        if cp.unbounded {
            let src = cp.src.and_then(|i| args.get(i));
            let slen: i64 = match src {
                Some(s) if s.size >= 0 => s.size,
                _ => -1,
            };
            if dst.size >= 0 && slen >= 0 && slen > dst.size {
                let lit = cp.src.and_then(|i| c.args.get(i)).is_some_and(|e| matches!(e, Ex::Str(_)));
                let sex = cp.src.and_then(|i| c.args.get(i)).cloned().unwrap_or(Ex::Unk);
                let tr = self.trace(st, &[&dex, &sex], &format!("{}: {}() copies {} bytes into {}", at.line, last, slen, dst.size));
                self.hit("mem-overflow", at, if lit || src.is_some_and(|s| s.mem & (STATIC | STACK) != 0) { CERTAIN } else { LIKELY }, format!("source of {} bytes into a {} byte buffer", slen, dst.size), tr);
            } else if dst.size >= 0 && slen < 0 {
                let ext = args.iter().skip(cp.src.unwrap_or(1)).any(|a| a.taint & T_DATA != 0);
                if ext {
                    let sex = cp.src.and_then(|i| c.args.get(i)).cloned().unwrap_or(Ex::Unk);
                    let tr = self.trace(st, &[&dex, &sex], &format!("{}: {}() copies a string from outside of unknown length into {} bytes", at.line, last, dst.size));
                    self.hit("mem-overflow", at, LIKELY, format!("string from outside copied with no length limit into a {} byte buffer", dst.size), tr);
                }
            } else if cp.reads_ext && dst.size >= 0 {
                let tr = format!("{}: {}() reads without a length limit", at.line, last);
                self.hit("mem-overflow", at, CERTAIN, "gets() cannot bound its input".into(), tr);
            }
        }
        // taint flows into the destination
        let all: u64 = args.iter().fold(0, |a, x| a | x.taint) & (T_EXT | T_PARAMS | T_PART);
        if let Some(v) = self.lv_var(&dex) {
            if cp.src.is_some() || cp.unbounded {
                st.v[v].taint |= all;
                if st.v[v].tl == 0 {
                    st.v[v].tl = args.iter().find(|x| x.taint & T_EXT != 0).map(|x| x.tl).unwrap_or(0);
                }
            }
            st.v[v].mem &= !UNINIT;
            if st.v[v].mem == 0 {
                st.v[v].mem = OTHER;
            }
        }
        if cp.reads_ext {
            if let Some(v) = self.lv_var(&dex) {
                st.v[v].taint |= T_DATA;
                st.v[v].tl = at.line;
            }
        }
    }

    fn block(&mut self, st: &mut St, b: usize) -> bool {
        let cfg = self.cfg;
        for i in &cfg.blks[b].ins {
            if !self.exec(st, i) {
                return false;
            }
        }
        true
    }
}

fn kind_word(k: usize) -> &'static str {
    match k {
        facts::CMD => "the command",
        facts::SQL => "the query",
        facts::PATH => "the path",
        facts::FMT => "the format",
        _ => "an argument",
    }
}

/// reverse post order and the blocks that are targets of a back edge
fn order(cfg: &Cfg) -> (Vec<usize>, Vec<bool>) {
    let n = cfg.blks.len();
    let mut color = vec![0u8; n];
    let mut post = Vec::with_capacity(n);
    let mut head = vec![false; n];
    let mut stack: Vec<(usize, usize)> = vec![(0, 0)];
    color[0] = 1;
    while let Some(top) = stack.last_mut() {
        let b = top.0;
        if top.1 < cfg.blks[b].out.len() {
            let to = cfg.blks[b].out[top.1].0;
            top.1 += 1;
            if to >= n {
                continue;
            }
            match color[to] {
                0 => {
                    color[to] = 1;
                    stack.push((to, 0));
                }
                1 => head[to] = true,
                _ => {}
            }
        } else {
            color[b] = 2;
            post.push(b);
            stack.pop();
        }
    }
    post.reverse();
    let mut rank = vec![usize::MAX; n];
    for (i, b) in post.iter().enumerate() {
        rank[*b] = i;
    }
    (rank.iter().map(|r| *r).collect(), head)
}

/// A loop head widens its variables after this many visits. Counted loops that run a few hundred times are followed
/// iteration by iteration in a second pass, so an accumulator that overflows after 20 additions is seen.
const WIDEN_AT: u32 = 2;
const WIDEN_LATE: u32 = 260;

pub fn analyze(cfg: &Cfg, src: &str, file: &str, sums: &Sums, bud: &Budget) -> Result<(Vec<Hit>, Summary), String> {
    let heads = order(cfg).1;
    let looped = heads.iter().any(|h| *h);
    // without loops a value built from constants is exact; a loop that is not counted joins its first round with later ones
    let first = run(cfg, src, file, sums, bud, WIDEN_AT, None, !looped)?;
    let counted = looped && heads.iter().enumerate().all(|(i, h)| !*h || cfg.blks[i].counted);
    let int_maybe = first.0.iter().any(|h| h.conf < LIKELY && matches!(h.rule, "int-overflow" | "int-underflow" | "int-trunc" | "int-sign" | "int-size-wrap"));
    if counted && int_maybe {
        // the late pass has its own time budget and gives up silently: the first result stands
        let late = Budget { deadline: Instant::now() + std::time::Duration::from_millis(250), cells: bud.cells };
        if let Ok(second) = run(cfg, src, file, sums, &late, WIDEN_LATE, Some(cfg.blks.len() * 400 + 6000), true) {
            return Ok(second);
        }
    }
    Ok(first)
}

fn run(cfg: &Cfg, src: &str, file: &str, sums: &Sums, bud: &Budget, widen_at: u32, cap: Option<usize>, det_ok: bool) -> Result<(Vec<Hit>, Summary), String> {
    let n = cfg.blks.len();
    if n.saturating_mul(cfg.vars.len().max(1)) > bud.cells {
        return Err(format!("{} blocks x {} variables is over the size limit", n, cfg.vars.len()));
    }
    let mut eng = Eng::new(cfg, src, file, sums);
    eng.det_ok = det_ok;
    let (rank, head) = order(cfg);
    let mut ins: Vec<Option<St>> = vec![None; n];
    ins[0] = Some(eng.init());
    let mut work: BinaryHeap<Reverse<(usize, usize)>> = BinaryHeap::new();
    work.push(Reverse((rank[0], 0)));
    let mut queued = vec![false; n];
    queued[0] = true;
    let mut visits = vec![0u32; n];
    let mut steps = 0usize;
    let cap = cap.unwrap_or(n * 60 + 2000);
    while let Some(Reverse((_, b))) = work.pop() {
        queued[b] = false;
        steps += 1;
        if steps > cap {
            return Err("fixpoint did not settle within the step limit".into());
        }
        if steps % 32 == 0 && Instant::now() > bud.deadline {
            return Err("time budget exceeded".into());
        }
        let Some(mut st) = ins[b].clone() else { continue };
        if !eng.block(&mut st, b) {
            continue;
        }
        for (to, g) in &cfg.blks[b].out {
            let to = *to;
            if to >= n {
                continue;
            }
            let mut s = st.clone();
            if let Some((cond, pol)) = g {
                if !eng.refine(&mut s, cond, *pol) {
                    continue;
                }
            }
            let changed = match &ins[to] {
                None => {
                    ins[to] = Some(s);
                    true
                }
                Some(old) => {
                    let mut j = old.clone();
                    j.join(&s);
                    if head[to] && visits[to] >= widen_at {
                        for (i, x) in j.v.iter_mut().enumerate() {
                            let w = old.v[i].iv.widen(x.iv, eng.tops[i]);
                            if w != x.iv {
                                x.det = false;
                            }
                            x.iv = w;
                        }
                    }
                    if j != *old {
                        ins[to] = Some(j);
                        true
                    } else {
                        false
                    }
                }
            };
            if changed {
                visits[to] += 1;
                if !queued[to] {
                    queued[to] = true;
                    work.push(Reverse((rank[to], to)));
                }
            }
        }
    }
    eng.report = true;
    for b in 0..n {
        if let Some(mut st) = ins[b].clone() {
            eng.block(&mut st, b);
        }
        if Instant::now() > bud.deadline {
            return Err("time budget exceeded".into());
        }
    }
    // the same line reported as overflow and as a wrapped size: keep the size report
    let wraps: Vec<u32> = eng.hits.iter().filter(|h| h.rule == "int-size-wrap").map(|h| h.line).collect();
    eng.hits.retain(|h| !(matches!(h.rule, "int-overflow" | "int-underflow") && wraps.contains(&h.line)));
    Ok((std::mem::take(&mut eng.hits), eng.sum.clone()))
}
