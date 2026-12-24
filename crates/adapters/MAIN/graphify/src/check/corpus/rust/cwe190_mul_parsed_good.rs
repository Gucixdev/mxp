// expect: none
pub fn bytes() -> Option<u32> {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    n.checked_mul(4096)
}
