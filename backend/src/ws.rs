use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
#[derive(serde::Serialize)]
struct Frame<'a> {
    #[serde(rename="type")]
    kind: &'static str,
    revision: u64,
    heartbeat_ms: u32,
    data: &'a crate::state::Snapshot,
}
fn encode(kind: &'static str, data: &crate::state::Snapshot) -> axum::extract::ws::Utf8Bytes {
    serde_json::to_string(&Frame {kind, revision:data.revision, heartbeat_ms:20000, data})
        .expect("snapshot contains only JSON primitives").into()
}
use tokio::sync::broadcast::error::RecvError;

use crate::state::AppState;

pub async fn ws_handler(ws: WebSocketUpgrade, State(st): State<AppState>) -> impl IntoResponse {
    ws.on_upgrade(move |socket| client(socket, st))
}

async fn client(socket: WebSocket, st: AppState) {
    let (mut sink, mut stream) = socket.split();
    let mut rx = st.tx.subscribe();

    // 先订阅再取快照，避免漏事件。
    let snap = {
        let g = st.snap.lock().await;
        st.snapshot_of(&g)
    };
    let mut delivered = snap.revision;
    if sink.send(Message::Text(encode("hello",&snap))).await.is_err() {return;}
    drop(snap);
    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(20));
    heartbeat.tick().await;
    loop {
        tokio::select! {
            _ = heartbeat.tick() => {
                if sink.send(Message::Text(r#"{"type":"beat"}"#.into())).await.is_err() {break;}
            }
            msg = rx.recv() => match msg {
                Ok(change) => {
                    if change.snap.revision <= delivered {continue;}
                    delivered = change.snap.revision;
                    let frame = change.wire.get_or_init(||encode("state",&change.snap)).clone();
                    if sink.send(Message::Text(frame)).await.is_err() {break;}
                }
                Err(RecvError::Lagged(_)) => {
                    let g = st.snap.lock().await;
                    let s = st.snapshot_of(&g);
                    drop(g);
                    delivered = s.revision;
                    let ev = encode("state",&s);
                    if sink.send(Message::Text(ev)).await.is_err() { break; }
                }
                Err(RecvError::Closed) => break,
            },
            incoming = stream.next() => match incoming {
                None => break,
                Some(Ok(Message::Close(_))) => break,
                Some(Ok(Message::Ping(p))) => { let _ = sink.send(Message::Pong(p)).await; }
                Some(Ok(_)) => {}
                Some(Err(_)) => break,
            }
        }
    }
}
