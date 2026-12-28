//! WebSocket events boundary (`websocket` feature, default-off).
//!
//! Composition: Axum 0.8's built-in `ws` feature, which is backed by
//! `tokio-tungstenite`. No direct `tokio-tungstenite` dependency is
//! added; the upgrade, framing, and ping/pong handling stay inside
//! Axum. Fan-out is a bounded `tokio::sync::broadcast` channel: a
//! slow subscriber is told it lagged and then resumes from the
//! oldest retained event, it never blocks the publisher and never
//! panics the connection task.
//!
//! Auth: the handler runs the same `require_auth` check as every
//! other operator route before the upgrade is accepted, so this is
//! not an unauthenticated public route. Mounting happens only in
//! `build_router`, only while the feature is compiled in.

use std::sync::Arc;

use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Extension, State,
    },
    http::{HeaderMap, StatusCode},
    response::Response,
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::broadcast;

use super::{err, require_auth, NodeState};

/// Bounded broadcast capacity. When a subscriber falls more than
/// this many events behind, it receives a lagged notice instead of
/// unbounded memory growth (backpressure by dropping, not blocking).
pub const EVENT_CHANNEL_CAPACITY: usize = 128;

/// One message on the events channel. `Ping` is answered with a
/// `Heartbeat`, so a client can prove the connection is live in
/// both directions without any out-of-band probe.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum WsEvent {
    Ping { at_unix: u64 },
    Heartbeat { at_unix: u64 },
    Event { topic: String, payload: String },
    Lagged { skipped: u64 },
}

impl WsEvent {
    /// Encode as the JSON text frame sent on the socket.
    pub fn encode(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string(self)
    }

    /// Decode a JSON text frame back into a message.
    pub fn decode(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }
}

/// Broadcast hub shared by every events connection in one router.
/// Cloning is cheap: all clones send into the same channel.
#[derive(Clone)]
pub struct EventHub {
    sender: broadcast::Sender<WsEvent>,
}

impl Default for EventHub {
    fn default() -> Self {
        Self::new()
    }
}

impl EventHub {
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(EVENT_CHANNEL_CAPACITY)
    }

    #[must_use]
    pub fn with_capacity(capacity: usize) -> Self {
        let (sender, _receiver) = broadcast::channel(capacity.max(1));
        Self { sender }
    }

    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<WsEvent> {
        self.sender.subscribe()
    }

    /// Publish to every current subscriber. Returns how many
    /// subscribers received it; zero (no subscribers) is not an
    /// error, the event is simply dropped.
    pub fn publish(&self, event: WsEvent) -> usize {
        self.sender.send(event).unwrap_or(0)
    }
}

/// Mount the events route on its own sub-router with a fresh hub,
/// merged into the main router by `build_router`. Keeping the hub
/// in an `Extension` layer scoped to this sub-router means no other
/// route gains or needs it.
pub(super) fn mount(router: Router<Arc<NodeState>>) -> Router<Arc<NodeState>> {
    let events: Router<Arc<NodeState>> = Router::new()
        .route("/api/events/ws", get(events_ws))
        .layer(Extension(EventHub::new()));
    router.merge(events)
}

async fn events_ws(
    ws: WebSocketUpgrade,
    State(state): State<Arc<NodeState>>,
    Extension(hub): Extension<EventHub>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<Value>)> {
    // Same session check as the other operator routes, and it runs
    // before the upgrade: an unauthenticated request gets a plain
    // 401 response, never an upgraded socket.
    let _claims = require_auth(&state, &headers).await?;
    Ok(ws.on_upgrade(move |socket| handle_socket(socket, hub)))
}

async fn handle_socket(mut socket: WebSocket, hub: EventHub) {
    let mut receiver = hub.subscribe();
    loop {
        tokio::select! {
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => {
                        match WsEvent::decode(&text) {
                            Ok(WsEvent::Ping { at_unix }) => {
                                if send_event(&mut socket, &WsEvent::Heartbeat { at_unix })
                                    .await
                                    .is_err()
                                {
                                    break;
                                }
                            }
                            // A client event is republished to every
                            // other subscriber through the hub.
                            Ok(event @ WsEvent::Event { .. }) => {
                                hub.publish(event);
                            }
                            _ => {}
                        }
                    }
                    Some(Ok(Message::Ping(_))) => {
                        // Axum answers protocol pings itself; nothing to do.
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Ok(_)) => {}
                    Some(Err(_)) => break,
                }
            }
            outgoing = receiver.recv() => {
                let event = match outgoing {
                    Ok(event) => event,
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        // Handled, not a panic: tell the client how
                        // much it missed, then keep receiving (the
                        // next recv yields the oldest retained event).
                        WsEvent::Lagged { skipped }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                };
                if send_event(&mut socket, &event).await.is_err() {
                    break;
                }
            }
        }
    }
}

async fn send_event(socket: &mut WebSocket, event: &WsEvent) -> Result<(), ()> {
    let text = event.encode().map_err(|_| ())?;
    socket
        .send(Message::Text(text.into()))
        .await
        .map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broadcast_reaches_two_subscribers() {
        let hub = EventHub::with_capacity(8);
        let mut first = hub.subscribe();
        let mut second = hub.subscribe();

        let event = WsEvent::Event {
            topic: "invoice".to_string(),
            payload: "paid".to_string(),
        };
        assert_eq!(hub.publish(event.clone()), 2);
        assert_eq!(first.recv().await.ok(), Some(event.clone()));
        assert_eq!(second.recv().await.ok(), Some(event));
    }

    #[tokio::test]
    async fn lagging_subscriber_is_handled_without_panic() {
        let hub = EventHub::with_capacity(2);
        let mut lagging = hub.subscribe();
        for n in 0..5u64 {
            hub.publish(WsEvent::Heartbeat { at_unix: n });
        }
        // The first receive reports the lag instead of panicking or
        // blocking; after it, the receiver resumes and still sees
        // the newest retained event.
        let first = lagging.recv().await;
        assert!(
            matches!(
                first,
                Err(broadcast::error::RecvError::Lagged(skipped)) if skipped > 0
            ),
            "expected a lagged report, got {first:?}"
        );
        let mut saw_newest = false;
        for _ in 0..4 {
            if let Ok(WsEvent::Heartbeat { at_unix: 4 }) = lagging.recv().await {
                saw_newest = true;
                break;
            }
        }
        assert!(
            saw_newest,
            "lagging subscriber must resume at retained events"
        );
    }

    #[test]
    fn message_encoding_round_trips() {
        let messages = [
            WsEvent::Ping { at_unix: 42 },
            WsEvent::Heartbeat { at_unix: 43 },
            WsEvent::Event {
                topic: "sweep".to_string(),
                payload: "confirmed".to_string(),
            },
            WsEvent::Lagged { skipped: 3 },
        ];
        for message in messages {
            let encoded = message.encode().expect("encode");
            assert_eq!(WsEvent::decode(&encoded).ok(), Some(message));
        }
        let ping = WsEvent::Ping { at_unix: 42 }.encode().expect("encode ping");
        assert!(ping.contains("\"type\":\"ping\""), "{ping}");
        assert!(ping.contains("\"at_unix\":42"), "{ping}");
    }
}
