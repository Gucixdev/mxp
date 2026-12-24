//! Abstract values: an integer interval, the memory state of a pointer, a taint mask. One `Val` per variable and one
//! `St` per program point. Everything here is a lattice with a join, so the fixpoint in `eng.rs` ends.

use super::ir::Ty;

/// bound used instead of infinity; products of two such bounds still fit in i128
pub const BIG: i128 = 1 << 62;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Iv {
    pub lo: i128,
    pub hi: i128,
}

fn clamp(x: i128) -> i128 {
    x.clamp(-BIG, BIG)
}

/// `a / d` where a bound at +-BIG stands for infinity and stays infinite (its sign follows the divisor)
fn qdiv(a: i128, d: i128) -> i128 {
    if a.abs() >= BIG {
        if (a > 0) == (d > 0) { BIG } else { -BIG }
    } else {
        a / d
    }
}

impl Iv {
    pub const TOP: Iv = Iv { lo: -BIG, hi: BIG };
    pub const BOT: Iv = Iv { lo: 1, hi: 0 };
    pub fn c(x: i128) -> Iv {
        Iv { lo: x, hi: x }
    }
    pub fn new(lo: i128, hi: i128) -> Iv {
        Iv { lo: clamp(lo), hi: clamp(hi) }
    }
    pub fn of(t: Ty) -> Iv {
        t.range().map(|(l, h)| Iv { lo: l, hi: h }).unwrap_or(Iv::TOP)
    }
    pub fn empty(self) -> bool {
        self.lo > self.hi
    }
    pub fn is_const(self) -> bool {
        self.lo == self.hi
    }
    pub fn has(self, x: i128) -> bool {
        self.lo <= x && x <= self.hi
    }
    pub fn within(self, o: Iv) -> bool {
        self.empty() || (o.lo <= self.lo && self.hi <= o.hi)
    }
    pub fn disjoint(self, o: Iv) -> bool {
        self.empty() || o.empty() || self.hi < o.lo || o.hi < self.lo
    }
    pub fn join(self, o: Iv) -> Iv {
        if self.empty() {
            return o;
        }
        if o.empty() {
            return self;
        }
        Iv { lo: self.lo.min(o.lo), hi: self.hi.max(o.hi) }
    }
    pub fn meet(self, o: Iv) -> Iv {
        Iv { lo: self.lo.max(o.lo), hi: self.hi.min(o.hi) }
    }
    /// widening: a bound that moved goes to the bound of the type, so a loop counter reaches its type range in one step
    pub fn widen(self, new: Iv, t: Iv) -> Iv {
        if self.empty() {
            return new;
        }
        if new.empty() {
            return self;
        }
        Iv { lo: if new.lo < self.lo { t.lo.min(new.lo) } else { self.lo }, hi: if new.hi > self.hi { t.hi.max(new.hi) } else { self.hi } }
    }
    pub fn add(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        Iv::new(self.lo + o.lo, self.hi + o.hi)
    }
    pub fn sub(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        Iv::new(self.lo - o.hi, self.hi - o.lo)
    }
    pub fn mul(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        let p = [self.lo * o.lo, self.lo * o.hi, self.hi * o.lo, self.hi * o.hi];
        Iv::new(*p.iter().min().unwrap_or(&0), *p.iter().max().unwrap_or(&0))
    }
    pub fn neg(self) -> Iv {
        if self.empty() {
            return self;
        }
        Iv::new(-self.hi, -self.lo)
    }
    /// truncating division; a divisor that contains 0 is split around it
    pub fn div(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        let mut r = Iv::BOT;
        for d in [Iv { lo: o.lo, hi: o.hi.min(-1) }, Iv { lo: o.lo.max(1), hi: o.hi }] {
            if d.empty() {
                continue;
            }
            let p = [qdiv(self.lo, d.lo), qdiv(self.lo, d.hi), qdiv(self.hi, d.lo), qdiv(self.hi, d.hi)];
            r = r.join(Iv::new(*p.iter().min().unwrap_or(&0), *p.iter().max().unwrap_or(&0)));
        }
        if r.empty() { Iv::TOP } else { r }
    }
    pub fn rem(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        let m = o.lo.abs().max(o.hi.abs());
        if m == 0 {
            return Iv::TOP;
        }
        if self.lo >= 0 { Iv { lo: 0, hi: self.hi.min(m - 1) } } else { Iv::new(-(m - 1).min(self.lo.abs()), (m - 1).min(self.hi.max(0))) }
    }
    pub fn shl(self, k: Iv) -> Iv {
        if self.empty() || k.empty() {
            return Iv::BOT;
        }
        if k.lo < 0 || k.hi > 62 {
            return Iv::TOP;
        }
        self.mul(Iv { lo: 1i128 << k.lo, hi: 1i128 << k.hi })
    }
    pub fn shr(self, k: Iv) -> Iv {
        if self.empty() || k.empty() {
            return Iv::BOT;
        }
        if k.lo < 0 || k.hi > 62 {
            return if self.lo >= 0 { Iv { lo: 0, hi: self.hi } } else { Iv::TOP };
        }
        let lo = if self.lo <= -BIG { -BIG } else if self.lo >= 0 { self.lo >> k.hi } else { self.lo >> k.lo };
        let hi = if self.hi >= BIG { BIG } else if self.hi >= 0 { self.hi >> k.lo } else { self.hi >> k.hi };
        Iv::new(lo, hi)
    }
    pub fn and(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        let (a, b) = (self.lo >= 0, o.lo >= 0);
        match (a, b) {
            (true, true) => Iv { lo: 0, hi: self.hi.min(o.hi) },
            (true, false) => Iv { lo: 0, hi: self.hi },
            (false, true) => Iv { lo: 0, hi: o.hi },
            _ => Iv::TOP,
        }
    }
    /// or and xor of two non-negative values stay below the next power of two
    pub fn orx(self, o: Iv) -> Iv {
        if self.empty() || o.empty() {
            return Iv::BOT;
        }
        if self.lo >= 0 && o.lo >= 0 {
            let m = self.hi.max(o.hi);
            let p = if m <= 0 { 0 } else { (1i128 << (128 - (m as u128).leading_zeros())) - 1 };
            return Iv::new(0, p);
        }
        Iv::TOP
    }
    pub fn show(self) -> String {
        let f = |x: i128| {
            if x >= BIG {
                "inf".to_string()
            } else if x <= -BIG {
                "-inf".to_string()
            } else {
                x.to_string()
            }
        };
        if self.empty() {
            "empty".into()
        } else if self.lo == self.hi {
            format!("[{0},{0}]", f(self.lo))
        } else {
            format!("[{},{}]", f(self.lo), f(self.hi))
        }
    }
}

