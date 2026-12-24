// expect: int-trunc
pub fn narrow() -> u8 {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    n as u8
}
