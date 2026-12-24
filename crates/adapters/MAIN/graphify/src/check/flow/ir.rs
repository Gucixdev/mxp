//! The intermediate form the flow analyses run on: one function becomes a control-flow graph whose blocks hold
//! three-address style instructions. Calls are always instructions of their own (their results land in a temporary),
//! so an expression tree is pure and can be evaluated again on every edge guard.

use std::collections::HashMap;

pub type V = usize;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Unk,
    Int,
    Ptr,
}

/// Type as far as the analyses need it: integer width and sign, or a pointer with the size of its element.
/// `lit` marks an untyped literal (Rust, Go) that takes the type of the other operand.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ty {
    pub k: K,
    pub bits: u8,
    pub signed: bool,
    pub lit: bool,
    pub esz: u8,
}

impl Ty {
    pub const UNK: Ty = Ty { k: K::Unk, bits: 0, signed: false, lit: false, esz: 0 };
    pub const LIT: Ty = Ty { k: K::Int, bits: 0, signed: true, lit: true, esz: 0 };
    pub const fn int(bits: u8, signed: bool) -> Ty {
        Ty { k: K::Int, bits, signed, lit: false, esz: 0 }
    }
    /// a pointer; `bits` and `signed` describe the element it points to, `esz` is the element size in bytes
    pub fn ptr_to(e: Ty) -> Ty {
        let esz = if e.k == K::Int { e.bits / 8 } else if e.k == K::Ptr { 8 } else { 0 };
        Ty { k: K::Ptr, bits: e.bits, signed: e.signed, lit: false, esz }
    }
    pub fn elem(self) -> Ty {
        if self.k == K::Ptr && self.bits > 0 { Ty::int(self.bits, self.signed) } else { Ty::UNK }
    }
    /// inclusive value range of an integer type with a known width
    pub fn range(self) -> Option<(i128, i128)> {
        if self.k != K::Int || self.bits == 0 || self.bits > 64 {
            return None;
        }
        let b = self.bits as u32;
        Some(if self.signed { (-(1i128 << (b - 1)), (1i128 << (b - 1)) - 1) } else { (0, (1i128 << b) - 1) })
    }
    pub fn name(self) -> String {
        match self.k {
            K::Int if self.bits > 0 => format!("{}{}", if self.signed { 'i' } else { 'u' }, self.bits),
            K::Ptr => "ptr".into(),
            _ => "int".into(),
        }
    }
}

/// Where an expression sits: line and byte range, to quote the source in a finding.
#[derive(Clone, Copy, Debug, Default)]
pub struct At {
    pub line: u32,
    pub s: u32,
    pub e: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    And,
    Or,
    Xor,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

impl Op {
    pub fn cmp(self) -> bool {
        matches!(self, Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Eq | Op::Ne)
    }
    pub fn sym(self) -> &'static str {
        match self {
            Op::Add => "+",
            Op::Sub => "-",
            Op::Mul => "*",
            Op::Div => "/",
            Op::Rem => "%",
            Op::Shl => "<<",
            Op::Shr => ">>",
            Op::And => "&",
            Op::Or => "|",
            Op::Xor => "^",
            Op::Lt => "<",
            Op::Le => "<=",
            Op::Gt => ">",
            Op::Ge => ">=",
            Op::Eq => "==",
            Op::Ne => "!=",
        }
    }
    /// the comparison seen from the other operand
    pub fn swap(self) -> Op {
        match self {
            Op::Lt => Op::Gt,
            Op::Le => Op::Ge,
            Op::Gt => Op::Lt,
            Op::Ge => Op::Le,
            o => o,
        }
    }
    pub fn negate(self) -> Op {
        match self {
            Op::Lt => Op::Ge,
            Op::Le => Op::Gt,
            Op::Gt => Op::Le,
            Op::Ge => Op::Lt,
            Op::Eq => Op::Ne,
            Op::Ne => Op::Eq,
            o => o,
        }
    }
}

