// expect: none
pub fn share() -> u32 {
    let d: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    if d == 0 {
        return 0;
    }
    100 / d
}
