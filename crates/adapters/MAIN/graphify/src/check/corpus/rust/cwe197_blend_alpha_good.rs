// expect: none
pub fn blend(px: &mut [u8], p: [u8; 4]) {
    let a = p[3] as u32;
    if a == 0 {
        return;
    }
    for k in 0..3 {
        px[k] = ((p[k] as u32 * a + px[k] as u32 * (255 - a)) / 255) as u8;
    }
}
