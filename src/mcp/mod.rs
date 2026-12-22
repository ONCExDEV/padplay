//! MCP-server (`padplay --mcp`): een AI, ook een die op je eigen computer draait, kan hiermee alles
//! in PadPlay zien en doen, in een eigen kopie van je gegevens (zie `env`).
//!
//! Praat via standaard in- en uitvoer, één JSON-bericht per regel. Zowel de nieuwe afspraak zonder
//! sessie (2026-07-28) als de oudere met `initialize` werken.

mod covers;
mod data;
pub mod env;
mod friendly;
pub mod gifts;
mod guide;
mod jobs;
mod lights;
mod music;
mod tools;
mod window;

use crate::util;
use crossbeam_channel::unbounded;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MODERN: &str = "2026-07-28";
const LEGACY: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const VERSION_KEY: &str = "io.modelcontextprotocol/protocolVersion";
const UNSUPPORTED: i64 = -32022;

/// Vrije plek voor een bestand dat de AI voor de gebruiker maakt.
pub fn free_export(name: &str) -> PathBuf {
    let dir = util::data_dir().join(env::EXPORT);
    let _ = std::fs::create_dir_all(&dir);
    let name = crate::ui::safe_file_name(name);
    let (stem, ext) = name.rsplit_once('.').map_or((name.as_str(), String::new()), |(a, b)| (a, format!(".{b}")));
    (1..).map(|i| dir.join(if i == 1 { name.clone() } else { format!("{stem} ({i}){ext}") })).find(|p| !p.exists()).expect("er is altijd een vrije naam")
}

/// De server draaien tot de ander ophoudt. Geeft de afsluitcode.
pub fn serve(args: &[String]) -> i32 {
    let user = util::data_dir();
    let env = match env::Env::new(user) {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprintln!("PadPlay: {e:#}");
            return 1;
        }
    };
    // Vanaf hier wijst alles in PadPlay naar de map van de AI.
    util::enter_ai_home(env.root.clone());
    let state = Arc::new(tools::State::new(env.clone(), !args.iter().any(|a| a == "--no-pictures")));
    let starter = state.clone();
    std::thread::spawn(move || {
        if window::someone_else_has_it() {
            starter.env.skip_sync();
        } else {
            starter.env.sync();
        }
    });

    let out = Arc::new(Mutex::new(std::io::stdout()));
    let send = move |v: Value| {
        let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
        let _ = writeln!(o, "{v}").and_then(|_| o.flush());
    };
    // Gereedschap draait om de beurt op een eigen thread, zodat vragen als `ping` niet wachten.
    let cancelled: Arc<Mutex<HashSet<String>>> = Arc::default();
    let (tx, rx) = unbounded::<(Value, bool, Value)>();
    let worker = {
        let (state, send, cancelled) = (state.clone(), send.clone(), cancelled.clone());
        std::thread::spawn(move || {
            for (id, modern, params) in rx {
                let gone = |id: &Value| cancelled.lock().unwrap_or_else(|e| e.into_inner()).remove(&id.to_string());
                if gone(&id) {
                    continue;
                }
                let r = tools::call(&state, &params);
                if !gone(&id) {
                    send(match r {
                        Ok(v) => reply(id, finish(v, modern, false)),
                        Err((code, text)) => error(id, code, &text, None),
                    });
                }
            }
        })
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    let mut line = Vec::new();
    loop {
        line.clear();
        match lines.read_until(b'\n', &mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let Ok(msg) = serde_json::from_slice::<Value>(&line) else {
            send(error(Value::Null, -32700, "invalid JSON", None));
            continue;
        };
        match handle(&msg) {
            Next::Nothing => {}
            Next::Send(v) => send(v),
            Next::Call(id, modern, params) => {
                let _ = tx.send((id, modern, params));
            }
            Next::Cancel(id) => {
                cancelled.lock().unwrap_or_else(|e| e.into_inner()).insert(id.to_string());
            }
        }
    }
    // De ander is weg: het laatste antwoord nog even afmaken, dan het venster dicht en stoppen.
    drop(tx);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !worker.is_finished() && std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    state.stop();
    0
}

#[derive(Debug, PartialEq)]
enum Next {
    Nothing,
    Send(Value),
    Call(Value, bool, Value),
    Cancel(Value),
}

fn reply(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Value, code: i64, message: &str, data: Option<Value>) -> Value {
    let mut e = json!({"code": code, "message": message});
    if let Some(d) = data {
        e["data"] = d;
    }
    json!({"jsonrpc": "2.0", "id": id, "error": e})
}

/// Wat de nieuwe afspraak bij elk antwoord wil hebben.
fn finish(mut result: Value, modern: bool, list: bool) -> Value {
    if modern {
        result["resultType"] = json!("complete");
        if list {
            result["ttlMs"] = json!(3_600_000);
            result["cacheScope"] = json!("public");
        }
    }
    result
}

fn handle(msg: &Value) -> Next {
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // Een antwoord op iets wat wij niet vroegen, of onzin.
        return if msg.get("result").is_some() || msg.get("error").is_some() {
            Next::Nothing
        } else {
            Next::Send(error(msg.get("id").cloned().unwrap_or(Value::Null), -32600, "invalid request", None))
        };
    };
    let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));
    let Some(id) = msg.get("id").filter(|i| !i.is_null()).cloned() else {
        return match (method, params.get("requestId")) {
            ("notifications/cancelled", Some(r)) => Next::Cancel(r.clone()),
            _ => Next::Nothing,
        };
    };
    let asked = params.get("_meta").and_then(|m| m.get(VERSION_KEY)).and_then(Value::as_str);
    if let Some(v) = asked
        && v != MODERN
    {
        return Next::Send(error(id, UNSUPPORTED, "Unsupported protocol version", Some(json!({"supported": [MODERN], "requested": v}))));
    }
    let modern = asked.is_some();
    let info = json!({"name": "padplay", "title": "PadPlay", "version": env!("CARGO_PKG_VERSION")});
    let caps = json!({"tools": {}});
    Next::Send(match method {
        "server/discover" if modern => {
            let r = json!({"supportedVersions": [MODERN], "capabilities": caps, "_meta": {"io.modelcontextprotocol/serverInfo": info}, "instructions": guide::START});
            reply(id, finish(r, true, true))
        }
        "initialize" if !modern => {
            let wanted = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("");
            let v = LEGACY.iter().find(|v| **v == wanted).unwrap_or(&LEGACY[0]);
            reply(id, json!({"protocolVersion": v, "capabilities": caps, "serverInfo": info, "instructions": guide::START}))
        }
        "ping" if !modern => reply(id, json!({})),
        "tools/list" => reply(id, finish(json!({"tools": tools::list()}), modern, true)),
        "tools/call" => return Next::Call(id, modern, params),
        _ => error(id, -32601, &format!("method '{method}' not found"), None),
    })
}

