// expect: none
pub fn narrow() -> Option<u32> {
    let n: u64 = std::env::args().nth(1).unwrap().parse().unwrap();
    u32::try_from(n).ok()
}
