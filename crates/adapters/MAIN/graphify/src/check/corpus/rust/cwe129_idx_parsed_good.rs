// expect: none
pub fn pick() -> u8 {
    let buf = [0u8; 16];
    let i: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    if i >= 16 {
        return 0;
    }
    buf[i]
}
