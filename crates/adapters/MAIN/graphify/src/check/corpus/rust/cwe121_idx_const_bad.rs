// expect: idx-oob
pub fn pick() -> u8 {
    let buf = [0u8; 16];
    buf[16]
}
