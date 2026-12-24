// expect: none
pub fn find(conn: &Conn) {
    let name = std::env::args().nth(1).unwrap();
    conn.execute("SELECT * FROM t WHERE n = ?1", [name]).unwrap();
}
