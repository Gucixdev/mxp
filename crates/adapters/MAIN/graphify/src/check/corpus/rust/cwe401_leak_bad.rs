// expect: mem-leak
pub unsafe fn f(n: usize) -> u8 {
    let p = libc::malloc(8) as *mut u8;
    if p.is_null() {
        return 0;
    }
    *p = 1;
    if n > 3 {
        return 2;
    }
    libc::free(p as *mut libc::c_void);
    0
}
