// expect: int-trunc
pub fn narrow() -> u32 {
    let n: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    n as u32
}
