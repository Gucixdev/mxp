//! Calls that tools make to other tools through the gateway: who is calling whom right now.
//!
//! A trusted server reaches the gateway with its own token (`MXP_TOKEN` carries its name), so every such call has a
//! caller. While the call runs it is an edge caller -> target. A new edge is refused when it would call the
//! caller's own server, close a loop (the target is already calling the caller, directly or through others) or
//! make a chain longer than `MAX_DEPTH`. Servers, not single calls, are the nodes: two scripts in one server that
//! call each other's server at the same time can be refused too, which is the price of not tracking call ids.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

pub const MAX_DEPTH: usize = 4;

#[derive(Default, Debug)]
pub struct Chain(Mutex<HashMap<(String, String), usize>>);

/// An edge in flight; it ends when this is dropped.
#[derive(Debug)]
pub struct Edge<'a> {
    chain: &'a Chain,
    key: (String, String),
}

impl Chain {
    pub fn enter(&self, from: &str, to: &str) -> Result<Edge<'_>, String> {
        if from == to {
            return Err(format!("{from} is calling its own tool through the gateway: call it directly"));
        }
        let mut m = self.0.lock().unwrap();
        if reaches(&m, to, from) {
            return Err(format!("loop: {to} is already calling {from}, so {from} may not call {to} now"));
        }
        if depth_to(&m, from, &mut HashSet::new()) + 1 > MAX_DEPTH {
            return Err(format!("calls nested too deep: {from} would be {} levels down, at most {MAX_DEPTH}", MAX_DEPTH + 1));
        }
        let key = (from.to_string(), to.to_string());
        *m.entry(key.clone()).or_insert(0) += 1;
        Ok(Edge { chain: self, key })
    }
}

type Edges = HashMap<(String, String), usize>;

/// Is there a path `a` -> ... -> `b` in the calls in flight?
fn reaches(m: &Edges, a: &str, b: &str) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![a];
    while let Some(x) = todo.pop() {
        if x == b {
            return true;
        }
        if seen.insert(x) {
            todo.extend(m.keys().filter(|(f, _)| f == x).map(|(_, t)| t.as_str()));
        }
    }
    false
}

/// Edges in the longest chain that ends at `x`.
fn depth_to<'a>(m: &'a Edges, x: &'a str, seen: &mut HashSet<&'a str>) -> usize {
    if !seen.insert(x) {
        return 0;
    }
    let d = m.keys().filter(|(_, t)| t == x).map(|(f, _)| 1 + depth_to(m, f, seen)).max().unwrap_or(0);
    seen.remove(x);
    d
}

impl Drop for Edge<'_> {
    fn drop(&mut self) {
        let mut m = self.chain.0.lock().unwrap();
        if let Some(n) = m.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_may_not_call_itself() {
        let c = Chain::default();
        assert!(c.enter("codemode", "codemode").unwrap_err().contains("own"));
    }

    #[test]
    fn a_call_back_is_refused_while_the_first_runs_and_allowed_after() {
        let c = Chain::default();
        let e = c.enter("codemode", "graphify").unwrap();
        let err = c.enter("graphify", "codemode").unwrap_err();
        assert!(err.contains("loop"), "{err}");
        drop(e);
        assert!(c.enter("graphify", "codemode").is_ok());
    }

    #[test]
    fn a_loop_through_a_third_server_is_refused() {
        let c = Chain::default();
        let _a = c.enter("a", "b").unwrap();
        let _b = c.enter("b", "c").unwrap();
        assert!(c.enter("c", "a").unwrap_err().contains("loop"));
    }

    #[test]
    fn four_nested_calls_pass_and_the_fifth_is_refused() {
        let c = Chain::default();
        let _e: Vec<_> = [("a", "b"), ("b", "c"), ("c", "d"), ("d", "e")].iter().map(|(f, t)| c.enter(f, t).unwrap()).collect();
        let err = c.enter("e", "f").unwrap_err();
        assert!(err.contains("deep"), "{err}");
    }

    #[test]
    fn two_calls_on_one_edge_both_have_to_end() {
        let c = Chain::default();
        let one = c.enter("a", "b").unwrap();
        let two = c.enter("a", "b").unwrap();
        drop(one);
        assert!(c.enter("b", "a").is_err());
        drop(two);
        assert!(c.enter("b", "a").is_ok());
    }

    #[test]
    fn unrelated_servers_do_not_block_each_other() {
        let c = Chain::default();
        let _x = c.enter("a", "b").unwrap();
        assert!(c.enter("c", "d").is_ok());
        assert!(c.enter("c", "b").is_ok());
    }
}
