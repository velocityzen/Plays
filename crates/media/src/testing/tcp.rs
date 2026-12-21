//! A stream at a `tcp://` URL: a network stream that isn't the web.

use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;

/// Send the bytes of `file` to each that connects, from the start, then
/// close: a stream at `tcp://` the address it gives.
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
