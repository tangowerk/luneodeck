//! luneo (the desktop shell, optional) over its socket: actions on key
//! presses, toggle states from `introspect`, and a watcher that refreshes
//! those states on luneo's events. luneo is found at runtime
//! (`$XDG_RUNTIME_DIR/luneo-$WAYLAND_DISPLAY.sock`); without it luneo keys
//! show no state and a press says that luneo is not running. Nothing is
//! polled: the watcher waits on inotify for the socket to appear.

use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result, bail};
use inotify::{Inotify, WatchMask};
use luneodeck_core::catalog::{Catalog, Native, NativeCall};
use luneodeck_core::status::Trigger;
use luneodeck_core::toggle::StateBuiltin;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc::UnboundedSender;
use tokio_stream::StreamExt;

use crate::texts;

/// Longest wait for one answer of luneo.
const TIMEOUT: Duration = Duration::from_secs(5);
/// luneo events that may change a luneo key's state.
const EVENTS: [&str; 2] = ["config", "capture"];

/// luneo's sockets to try, best first: the one of our Wayland display, or
/// without one (a systemd service may lack it) every luneo socket, newest
/// first.
fn sockets() -> Vec<PathBuf> {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) else {
        return Vec::new();
    };
    let dir = PathBuf::from(dir);
    if let Ok(display) = std::env::var("WAYLAND_DISPLAY")
        && let Some(name) = display.rsplit('/').next().filter(|n| !n.is_empty())
    {
        return vec![dir.join(format!("luneo-{name}.sock"))];
    }
    let mut found: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_str().is_some_and(is_socket_name))
        .map(|e| {
            let t = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            (t, e.path())
        })
        .collect();
    found.sort_by_key(|a| std::cmp::Reverse(a.0));
    found.into_iter().map(|(_, p)| p).collect()
}

fn is_socket_name(name: &str) -> bool {
    name.starts_with("luneo-") && name.ends_with(".sock")
}

async fn connect() -> Result<UnixStream> {
    for p in sockets() {
        if let Ok(s) = UnixStream::connect(&p).await {
            return Ok(s);
        }
    }
    bail!("luneo is not running")
}

/// Sends one request on `w` (JSON line with id 1).
async fn send(w: &mut tokio::net::unix::OwnedWriteHalf, method: &str, params: Value) -> Result<()> {
    let mut line = serde_json::to_vec(&json!({ "id": 1, "method": method, "params": params }))?;
    line.push(b'\n');
    w.write_all(&line).await?;
    Ok(())
}

/// The result of a reply line, or luneo's error message.
fn result(reply: &Value) -> Result<Value> {
    if reply.get("ok").and_then(Value::as_bool) == Some(true) {
        return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
    }
    let msg = reply
        .pointer("/error/message")
        .and_then(Value::as_str)
        .unwrap_or("luneo refused the request");
    bail!("{msg}")
}

/// One request on a connection of its own.
async fn request(method: &str, params: Value) -> Result<Value> {
    tokio::time::timeout(TIMEOUT, async {
        let (r, mut w) = connect().await?.into_split();
        send(&mut w, method, params).await?;
        let mut lines = BufReader::new(r).lines();
        while let Some(line) = lines.next_line().await? {
            let reply: Value = serde_json::from_str(&line).context("luneo sent no JSON")?;
            if reply.get("id").and_then(Value::as_u64) == Some(1) {
                return result(&reply);
            }
        }
        bail!("luneo closed the connection")
    })
    .await
    .context("luneo did not answer")?
}

async fn run(name: &str, params: Value) -> Result<()> {
    request("action.run", json!({ "name": name, "params": params })).await?;
    Ok(())
}

/// A state from luneo's `introspect` answer.
fn state_of(builtin: StateBuiltin, v: &Value) -> Option<bool> {
    match builtin {
        StateBuiltin::LuneoDnd => v.pointer("/config/effective/notify/dnd")?.as_bool(),
        StateBuiltin::LuneoRecording => Some(!v.pointer("/capture/recording")?.is_null()),
        StateBuiltin::LuneoDictating => Some(
            v.pointer("/dictation/recording")
                .is_some_and(|r| !r.is_null()),
        ),
        StateBuiltin::LuneoNightlight => {
            v.pointer("/config/effective/display/nightlight")?.as_bool()
        }
        StateBuiltin::LuneoStayAwake => v.pointer("/idle/stay_awake")?.as_bool(),
        StateBuiltin::BluetoothPowered => None,
    }
}

/// A luneo toggle state; `None` without luneo.
pub async fn state(builtin: StateBuiltin) -> Option<bool> {
    match request("introspect", Value::Null).await {
        Ok(v) => state_of(builtin, &v),
        Err(e) => {
            tracing::debug!(error = %e, "luneo state unknown");
            None
        }
    }
}

