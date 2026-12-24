// expect: none
pub fn narrow() -> u8 {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    if n > 255 {
        return 0;
    }
    n as u8
}
