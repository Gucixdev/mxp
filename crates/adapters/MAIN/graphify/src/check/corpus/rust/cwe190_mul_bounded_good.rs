// expect: none
pub fn bytes() -> u32 {
    let n: u32 = std::env::args().nth(1).unwrap().parse().unwrap();
    if n > 1000 {
        return 0;
    }
    n * 1000
}
