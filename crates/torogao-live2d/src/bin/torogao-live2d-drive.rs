//! torogao-live2d-drive: the param-inject/1 WebSocket
//! endpoint for torogao-live2d (spec of record: hatch
//! `~/workspace/extraction-creation-skills-20261206/c6/schema/param-inject-1.md`).
//!
//! A thin tungstenite shell over `torogao_live2d::drive`:
//! connections are served one at a time on localhost, each
//! text frame goes to the transport-agnostic core with the
//! host clock, and the core's response frame goes back.
//! Consent is the operator allowlist: only plugins named
//! with `--allow` can obtain a token, with exactly the
//! capabilities named there.
//!
//! Usage:
//!   torogao-live2d-drive [--port 8001]
//!       --allow PluginName=capability[,capability...]...
//!
//! Capabilities: create_parameters, inject_parameters,
//! subscribe_events. With no `--allow`, every token request
//! is refused — issuance never happens silently.

use std::net::TcpListener;
use std::time::{SystemTime, UNIX_EPOCH};

use torogao_live2d::drive::{Drive, Session, DEFAULT_PORT};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut port = DEFAULT_PORT;
    let mut drive = Drive::new();
    let mut at = 0;
    while at < args.len() {
        match args[at].as_str() {
            "--port" => {
                at += 1;
                match args.get(at).and_then(|value| value.parse::<u16>().ok()) {
                    Some(parsed) => port = parsed,
                    None => {
                        eprintln!("torogao-live2d-drive: --port needs a port number");
                        std::process::exit(2);
                    }
                }
            }
            "--allow" => {
                at += 1;
                let Some(spec) = args.get(at) else {
                    eprintln!(
                        "torogao-live2d-drive: --allow needs PluginName=capability[,capability...]"
                    );
                    std::process::exit(2);
                };
                let Some((name, caps)) = spec.split_once('=') else {
                    eprintln!("torogao-live2d-drive: --allow '{spec}' is not Name=cap,...");
                    std::process::exit(2);
                };
                let caps: Vec<&str> = caps.split(',').filter(|cap| !cap.is_empty()).collect();
                drive.allow_plugin(name, &caps);
            }
            other => {
                eprintln!("torogao-live2d-drive: unknown argument '{other}'");
                std::process::exit(2);
            }
        }
        at += 1;
    }
    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("torogao-live2d-drive: cannot bind 127.0.0.1:{port}: {error}");
            std::process::exit(1);
        }
    };
    eprintln!("torogao-live2d-drive: param-inject/1 on ws://127.0.0.1:{port}");
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let Ok(mut socket) = tungstenite::accept(stream) else {
            continue;
        };
        let mut session = Session::new();
        loop {
            match socket.read() {
                Ok(tungstenite::Message::Text(text)) => {
                    let response = drive.handle(&mut session, text.as_str(), now_ms());
                    if socket.send(tungstenite::Message::Text(response.into())).is_err() {
                        break;
                    }
                }
                Ok(tungstenite::Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    }
}
