//! A TCP server on this computer, for tests of streams with a `tcp://`
//! address.

use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;

/// Sends the contents of `file` to each client that connects, then closes the
/// connection. Returns the address of the server.
///
/// # Panics
///
/// Panics if the file cannot be read, or if the server cannot start.
pub fn serve(file: PathBuf) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = listener.local_addr().unwrap();
    let bytes = std::sync::Arc::new(std::fs::read(file).unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let bytes = std::sync::Arc::clone(&bytes);
            // Whoever stops reading partway just goes.
            std::thread::spawn(move || stream.write_all(&bytes));
        }
    });
    at
}
