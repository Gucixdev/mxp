// expect: none
pub fn rest() -> u32 {
    let have: u32 = 3;
    let want: u32 = 5;
    have.saturating_sub(want)
}
