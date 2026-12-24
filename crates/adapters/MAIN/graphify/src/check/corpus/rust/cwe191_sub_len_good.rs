// expect: none
pub fn tail(buf: &[u8]) -> usize {
    let k: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    if k > buf.len() {
        return 0;
    }
    buf.len() - k
}
