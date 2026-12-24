// expect: int-underflow
pub fn gap() -> usize {
    let a: usize = std::env::args().nth(1).unwrap().parse().unwrap();
    let b: usize = std::env::args().nth(2).unwrap().parse().unwrap();
    a - b
}
