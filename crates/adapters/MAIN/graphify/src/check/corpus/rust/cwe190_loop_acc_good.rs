// expect: none
pub fn sum() -> u32 {
    let mut s: u32 = 0;
    for i in 0..100u32 {
        s += i;
    }
    s
}
