use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::response::IntoResponse;
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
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
    let hello = json!({ "type": "hello", "revision": snap.revision, "data": snap });
    if sink.send(Message::Text(hello.to_string().into())).await.is_err() {
        return;
    }

    loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(s) => {
                    let ev = json!({ "type": "state", "revision": s.revision, "data": s });
                    if sink.send(Message::Text(ev.to_string().into())).await.is_err() { break; }
                }
                Err(RecvError::Lagged(_)) => {
                    let g = st.snap.lock().await;
                    let s = st.snapshot_of(&g);
                    drop(g);
                    let ev = json!({ "type": "state", "revision": s.revision, "data": s });
                    if sink.send(Message::Text(ev.to_string().into())).await.is_err() { break; }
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
