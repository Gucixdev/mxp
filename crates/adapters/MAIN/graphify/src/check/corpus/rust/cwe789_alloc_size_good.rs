// expect: none
pub fn make() -> Vec<u8> {
    let n: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    Vec::with_capacity(n.min(4096))
}
