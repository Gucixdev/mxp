// expect: none
pub fn total() -> u64 {
    let a: u32 = 4_000_000_000;
    let b: u32 = 500_000_000;
    a as u64 + b as u64
}