#[derive(Clone, Debug)]
pub enum Ex {
    Num(i128, Ty),
    /// string literal, length without the terminator
    Str(u32),
    Null,
    Var(V),
    Bin(Op, Box<Ex>, Box<Ex>, At),
    Neg(Box<Ex>),
    /// `!x` on a number or a pointer
    Not(Box<Ex>),
    Cast(Ty, Box<Ex>, At),
    Index(Box<Ex>, Box<Ex>, At),
    Deref(Box<Ex>, At),
    /// base, arrow (dereferences base), the pseudo variable that holds the field's value
    Field(Box<Ex>, bool, Option<V>, At),
    Addr(Box<Ex>),
    Unk,
}

#[derive(Clone, Debug)]
pub enum Lv {
    Var(V),
    Index(Ex, Ex),
    Deref(Ex),
    Field(Ex, bool, Option<V>),
}

#[derive(Clone, Debug)]
pub struct CallI {
    pub dst: Option<V>,
    pub name: String,
    pub recv: Option<Ex>,
    pub args: Vec<Ex>,
    pub at: At,
    /// allocation site number, unique inside the function
    pub site: u16,
    /// the source text of a method chain, for the few sinks that need it (`Command::new("sh").arg(..)`)
    pub chain: String,
    /// result type when the file declares the callee
    pub ret: Ty,
}

#[derive(Clone, Debug)]
pub enum I {
    /// a local comes into scope with no value yet
    Decl(V),
    Set(Lv, Ex, At),
    Call(CallI),
    Ret(Option<Ex>, At),
    /// exit(), abort(), panic!(): nothing runs after it
    Exit,
}

#[derive(Clone, Debug, Default)]
pub struct Blk {
    pub ins: Vec<I>,
    pub out: Vec<(usize, Option<(Ex, bool)>)>,
}

#[derive(Clone, Debug)]
pub struct VarInfo {
    pub name: String,
    pub ty: Ty,
    pub param: Option<u8>,
    /// size in bytes of a local array or buffer, -1 when not an array
    pub arr: i64,
    pub global: bool,
    pub temp: bool,
    /// the variable this one is a field of
    pub base: Option<V>,
    pub line: u32,
    /// the parameter holds data from outside (argv, an HTTP request)
    pub ext: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fam {
    C,
    Rust,
    Go,
    Other,
}

#[derive(Debug)]
pub struct Cfg {
    pub name: String,
    pub line: u32,
    pub end: u32,
    pub fam: Fam,
    pub vars: Vec<VarInfo>,
    pub blks: Vec<Blk>,
    pub nsites: usize,
    pub nodes: usize,
    pub ret: Ty,
    pub nparams: usize,
    pub lang: &'static str,
    /// type of the enclosing `impl`, empty for a free function
    pub qual: String,
}

/// File level facts the lowering needs: field types by name, function signatures, global variables
#[derive(Default, Clone)]
pub struct FileFacts {
    pub fields: HashMap<String, Ty>,
    pub funcs: HashMap<String, (Ty, Vec<Ty>)>,
    pub globals: HashMap<String, Ty>,
    pub consts: HashMap<String, i128>,
}

/// Builds one `Cfg`. The lowering for each language drives this with `cur`, `emit` and `jump`.
pub struct B<'a> {
    pub cfg: Cfg,
    pub cur: usize,
    pub src: &'a str,
    pub facts: &'a FileFacts,
    pub scopes: Vec<HashMap<String, V>>,
    pub loops: Vec<(usize, usize)>,
    pub labels: HashMap<String, usize>,
    pub gotos: Vec<(usize, String)>,
    pub fields: HashMap<String, V>,
    pub limit: usize,
    pub over: bool,
}