/// Bytes als base64 (voor plaatjes in een antwoord).
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            out.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(msg: Value) -> Value {
        let Next::Send(v) = handle(&msg) else { panic!("geen antwoord") };
        v
    }

    #[test]
    fn old_and_new_clients_both_get_a_fitting_start() {
        let r = sent(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{}}}));
        assert_eq!(r["result"]["protocolVersion"], "2025-06-18");
        assert!(r["result"].get("resultType").is_none());
        let r = sent(json!({"id":2,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}));
        assert_eq!(r["result"]["protocolVersion"], LEGACY[0]);
        let meta = json!({VERSION_KEY: MODERN});
        let r = sent(json!({"id":"a","method":"server/discover","params":{"_meta":meta}}));
        assert_eq!((&r["id"], &r["result"]["resultType"], &r["result"]["supportedVersions"][0]), (&json!("a"), &json!("complete"), &json!(MODERN)));
        let r = sent(json!({"id":3,"method":"tools/list","params":{"_meta":meta}}));
        assert!(r["result"]["ttlMs"].is_u64() && r["result"]["tools"].as_array().unwrap().len() > 10);
        let r = sent(json!({"id":4,"method":"tools/list","params":{"_meta":{VERSION_KEY:"2030-01-01"}}}));
        assert_eq!((&r["error"]["code"], &r["error"]["data"]["supported"]), (&json!(UNSUPPORTED), &json!([MODERN])));
        // Zonder `_meta` hoort `server/discover` niet te bestaan: zo ziet een nieuwe client het verschil.
        assert_eq!(sent(json!({"id":5,"method":"server/discover"}))["error"]["code"], -32601);
        assert_eq!(sent(json!({"id":6,"method":"ping"}))["result"], json!({}));
    }

    #[test]
    fn notifications_get_no_answer() {
        assert_eq!(handle(&json!({"method":"notifications/initialized"})), Next::Nothing);
        assert_eq!(handle(&json!({"method":"notifications/cancelled","params":{"requestId":7}})), Next::Cancel(json!(7)));
        assert_eq!(handle(&json!({"id":7,"result":{}})), Next::Nothing);
        assert_eq!(sent(json!({"id":7}))["error"]["code"], -32600);
    }

    #[test]
    fn base64_matches_the_standard() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foobar", "Zm9vYmFy")] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }
}
