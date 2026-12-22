//! De MCP-server zoals een AI hem gebruikt: het echte programma, met berichten over stdin en stdout.

use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

struct Ai {
    child: Child,
    to: Option<ChildStdin>,
    from: Receiver<String>,
    n: u64,
}

impl Ai {
    fn start(data: &Path, args: &[&str]) -> Ai {
        let mut child = Command::new(env!("CARGO_BIN_EXE_padplay"))
            .arg("--mcp")
            .args(args)
            .env("PADPLAY_DATA_DIR", data)
            .env("PADPLAY_NO_DEVICE", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (tx, from) = channel();
        let out = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || out.lines().map_while(Result::ok).all(|l| tx.send(l).is_ok()));
        Ai { to: child.stdin.take(), child, from, n: 0 }
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.n += 1;
        let m = json!({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params});
        writeln!(self.to.as_mut().unwrap(), "{m}").unwrap();
        let v: Value = serde_json::from_str(&self.from.recv_timeout(Duration::from_secs(60)).unwrap()).expect("alleen JSON op stdout");
        assert_eq!(v["id"], self.n);
        v
    }

    /// Een oude client: eerst kennismaken.
    fn hello(&mut self) -> Value {
        self.ask("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}))
    }

    fn call(&mut self, name: &str, args: Value) -> (bool, String) {
        let v = self.ask("tools/call", json!({"name": name, "arguments": args}));
        let r = &v["result"];
        let text = r["content"].as_array().unwrap_or_else(|| panic!("{name}: {v}")).iter().filter_map(|c| c["text"].as_str()).collect::<Vec<_>>().join("\n");
        (!r["isError"].as_bool().unwrap_or(false), text)
    }

    fn ok(&mut self, name: &str, args: Value) -> String {
        let (ok, text) = self.call(name, args.clone());
        assert!(ok, "{name} {args}: {text}");
        text
    }

    fn no(&mut self, name: &str, args: Value) -> String {
        let (ok, text) = self.call(name, args.clone());
        assert!(!ok, "{name} {args} had niet mogen lukken: {text}");
        text
    }

    /// De AI gaat weg: de server stopt vanzelf.
    fn leave(mut self) {
        self.to = None;
        for _ in 0..100 {
            if let Some(s) = self.child.try_wait().unwrap() {
                assert!(s.success());
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("de server bleef draaien");
    }
}

impl Drop for Ai {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Acht seconden tikken op 120 bpm.
fn wav(to: &Path) {
    let rate = 44100u32;
    let samples: Vec<i16> = (0..rate * 8)
        .map(|i| {
            let t = i as f32 / rate as f32;
            let beat = t % 0.5;
            ((t * 110.0 * std::f32::consts::TAU).sin() * 0.2 + (beat * 60.0 * std::f32::consts::TAU).sin() * 0.7 * (-beat * 18.0).exp()).mul_add(30000.0, 0.0) as i16
        })
        .collect();
    let size = samples.len() as u32 * 2;
    let mut b = Vec::new();
    b.extend(b"RIFF");
    b.extend((36 + size).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1u8, 0, 1, 0]);
    b.extend(rate.to_le_bytes());
    b.extend((rate * 2).to_le_bytes());
    b.extend([2u8, 0, 16, 0]);
    b.extend(b"data");
    b.extend(size.to_le_bytes());
    b.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    std::fs::write(to, b).unwrap();
}

fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| (e.path().to_path_buf(), (std::fs::read(e.path()).unwrap(), e.metadata().unwrap().modified().unwrap())))
        .collect()
}

/// Gegevens van een gebruiker met één liedje; de map eromheen is van de test.
fn user() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let (data, music) = (tmp.path().join("data"), tmp.path().join("muziek"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&music).unwrap();
    wav(&music.join("Aurora - Night Drive.wav"));
    let song = music.join("Aurora - Night Drive.wav");
    let m = std::fs::metadata(&song).unwrap();
    let mtime = m.modified().unwrap().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let track = json!({"path": song, "title": "Night Drive", "artist": "Aurora", "duration": 8.0, "size": m.len(), "mtime": mtime});
    std::fs::write(data.join("config.json"), "{}").unwrap();
    std::fs::write(data.join("library.json"), json!({"folders": [music], "tracks": [track]}).to_string()).unwrap();
    (tmp, data, music)
}

#[test]
fn an_ai_can_make_everything_without_touching_the_users_folder() {
    let (tmp, data, music) = user();
    let before = (snapshot(&data), snapshot(&music));
    let mut ai = Ai::start(&data, &[]);
    let hi = ai.hello();
    assert_eq!(hi["result"]["protocolVersion"], "2025-06-18");
    assert!(ai.ok("find_songs", json!({})).contains("Night Drive"));
    ai.ok("new_cover", json!({"song": "night drive", "name": "Van de AI", "mood": "Party"}));
    ai.ok("save_light", json!({"name": "Ring", "layers": [{"shape": "Ripple", "color": "#ff0080"}]}));
    ai.ok("edit_cover", json!({"song": "night drive", "actions": [{"do": "light", "pads": "all", "light": "own:Ring"}]}));
    assert!(ai.ok("preview_cover", json!({"song": "night drive"})).contains("Measured"));
    ai.ok("edit_session", json!({"session": "Beat", "actions": [{"do": "beat", "track": "Drums", "bars": 2, "steps": {"kick": "x...x...x...x..."}}]}));
    ai.ok("export", json!({"what": "session_audio", "session": "Beat"}));
    ai.ok("samples", json!({"action": "set_pad", "board": "Bord", "song": "night drive", "pad": "r8c1", "start": 0, "end": 1}));
    ai.ok("change_data", json!({"what": "config", "edits": [{"op": "set", "path": "/show/intensity", "value": 0.5}]}));
    for x in [json!({"what": "light", "light": "own:Ring"}), json!({"what": "cover", "song": "night drive"}), json!({"what": "session", "session": "Beat"}), json!({"what": "board", "board": "Bord"})]
    {
        ai.ok("share", x);
    }
    ai.ok("manage_covers", json!({"song": "night drive", "action": "delete", "cover": "Van de AI"}));
    ai.ok("undo", json!({}));
    assert!(ai.ok("get_song", json!({"song": "night drive"})).contains("Van de AI"));
    ai.ok("delete_light", json!({"light": "own:Ring"}));
    ai.leave();
    assert!(before == (snapshot(&data), snapshot(&music)), "de map van de gebruiker is veranderd");
    // Alles staat in één map ernaast, en nergens anders.
    let names: Vec<String> = std::fs::read_dir(tmp.path()).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert_eq!(std::fs::read_dir(tmp.path().join("data-ai/voor-jou")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == "van-ai")).count(), 4);
}