// pointer state bits
pub const NUL: u8 = 1;
pub const HEAP: u8 = 2;
pub const STACK: u8 = 4;
pub const UNINIT: u8 = 8;
pub const OTHER: u8 = 16;
pub const STATIC: u8 = 32;
/// `Val::tok` of a pointer that may point into several allocations
pub const TOK_MANY: u16 = u16::MAX;

// allocation token status bits
pub const LIVE: u8 = 1;
pub const FREED: u8 = 2;
pub const ESC: u8 = 4;
pub const GONE: u8 = 8;

/// taint mask: bit 63 data from outside, bit 62 a number parsed from outside, bits 0..48 the parameter the value came from
pub const T_DATA: u64 = 1 << 63;
pub const T_NUM: u64 = 1 << 62;
pub const T_EXT: u64 = T_DATA | T_NUM;
/// the taint came through one element of a returned tuple, which the analysis cannot tell from the others
pub const T_PART: u64 = 1 << 61;
pub const T_PARAMS: u64 = (1 << 48) - 1;

#[derive(Clone, PartialEq, Debug)]
pub struct Val {
    pub iv: Iv,
    pub ty: Ty,
    pub mem: u8,
    /// allocation site + 1 of the memory this pointer may point to, 0 when unknown or several
    pub tok: u16,
    pub taint: u64,
    /// line where the taint entered
    pub tl: u32,
    /// size in bytes of the buffer behind a pointer, -1 unknown
    pub size: i64,
    /// line of the last assignment, 0 when paths disagree
    pub def: u32,
    /// line of the last branch that narrowed the interval
    pub guard: u32,
    /// line where arithmetic on this value may have wrapped, 0 none
    pub wrap: u32,
    /// confidence of that wrap
    pub wconf: u8,
    /// known not to be 0, which an interval cannot say
    pub nz: bool,
    /// computed from constants and loop counters alone: no input, parameter or call result went into it
    pub det: bool,
}

