//! Shared helpers of the three lowerings (C and C++, Rust, Go): node text, literals, named limits, type names.

use tree_sitter::Node;

use super::ir::*;

pub fn text<'a>(src: &'a str, n: Node) -> &'a str {
    src.get(n.start_byte()..n.end_byte()).unwrap_or("")
}

pub fn line(n: Node) -> u32 {
    n.start_position().row as u32 + 1
}

pub fn at(n: Node) -> At {
    At { line: line(n), s: n.start_byte() as u32, e: n.end_byte() as u32 }
}

/// integer literal text to value and the suffix letters; None for floats
pub fn parse_int(t: &str) -> Option<(i128, String)> {
    // the C grammar folds a leading sign into the number literal
    if let Some(r) = t.strip_prefix('-') {
        return parse_int(r).map(|(v, s)| (-v, s));
    }
    if let Some(r) = t.strip_prefix('+') {
        return parse_int(r);
    }
    let t = t.replace('_', "");
    let (body, radix) = if let Some(r) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        (r.to_string(), 16)
    } else if let Some(r) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        (r.to_string(), 2)
    } else if let Some(r) = t.strip_prefix("0o") {
        (r.to_string(), 8)
    } else if t.len() > 1 && t.starts_with('0') && t[1..].starts_with(|c: char| c.is_ascii_digit()) && t.chars().all(|c| c.is_ascii_digit() || matches!(c, 'u' | 'U' | 'l' | 'L')) {
        (t[1..].to_string(), 8)
    } else {
        (t.clone(), 10)
    };
    let digits: String = body.chars().take_while(|c| c.is_digit(radix)).collect();
    let suffix: String = body[digits.len()..].to_string();
    if digits.is_empty() {
        return None;
    }
    if radix == 10 && (suffix.starts_with('.') || suffix.starts_with('e') || suffix.starts_with('E') || suffix.starts_with('f')) {
        return None;
    }
    let v = i128::from_str_radix(&digits, radix).ok()?;
    Some((v, suffix))
}

/// INT_MAX, u32::MAX, math.MaxInt64 ...: a limit written by name
pub fn limit(name: &str) -> Option<(i128, Ty)> {
    let s = |b: u8| Ty::int(b, true);
    let u = |b: u8| Ty::int(b, false);
    Some(match name {
        "INT_MAX" | "INT32_MAX" | "i32::MAX" | "math.MaxInt32" | "Integer.MAX_VALUE" | "int.MaxValue" => (i32::MAX as i128, s(32)),
        "INT_MIN" | "INT32_MIN" | "i32::MIN" | "math.MinInt32" | "Integer.MIN_VALUE" | "int.MinValue" => (i32::MIN as i128, s(32)),
        "UINT_MAX" | "UINT32_MAX" | "u32::MAX" | "math.MaxUint32" => (u32::MAX as i128, u(32)),
        "LONG_MAX" | "LLONG_MAX" | "INT64_MAX" | "i64::MAX" | "math.MaxInt64" | "Long.MAX_VALUE" | "isize::MAX" | "math.MaxInt" => (i64::MAX as i128, s(64)),
        "LONG_MIN" | "LLONG_MIN" | "INT64_MIN" | "i64::MIN" | "math.MinInt64" | "Long.MIN_VALUE" | "isize::MIN" | "math.MinInt" => (i64::MIN as i128, s(64)),
        "ULONG_MAX" | "ULLONG_MAX" | "UINT64_MAX" | "SIZE_MAX" | "u64::MAX" | "usize::MAX" | "math.MaxUint64" | "math.MaxUint" => (u64::MAX as i128, u(64)),
        "SHRT_MAX" | "INT16_MAX" | "i16::MAX" | "math.MaxInt16" => (i16::MAX as i128, s(16)),
        "SHRT_MIN" | "INT16_MIN" | "i16::MIN" | "math.MinInt16" => (i16::MIN as i128, s(16)),
        "USHRT_MAX" | "UINT16_MAX" | "u16::MAX" | "math.MaxUint16" => (u16::MAX as i128, u(16)),
        "CHAR_MAX" | "SCHAR_MAX" | "INT8_MAX" | "i8::MAX" | "math.MaxInt8" => (i8::MAX as i128, s(8)),
        "CHAR_MIN" | "SCHAR_MIN" | "INT8_MIN" | "i8::MIN" | "math.MinInt8" => (i8::MIN as i128, s(8)),
        "UCHAR_MAX" | "UINT8_MAX" | "u8::MAX" | "math.MaxUint8" => (u8::MAX as i128, u(8)),
        "RAND_MAX" => (i32::MAX as i128, s(32)),
        "CHAR_BIT" => (8, s(32)),
        "EOF" => (-1, s(32)),
        "u32::MIN" | "u64::MIN" | "usize::MIN" | "u8::MIN" | "u16::MIN" => (0, Ty::LIT),
        _ => return None,
    })
}

/// the type a Rust or Go primitive type name stands for
pub fn prim(name: &str) -> Option<Ty> {
    Some(match name {
        "i8" | "int8" => Ty::int(8, true),
        "i16" | "int16" => Ty::int(16, true),
        "i32" | "int32" | "rune" => Ty::int(32, true),
        "i64" | "int64" | "isize" | "int" => Ty::int(64, true),
        "u8" | "uint8" | "byte" => Ty::int(8, false),
        "u16" | "uint16" => Ty::int(16, false),
        "u32" | "uint32" => Ty::int(32, false),
        "u64" | "uint64" | "usize" | "uint" | "uintptr" => Ty::int(64, false),
        "bool" => Ty::int(8, false),
        _ => return None,
    })
}

/// simple dotted or scoped path as written: no calls, brackets or spaces
pub fn simple_path(t: &str) -> bool {
    !t.is_empty() && t.len() < 80 && t.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | ':' | '-' | '>' | '*' | '&'))
}