#[test]
fn an_ai_cannot_get_out_of_its_folder() {
    let (tmp, data, _) = user();
    let mut ai = Ai::start(&data, &[]);
    ai.hello();
    ai.ok("find_songs", json!({}));
    ai.ok("edit_session", json!({"session": "Beat", "actions": []}));
    let set = |path: &str, value: Value| json!([{"op": "set", "path": path, "value": value}]);
    ai.no("change_data", json!({"what": "config", "edits": set("/backup_dir", json!("C:/"))}));
    ai.no("change_data", json!({"what": "config", "edits": set("", json!({"backup_dir": "C:/"}))}));
    ai.no("change_data", json!({"what": "session", "id": "Beat", "edits": set("/name", json!("\\\\server\\share"))}));
    ai.no("read_data", json!({"what": "session", "id": "../config"}));
    ai.no("read_data", json!({"what": "project", "id": "..\\..\\data\\config"}));
    assert!(ai.no("projects", json!({"action": "import", "file": "\\\\127.0.0.1\\x\\y.zip"})).contains("another computer"));
    // Een nummer dat een pad is, wordt niet overgenomen.
    ai.ok("change_data", json!({"what": "session", "id": "Beat", "edits": set("/id", json!("../../boos"))}));
    ai.ok("edit_session", json!({"session": "../../boos", "actions": [{"do": "beat", "track": "Drums", "bars": 1, "steps": {"kick": "x...x..."}}]}));
    ai.ok("export", json!({"what": "session_audio", "session": "../../boos"}));
    ai.no("install_component", json!({"component": "Split"}));
    ai.leave();
    let found: Vec<PathBuf> = walkdir::WalkDir::new(tmp.path())
        .into_iter()
        .flatten()
        .map(|e| e.path().to_path_buf())
        .filter(|p| p.to_string_lossy().contains("boos") && !p.starts_with(tmp.path().join("data-ai")))
        .collect();
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn new_clients_and_models_without_eyes_are_served_too() {
    let (_tmp, data, _) = user();
    let mut ai = Ai::start(&data, &["--no-pictures"]);
    let meta = json!({"io.modelcontextprotocol/protocolVersion": "2026-07-28", "io.modelcontextprotocol/clientInfo": {"name": "t", "version": "1"}, "io.modelcontextprotocol/clientCapabilities": {}});
    let v = ai.ask("server/discover", json!({"_meta": meta}));
    assert_eq!(v["result"]["resultType"], "complete");
    let v = ai.ask("tools/list", json!({"_meta": meta}));
    assert!(v["result"]["tools"].as_array().unwrap().len() > 25);
    let v = ai.ask("tools/call", json!({"_meta": meta, "name": "preview_light", "arguments": {"light": "b120"}}));
    assert!(v["result"]["content"].as_array().unwrap().iter().all(|c| c["type"] == "text"), "{v}");
    ai.leave();
}

/// Heeft een beeldscherm nodig: `cargo test --test mcp -- --ignored`.
#[test]
#[ignore]
fn an_ai_can_use_its_own_window() {
    let (_tmp, data, _) = user();
    let before = snapshot(&data);
    let mut ai = Ai::start(&data, &[]);
    ai.hello();
    ai.ok("find_songs", json!({}));
    assert!(ai.ok("window_open", json!({})).contains("Bibliotheek"));
    let t = ai.ok("window_do", json!({"steps": [{"click": "[settings]"}]}));
    assert!(t.contains("Instellingen"), "{t}");
    ai.ok("window_close", json!({}));
    ai.leave();
    assert!(before == snapshot(&data));
}
