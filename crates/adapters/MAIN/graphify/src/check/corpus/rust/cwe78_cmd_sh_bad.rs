// expect: taint-command
use std::process::Command;
pub fn run() {
    let user = std::env::args().nth(1).unwrap();
    Command::new("sh").arg("-c").arg(user).status().unwrap();
}
