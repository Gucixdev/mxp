// expect: int-sign
pub fn pick(buf: &[u8]) -> u8 {
    let n: i32 = std::env::args().nth(1).unwrap().parse().unwrap();
    let i = n as usize;
    buf[i]
}