impl Val {
    pub fn new(iv: Iv, ty: Ty, mem: u8) -> Val {
        Val { iv, ty, mem, tok: 0, taint: 0, tl: 0, size: -1, def: 0, guard: 0, wrap: 0, wconf: 0, nz: false, det: false }
    }
    pub fn join(&mut self, o: &Val) {
        self.iv = self.iv.join(o.iv);
        self.mem |= o.mem;
        if self.ty != o.ty {
            self.ty = if o.ty.lit { self.ty } else if self.ty.lit { o.ty } else { Ty::UNK };
        }
        if self.tok == 0 {
            self.tok = o.tok;
        } else if o.tok != 0 && o.tok != self.tok {
            self.tok = TOK_MANY;
        }
        self.nz &= o.nz;
        self.det &= o.det;
        self.taint |= o.taint;
        if self.tl == 0 {
            self.tl = o.tl;
        }
        if self.size != o.size {
            self.size = -1;
        }
        if self.def != o.def {
            self.def = 0;
        }
        if self.guard != o.guard {
            self.guard = 0;
        }
        if self.wrap == 0 {
            self.wrap = o.wrap;
            self.wconf = o.wconf;
        }
    }
}

#[derive(Clone, PartialEq, Debug)]
pub struct St {
    pub v: Vec<Val>,
    pub tok: Vec<u8>,
    /// line where each allocation was last freed
    pub tfl: Vec<u32>,
    /// `(a, b)`: the value of variable a is at most the value of variable b, learned from a comparison
    pub le: Vec<(usize, usize)>,
    /// `(t, q)`: when integer t is not 0, pointer q is not NULL (`t = q ? q->len : 0`)
    pub nn: Vec<(usize, usize)>,
}

impl St {
    pub fn join(&mut self, o: &St) {
        // the zero branch of a conditional value says nothing about the pointer, so a relation of the other branch survives
        let zero = |s: &St, t: usize| s.v[t].iv == Iv::c(0);
        let mut nn: Vec<(usize, usize)> = Vec::new();
        for &p in &self.nn {
            if o.nn.contains(&p) || zero(o, p.0) {
                nn.push(p);
            }
        }
        for &p in &o.nn {
            if !nn.contains(&p) && zero(self, p.0) {
                nn.push(p);
            }
        }
        // a new one: one side has the integer at 0 and the pointer NULL, the other side has the pointer set
        let only_null = |s: &St| -> Vec<usize> { (0..s.v.len()).filter(|&q| s.v[q].mem == NUL).collect() };
        for (a, b) in [(&*self, o), (o, &*self)] {
            for q in only_null(a) {
                if b.v[q].mem & NUL == 0 && b.v[q].mem != 0 {
                    for t in 0..a.v.len() {
                        if t != q && zero(a, t) && !zero(b, t) && nn.len() < 16 && !nn.contains(&(t, q)) {
                            nn.push((t, q));
                        }
                    }
                }
            }
        }
        self.nn = nn;
        for (a, b) in self.v.iter_mut().zip(&o.v) {
            a.join(b);
        }
        for (a, b) in self.tok.iter_mut().zip(&o.tok) {
            *a |= *b;
        }
        for (a, b) in self.tfl.iter_mut().zip(&o.tfl) {
            *a = (*a).max(*b);
        }
        self.le.retain(|p| o.le.contains(p));
    }
}
