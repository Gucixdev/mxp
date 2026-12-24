// expect: int-overflow
pub fn bytes() -> u32 {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    let k = n * 1000;
    k
}
