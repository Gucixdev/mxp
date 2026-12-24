// expect: none
pub fn pick(buf: &[u8]) -> u8 {
    let n: i32 = std::env::args().nth(1).unwrap().parse().unwrap();
    if n < 0 {
        return 0;
    }
    buf[n as usize]
}
