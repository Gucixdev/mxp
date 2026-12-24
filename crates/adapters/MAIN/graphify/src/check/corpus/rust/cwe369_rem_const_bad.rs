// expect: div-zero
pub fn wrap() -> u32 {
    let m: u32 = 0;
    17 % m
}
