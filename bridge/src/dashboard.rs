//! A live page at http://localhost:9440, served by whichever process holds the Pico.

use crate::car::{confirmed, hex, topic};
use crate::server::State;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub async fn serve(state: Arc<Mutex<State>>) {
    // Another session is already showing the car.
    let Ok(listener) = TcpListener::bind("127.0.0.1:9440").await else { return };
    while let Ok((socket, _)) = listener.accept().await {
        tokio::spawn(answer(socket, state.clone()));
    }
}

async fn answer(mut socket: TcpStream, state: Arc<Mutex<State>>) -> std::io::Result<()> {
    let mut request = [0; 2048];
    let n = socket.read(&mut request).await?;
    let request = String::from_utf8_lossy(&request[..n]);
    let (kind, body) = match request.split(' ').nth(1) {
        Some("/state") => ("application/json", snapshot(&state.lock().unwrap()).to_string()),
        _ => ("text/html; charset=utf-8", include_str!("dashboard.html").to_string()),
    };
    let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n", body.len());
    socket.write_all(format!("{head}Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}").as_bytes()).await
}

pub fn snapshot(s: &State) -> Value {
    let now = s.status.as_ref().map_or(0, |s| s.uptime_ms).max(s.car.now_ms());
    let ago = |ms: u32| now.saturating_sub(ms);
    json!({
        "connected": s.status.is_some(),
        "status": s.status.as_ref().map(|s| json!({
            "uptime": s.uptime_ms / 1000, "frames": s.frames, "errors": s.errors,
            "low": s.bus_min_mv, "high": s.bus_max_mv,
        })),
        "readings": s.car.readings().iter().map(|r| json!({
            "name": r.name, "value": r.value, "confirmed": confirmed(r.name),
        })).collect::<Vec<_>>(),
        "events": s.car.events().collect::<Vec<_>>().iter().rev().take(40).map(|e| json!({
            "ago": ago(e.ms), "name": e.name, "from": e.from, "to": e.to,
        })).collect::<Vec<_>>(),
        "messages": s.car.messages().map(|(id, m)| json!({
            "id": format!("{id:03X}"), "topic": topic(id), "data": hex(&m.data), "count": m.count, "ago": ago(m.last_ms),
        })).collect::<Vec<_>>(),
    })
}
