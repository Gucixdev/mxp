// expect: int-overflow
pub fn sum() -> u8 {
    let mut s: u8 = 0;
    for i in 0..100u8 {
        s += i;
    }
    s
}
