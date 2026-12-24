// expect: none
use std::process::Command;
pub fn run() {
    let user = std::env::args().nth(1).unwrap();
    Command::new("ls").arg(user).status().unwrap();
}