impl<'a> B<'a> {
    pub fn new(name: &str, line: u32, fam: Fam, lang: &'static str, src: &'a str, facts: &'a FileFacts, limit: usize) -> B<'a> {
        let cfg = Cfg { name: name.to_string(), line, end: line, fam, vars: Vec::new(), blks: vec![Blk::default()], nsites: 0, nodes: 0, ret: Ty::UNK, nparams: 0, lang, qual: String::new() };
        B { cfg, cur: 0, src, facts, scopes: vec![HashMap::new()], loops: Vec::new(), labels: HashMap::new(), gotos: Vec::new(), fields: HashMap::new(), limit, over: false }
    }
    pub fn blk(&mut self) -> usize {
        if self.cfg.blks.len() > self.limit {
            self.over = true;
            return self.cfg.blks.len() - 1;
        }
        self.cfg.blks.push(Blk::default());
        self.cfg.blks.len() - 1
    }
    pub fn emit(&mut self, i: I) {
        if self.cfg.blks.len() > self.limit {
            self.over = true;
            return;
        }
        let c = self.cur;
        self.cfg.blks[c].ins.push(i);
    }
    pub fn edge(&mut self, from: usize, to: usize, g: Option<(Ex, bool)>) {
        if let Some(b) = self.cfg.blks.get_mut(from) {
            b.out.push((to, g));
        }
    }
    /// end the current block with a fall-through edge into `to`
    pub fn jump(&mut self, to: usize) {
        let c = self.cur;
        self.edge(c, to, None);
    }
    /// a fresh block that nothing flows into: code after `return`
    pub fn unreachable(&mut self) {
        let b = self.blk();
        self.cur = b;
    }
    pub fn at(&self, line: u32, s: usize, e: usize) -> At {
        At { line, s: s as u32, e: e as u32 }
    }
    pub fn declare(&mut self, name: &str, ty: Ty, arr: i64, line: u32) -> V {
        let v = self.cfg.vars.len();
        self.cfg.vars.push(VarInfo { name: name.to_string(), ty, param: None, arr, global: false, temp: false, base: None, line, ext: false });
        if let Some(s) = self.scopes.last_mut() {
            s.insert(name.to_string(), v);
        }
        v
    }
    pub fn tmp(&mut self, ty: Ty, line: u32) -> V {
        let v = self.cfg.vars.len();
        self.cfg.vars.push(VarInfo { name: format!("t{v}"), ty, param: None, arr: -1, global: false, temp: true, base: None, line, ext: false });
        v
    }
    pub fn lookup(&self, name: &str) -> Option<V> {
        self.scopes.iter().rev().find_map(|s| s.get(name).copied())
    }
    /// a variable by name; an unknown name becomes a global of the type the file declares for it, or of unknown type
    pub fn var(&mut self, name: &str, line: u32) -> V {
        if let Some(v) = self.lookup(name) {
            return v;
        }
        let ty = self.facts.globals.get(name).copied().unwrap_or(Ty::UNK);
        let v = self.cfg.vars.len();
        self.cfg.vars.push(VarInfo { name: name.to_string(), ty, param: None, arr: -1, global: true, temp: false, base: None, line, ext: false });
        self.scopes[0].insert(name.to_string(), v);
        v
    }
    /// the pseudo variable for `base.field`: one per path inside a function
    pub fn field_var(&mut self, path: &str, base: Option<V>, field: &str, line: u32) -> V {
        if let Some(v) = self.fields.get(path) {
            return *v;
        }
        let ty = self.facts.fields.get(field).copied().unwrap_or(Ty::UNK);
        let v = self.cfg.vars.len();
        self.cfg.vars.push(VarInfo { name: path.to_string(), ty, param: None, arr: -1, global: false, temp: false, base, line, ext: false });
        self.fields.insert(path.to_string(), v);
        v
    }
    pub fn site(&mut self) -> u16 {
        let s = self.cfg.nsites;
        self.cfg.nsites += 1;
        s.min(u16::MAX as usize - 1) as u16
    }
    pub fn finish(mut self, end: u32) -> Cfg {
        self.cfg.end = end;
        for (from, label) in std::mem::take(&mut self.gotos) {
            if let Some(&to) = self.labels.get(&label) {
                self.edge(from, to, None);
            }
        }
        self.cfg
    }
}
