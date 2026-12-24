// expect: int-underflow
pub fn tail(buf: &[u8]) -> usize {
    let k: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let n = buf.len() - k;
    n
}
