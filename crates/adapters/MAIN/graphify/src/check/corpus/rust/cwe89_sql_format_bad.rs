// expect: taint-sql
pub fn find(conn: &Conn) {
    let name = std::env::args().nth(1).unwrap();
    let q = format!("SELECT * FROM t WHERE n = '{}'", name);
    conn.execute(&q, []).unwrap();
}
