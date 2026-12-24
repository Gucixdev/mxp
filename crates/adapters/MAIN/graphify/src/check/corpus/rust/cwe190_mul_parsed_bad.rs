// expect: int-overflow
pub fn bytes() -> u32 {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    n * 4096
}
