// expect: none
use std::slice;
pub unsafe fn view(p: *const u8) -> u8 {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    if n > 16 {
        return 0;
    }
    let s = slice::from_raw_parts(p, n);
    s[0]
}
