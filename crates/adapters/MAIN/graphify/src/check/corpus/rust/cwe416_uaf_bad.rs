// expect: mem-uaf
pub unsafe fn f() -> u8 {
    let p = libc::malloc(8) as *mut u8;
    if p.is_null() {
        return 0;
    }
    *p = 1;
    libc::free(p as *mut libc::c_void);
    *p
}
