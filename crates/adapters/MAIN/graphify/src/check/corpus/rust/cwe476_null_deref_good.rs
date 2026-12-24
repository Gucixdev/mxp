// expect: none
pub unsafe fn f() {
    let p = libc::malloc(8) as *mut u8;
    if p.is_null() {
        return;
    }
    *p = 1;
    libc::free(p as *mut libc::c_void);
}
