// expect: idx-oob
pub fn fill() -> u8 {
    let mut buf = [0u8; 8];
    for i in 0..=8usize {
        buf[i] = 1;
    }
    buf[0]
}
