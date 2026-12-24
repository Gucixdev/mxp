// expect: div-zero
pub fn share() -> u32 {
    let d: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    100 / d
}
