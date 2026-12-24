// expect: mem-double-free
pub unsafe fn f() {
    let p = libc::malloc(8);
    if p.is_null() {
        return;
    }
    libc::free(p);
    libc::free(p);
}
