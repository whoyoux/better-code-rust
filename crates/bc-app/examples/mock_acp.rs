//! A provider's own program for tests without Node.js: the parts of
//! `scripts/tests/mock-acp.cjs` that `acp_probe --live` and `--resume` use.
//! Copied as `agents/v2/kilo/kilo` of a disposable profile. Never contacts
//! a provider.
use serde_json::{Value, json};
use std::io::{BufRead, Write};

fn main() -> anyhow::Result<()> {
    let data = std::env::var_os("BETTER_CODE_DATA_DIR")
        .ok_or_else(|| anyhow::anyhow!("only for a disposable profile"))?;
    let memory = std::path::Path::new(&data).join("native-fixture.txt");
    if std::env::args().nth(1).as_deref() == Some("auth") {
        println!("1 credentials");
        return Ok(());
    }
    let mut output = std::io::stdout();
    let mut send = |message: Value| {
        writeln!(output, "{message}")?;
        output.flush()
    };
    let mut pending = None;
    let mut word = String::new();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let message: Value = serde_json::from_str(&line)?;
        let id = message["id"].clone();
        let reply = |result: Value| json!({"jsonrpc": "2.0", "id": id, "result": result});
        match message["method"].as_str().unwrap_or_default() {
            "initialize" => send(reply(json!({
                "protocolVersion": 1,
                "agentCapabilities": {"loadSession": true}
            })))?,
            "session/new" => send(reply(json!({"sessionId": "native"})))?,
            "session/load" => {
                word = std::fs::read_to_string(&memory)?;
                send(reply(json!({})))?;
            }
            "session/prompt" => {
                let prompt = message["params"]["prompt"][0]["text"]
                    .as_str()
                    .unwrap_or_default();
                if prompt.starts_with("Count from") {
                    pending = Some(id);
                    continue;
                }
                let mut text = "OK".to_owned();
                if let Some((_, rest)) = prompt.split_once("Remember the code word ") {
                    word = rest.split('.').next().unwrap_or_default().to_owned();
                    std::fs::write(&memory, &word)?;
                } else if !word.is_empty() {
                    text.clone_from(&word);
                }
                send(
                    json!({"jsonrpc": "2.0", "method": "session/update", "params": {
                        "sessionId": "native",
                        "update": {
                            "sessionUpdate": "agent_message_chunk",
                            "content": {"type": "text", "text": text}
                        }
                    }}),
                )?;
                send(reply(json!({"stopReason": "end_turn"})))?;
            }
            "session/cancel" => {
                if let Some(id) = pending.take() {
                    send(
                        json!({"jsonrpc": "2.0", "id": id, "result": {"stopReason": "cancelled"}}),
                    )?;
                }
            }
            _ if !id.is_null() => send(json!({"jsonrpc": "2.0", "id": id, "error": {
                "code": -32601, "message": "Unsupported"
            }}))?,
            _ => {}
        }
    }
    Ok(())
}