/// Carries out a luneo call; `params` are the binding's args for
/// `luneo-run` (without `action`).
pub async fn call(call: &NativeCall, params: Value) -> Result<()> {
    let arg = |i: usize| call.args.get(i).map(String::as_str).unwrap_or_default();
    match call.call {
        Native::LuneoRun => run(arg(0), params).await,
        // Without params these switch over.
        Native::LuneoToggle => run(arg(0), json!({})).await,
        Native::LuneoRecord => {
            let v = request("introspect", Value::Null).await?;
            if state_of(StateBuiltin::LuneoRecording, &v) == Some(true) {
                run("capture.stop", json!({})).await
            } else {
                run(
                    "capture.start",
                    json!({ "mode": "record", "target": arg(0) }),
                )
                .await
            }
        }
        Native::LuneoDictate => {
            let v = request("introspect", Value::Null).await?;
            if state_of(StateBuiltin::LuneoDictating, &v) == Some(true) {
                run("dictate.stop", json!({})).await
            } else {
                run("dictate.start", json!({})).await
            }
        }
        other => bail!("{other:?} is not a luneo call"),
    }
}

/// luneo params for `luneo-run`: the entry's defaults, then the
/// binding's args, without `action`.
pub fn params(defaults: &toml::Table, args: &toml::Table) -> Value {
    let mut m = serde_json::Map::new();
    for t in [defaults, args] {
        if let Ok(Value::Object(o)) = serde_json::to_value(t) {
            m.extend(o);
        }
    }
    m.remove("action");
    Value::Object(m)
}

/// Keeps a subscription to luneo while it runs and refreshes the luneo
/// toggles and texts on its events, when it starts and when it stops.
pub async fn watch(
    catalog: Catalog,
    texts: UnboundedSender<texts::Msg>,
    toggles: UnboundedSender<String>,
) {
    let ids: Vec<String> = catalog
        .iter()
        .filter(|(_, e)| {
            e.state
                .as_ref()
                .is_some_and(|s| s.refresh.contains(&Trigger::Luneo))
        })
        .map(|(id, _)| id.clone())
        .collect();
    let refresh = || {
        let _ = texts.send(texts::Msg::Event(Trigger::Luneo));
        for id in &ids {
            let _ = toggles.send(id.clone());
        }
    };
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) else {
        return;
    };
    // Watch before the first try, so a socket made in between is seen.
    let mut created = match Inotify::init().and_then(|i| {
        i.watches()
            .add(&dir, WatchMask::CREATE | WatchMask::MOVED_TO)?;
        i.into_event_stream([0u8; 1024])
    }) {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!(error = %e, "cannot watch for luneo");
            return;
        }
    };
    loop {
        if let Ok(stream) = connect().await {
            tracing::info!("luneo connected");
            refresh();
            if let Err(e) = follow(stream, &refresh).await {
                tracing::debug!(error = %e, "luneo connection ended");
            }
            tracing::info!("luneo gone");
            refresh();
        }
        // Until a luneo socket appears; luneo may bind before it listens.
        loop {
            match created.next().await {
                None => return,
                Some(Ok(ev))
                    if ev
                        .name
                        .as_deref()
                        .and_then(|n| n.to_str())
                        .is_some_and(is_socket_name) =>
                {
                    break;
                }
                Some(_) => {}
            }
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

/// Reads luneo's events until the connection ends.
async fn follow(stream: UnixStream, refresh: &impl Fn()) -> Result<()> {
    let (r, mut w) = stream.into_split();
    send(&mut w, "subscribe", json!({ "events": EVENTS })).await?;
    let mut lines = BufReader::new(r).lines();
    while let Some(line) = lines.next_line().await? {
        let Ok(msg) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if msg.get("id").is_some() {
            result(&msg).context("subscribe")?;
            continue;
        }
        if msg
            .get("event")
            .and_then(Value::as_str)
            .is_some_and(|e| EVENTS.iter().any(|p| e.starts_with(p)))
        {
            refresh();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_from_introspect() {
        let v = json!({
            "config": { "effective": { "notify": { "dnd": true } } },
            "capture": { "recording": { "state": "running" } },
            "dictation": { "enabled": true, "recording": null },
        });
        assert_eq!(state_of(StateBuiltin::LuneoDnd, &v), Some(true));
        assert_eq!(state_of(StateBuiltin::LuneoRecording, &v), Some(true));
        assert_eq!(state_of(StateBuiltin::LuneoDictating, &v), Some(false));
        let idle = json!({ "capture": { "recording": null }, "dictation": null });
        assert_eq!(state_of(StateBuiltin::LuneoRecording, &idle), Some(false));
        assert_eq!(state_of(StateBuiltin::LuneoDnd, &idle), None);
        let more = json!({
            "config": { "effective": { "display": { "nightlight": true } } },
            "idle": { "stay_awake": false },
        });
        assert_eq!(state_of(StateBuiltin::LuneoNightlight, &more), Some(true));
        assert_eq!(state_of(StateBuiltin::LuneoStayAwake, &more), Some(false));
    }

    #[test]
    fn run_params_without_action() {
        let args: toml::Table =
            toml::from_str("action = \"audio.volume\"\ntarget = \"output\"\ndelta = 5").unwrap();
        let defaults: toml::Table =
            toml::from_str("action = \"panel.toggle\"\nall = true").unwrap();
        assert_eq!(
            params(&defaults, &args),
            json!({ "target": "output", "delta": 5, "all": true })
        );
    }

    #[test]
    fn errors_and_results() {
        let ok = json!({ "id": 1, "ok": true, "result": { "effect": "x" } });
        assert_eq!(result(&ok).unwrap(), json!({ "effect": "x" }));
        let err = json!({ "id": 1, "ok": false, "error": { "code": "unknown_action", "message": "no such action" } });
        assert_eq!(result(&err).unwrap_err().to_string(), "no such action");
    }
}
