// expect: taint-path
use std::fs;
pub fn show() -> String {
    let p = std::env::args().nth(1).unwrap();
    fs::read_to_string(&p).unwrap()
}
