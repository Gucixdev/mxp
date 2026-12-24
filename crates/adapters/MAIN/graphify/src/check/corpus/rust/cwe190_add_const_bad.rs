// expect: int-overflow
pub fn total() -> u32 {
    let a: u32 = 4_000_000_000;
    let b: u32 = 500_000_000;
    a + b
}
