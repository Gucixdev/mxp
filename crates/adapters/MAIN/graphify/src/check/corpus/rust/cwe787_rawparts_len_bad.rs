// expect: taint-size
use std::slice;
pub unsafe fn view(p: *const u8) -> u8 {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let s = slice::from_raw_parts(p, n);
    s[0]
}
