//! A minimal stdio client for an ardor server — the driving
//! half of the DESIGN §7 registry integration on the NSFW side
//! of the lane line.
//!
//! The sprite-motion manifest type lives in
//! `sprite_motion_core::registration`; this module carries it
//! into a running ardor over that server's own MCP surface
//! (modern era only: `server/discover`, protocol 2026-07-28,
//! `_meta` on every request) and reads it back, so a
//! registration is proven against the store's own read path
//! rather than trusted from the emitter. The client is
//! deliberately small: one child process, newline-delimited
//! JSON-RPC, responses correlated by id, every wait bounded.
//!
//! Ardor has no profile concept — the full surface is always
//! served — and its store root is the server home, selected
//! with the server's own `--home` flag.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use sprite_motion_core::json::{self, Value};
use sprite_motion_core::registration::Registration;

/// Bound on one response wait. An ardor call that cannot
/// answer in this window is a failed call, never a hang.
const RESPONSE_WAIT: Duration = Duration::from_secs(60);

/// One live ardor session over stdio.
pub struct ArdorClient {
    child: Child,
    stdin: ChildStdin,
    lines: mpsc::Receiver<String>,
    next_id: i64,
}

fn obj(fields: Vec<(&str, Value)>) -> Value {
    Value::Obj(
        fields
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect(),
    )
}

fn meta() -> Value {
    obj(vec![
        (
            "io.modelcontextprotocol/protocolVersion",
            Value::Str("2026-07-28".into()),
        ),
        (
            "io.modelcontextprotocol/clientInfo",
            obj(vec![
                ("name", Value::Str("torogao-sprite-motion-cli".into())),
                ("version", Value::Str("0".into())),
            ]),
        ),
        ("io.modelcontextprotocol/clientCapabilities", obj(vec![])),
    ])
}

impl ArdorClient {
    /// Spawn `bin` as an ardor server, rooted at `home` when
    /// given (the server's own home resolution otherwise), and
    /// open the session with `server/discover`.
    ///
    /// # Errors
    ///
    /// The spawn failed, the child's stdio was unavailable, or
    /// the discovery request went unanswered.
    pub fn spawn(bin: &str, home: Option<&str>) -> Result<Self, String> {
        let mut command = Command::new(bin);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(dir) = home {
            command.arg("--home").arg(dir);
        }
        let mut child = command
            .spawn()
            .map_err(|e| format!("spawn ardor {bin}: {e}"))?;
        let stdin = child.stdin.take().ok_or("ardor stdin unavailable")?;
        let stdout = child.stdout.take().ok_or("ardor stdout unavailable")?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        });
        let mut client = ArdorClient {
            child,
            stdin,
            lines: rx,
            next_id: 0,
        };
        client.request("server/discover", obj(vec![]))?;
        Ok(client)
    }

    /// One JSON-RPC request; returns the `result` value.
    // Request ids are small sequential integers, exactly
    // representable in f64; the casts below are lossless by
    // construction.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    fn request(&mut self, method: &str, mut params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        if let Value::Obj(fields) = &mut params {
            fields.push(("_meta".to_string(), meta()));
        }
        let text = json::write_compact(&obj(vec![
            ("jsonrpc", Value::Str("2.0".into())),
            ("id", Value::Num(id as f64)),
            ("method", Value::Str(method.into())),
            ("params", params),
        ]));
        writeln!(self.stdin, "{text}").map_err(|e| format!("write to ardor: {e}"))?;
        self.stdin
            .flush()
            .map_err(|e| format!("flush to ardor: {e}"))?;
        loop {
            let line = self
                .lines
                .recv_timeout(RESPONSE_WAIT)
                .map_err(|_| format!("ardor did not answer {method} within {RESPONSE_WAIT:?}"))?;
            let response = json::parse(&line).map_err(|e| format!("ardor response: {e}"))?;
            if response.get("id").and_then(|v| match v {
                Value::Num(n) => Some(*n as i64),
                _ => None,
            }) != Some(id)
            {
                continue;
            }
            if let Some(error) = response.get("error") {
                return Err(format!(
                    "ardor {method} failed: {}",
                    json::write_compact(error)
                ));
            }
            return Ok(response.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    /// Call one tool; the tool's JSON body (its first text
    /// content, parsed). A tool-level refusal is an `Err`
    /// carrying the server's own error text, so callers can
    /// match its typed code (`lane_mismatch`, `conflict`, ...).
    ///
    /// # Errors
    ///
    /// The request failed, the response carried no text
    /// content, or the tool itself refused (the `Err` is the
    /// server's refusal text).
    pub fn call_tool(&mut self, name: &str, args: Value) -> Result<Value, String> {
        let result = self.request(
            "tools/call",
            obj(vec![("name", Value::Str(name.into())), ("arguments", args)]),
        )?;
        let text = result
            .get("content")
            .and_then(Value::as_arr)
            .and_then(|items| items.first())
            .and_then(|item| item.get("text"))
            .and_then(Value::as_str)
            .ok_or_else(|| format!("ardor {name}: response carries no text content"))?
            .to_string();
        let body = json::parse(&text).map_err(|e| format!("ardor {name} body: {e}"))?;
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(text);
        }
        Ok(body)
    }

    /// `sprite_register`: persist `registration` on the spine
    /// of `project`. Ardor's gate carries the lane stamp
    /// itself (the record is born `candidate` under the
    /// `ntranch` origin), so no envelope is supplied.
    ///
    /// # Errors
    ///
    /// The store refused the registration; the `Err` carries
    /// its typed code (`lane_mismatch`, `unknown_character`,
    /// `conflict`, `invalid_record`, ...).
    pub fn register(
        &mut self,
        project: &str,
        registration: &Registration,
    ) -> Result<Value, String> {
        self.call_tool(
            "sprite_register",
            obj(vec![
                ("project", Value::Str(project.into())),
                ("manifest", registration.to_value()),
            ]),
        )
    }

    /// `sprite_get`: read one character's registration back
    /// from the spine and validate it into the manifest
    /// type — the store's own read path, not the emitter's copy.
    ///
    /// # Errors
    ///
    /// No registration is stored for the character, or the
    /// stored manifest fails the manifest type's validation.
    pub fn get(&mut self, project: &str, character_id: &str) -> Result<Registration, String> {
        let body = self.call_tool(
            "sprite_get",
            obj(vec![
                ("project", Value::Str(project.into())),
                ("character_id", Value::Str(character_id.into())),
            ]),
        )?;
        let manifest = body
            .get("manifest")
            .ok_or("sprite_get: body carries no manifest")?;
        Registration::from_value(manifest).map_err(|e| format!("stored manifest: {e}"))
    }
}

impl Drop for ArdorClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
