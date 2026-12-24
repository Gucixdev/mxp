// expect: none
pub fn pick() -> u8 {
    let buf = [0u8; 16];
    buf[15]
}
