//! Settings runs in its own short-lived process, so the browser engine it
//! needs (~200 MB) is gone entirely the moment the window closes. The main
//! Lite process never loads it.
//!
//! ```text
//!  main Lite (tray, glow, lyrics, wallpaper)        Settings process (one web window)
//!   bridge::serve ── 127.0.0.1:<port> ◄── one JSON line per question ── bridge::ask
//!                    (answers only callers that send the secret it was started with)
//! ```

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Lite;

#[derive(Serialize, Deserialize)]
struct Ask {
    secret: String,
    cmd: String,
    #[serde(default)]
    args: Value,
}

/// Where the Settings process finds the main one.
#[derive(Clone)]
pub struct Address {
    pub port: u16,
    pub secret: String,
}

/// A secret nobody else on the PC can guess (it only lives in the two processes).
fn new_secret() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    (0..4)
        .map(|i| {
            let mut h = RandomState::new().build_hasher();
            h.write_u64(i);
            h.write_u128(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos())
                    .unwrap_or(0),
            );
            format!("{:016x}", h.finish())
        })
        .collect()
}

/// Starts answering the Settings process. Returns where to reach it.
pub fn serve(lite: Arc<Lite>) -> std::io::Result<Address> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let address = Address {
        port: listener.local_addr()?.port(),
        secret: new_secret(),
    };
    let secret = address.secret.clone();
    std::thread::Builder::new()
        .name("lite-bridge".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                if let Err(e) = answer(&lite, &secret, stream) {
                    tracing::debug!("settings bridge: {e}");
                }
            }
        })?;
    Ok(address)
}

fn answer(lite: &Arc<Lite>, secret: &str, stream: TcpStream) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line)?;
    let ask: Ask = serde_json::from_str(&line).map_err(std::io::Error::other)?;
    if ask.secret != secret {
        return Ok(());
    }
    let reply = crate::handle(lite, &ask.cmd, ask.args);
    let mut out = serde_json::to_vec(&reply).map_err(std::io::Error::other)?;
    out.push(b'\n');
    (&stream).write_all(&out)
}

/// The Settings process asks the main one.
pub fn ask(address: &Address, cmd: &str, args: Value) -> Result<Value, String> {
    let stream = TcpStream::connect(("127.0.0.1", address.port))
        .map_err(|_| "Glowtune Lite isn't running".to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    let mut out = serde_json::to_vec(&Ask {
        secret: address.secret.clone(),
        cmd: cmd.into(),
        args,
    })
    .map_err(|e| e.to_string())?;
    out.push(b'\n');
    (&stream).write_all(&out).map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}
