// expect: none
use std::fs;
pub fn show() -> String {
    let p = std::env::args().nth(1).unwrap();
    let f = std::path::Path::new(&p).file_name().unwrap();
    fs::read_to_string(f).unwrap()
}
