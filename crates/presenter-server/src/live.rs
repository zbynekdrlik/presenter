use crate::stage_connections::{DiagRecord, HeartbeatAckRecord, StageConnections};
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use chrono::Utc;
use futures_util::stream::SplitStream;
use futures_util::{SinkExt, Stream, StreamExt};
use presenter_core::NdiVideoDiag;
pub use presenter_core::{InboundMessage, LiveEvent};
use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::time::Instant;
use tokio::{sync::broadcast, task::JoinHandle};
use tokio_stream::wrappers::{errors::BroadcastStreamRecvError, BroadcastStream};
use tracing::{debug, info, warn};
use uuid::Uuid;

#[derive(Clone)]
pub struct LiveHub {
    tx: broadcast::Sender<LiveEvent>,
}

impl LiveHub {
    pub fn new() -> Self {
        // Buffer sized for high-activity live events (timers, stage updates, integrations)
        // Prevents event drops during peak broadcast periods
        let (tx, _rx) = broadcast::channel(256);
        Self { tx }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<LiveEvent> {
        self.tx.subscribe()
    }

    pub fn publish(&self, event: LiveEvent) {
        if let Err(err) = self.tx.send(event) {
            // All subscribers dropped; that's acceptable.
            debug!(?err, "no live subscribers to consume event");
        }
    }
}

/// Why a live WS connection ended (#793) — carried on the disconnect log line
/// so a reset can be told apart: the client closed (with its close code), the
/// read side failed (TCP reset, protocol error), or OUR write of a live event /
/// heartbeat failed (the client stopped draining the socket).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WsEndReason {
    /// The client sent a Close frame; code + reason when it carried a payload.
    ClientClose { code: Option<u16>, reason: String },
    /// Reading from the socket failed.
    ReadError(String),
    /// The read half ended without a Close frame.
    StreamEnded,
    /// Writing a live event (incl. the 1.5 s heartbeat) to the client failed.
    SendFailed(String),
    /// The live hub closed (server shutdown).
    HubClosed,
    /// No frame from the client (not even a pong) for two keepalive intervals
    /// (`/listen/ws`, #852 C3-6): a half-open socket of a sleeping tablet.
    ClientSilent,
}

impl fmt::Display for WsEndReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ClientClose {
                code: Some(code),
                reason,
            } => write!(f, "client close frame (code {code}, reason {reason:?})"),
            Self::ClientClose { code: None, .. } => write!(f, "client close (no close code)"),
            Self::ReadError(err) => write!(f, "read error: {err}"),
            Self::StreamEnded => write!(f, "stream ended without close frame"),
            Self::SendFailed(err) => write!(f, "send failed: {err}"),
            Self::HubClosed => write!(f, "live hub closed"),
            Self::ClientSilent => write!(f, "client silent (no frame for two keepalive intervals)"),
        }
    }
}

/// Classify a client Close frame (#793; `/listen/ws` too, #852 C3-6).
pub(crate) fn close_frame_reason(frame: Option<CloseFrame>) -> WsEndReason {
    match frame {
        Some(frame) => WsEndReason::ClientClose {
            code: Some(frame.code),
            reason: frame.reason.as_str().to_string(),
        },
        None => WsEndReason::ClientClose {
            code: None,
            reason: String::new(),
        },
    }
}

/// Forward live events from a broadcast stream to a WebSocket sink until the
/// stream ends (hub dropped → [`WsEndReason::HubClosed`]) or the sink errors
/// (socket gone → [`WsEndReason::SendFailed`] with the write error, #793).
///
/// A `Lagged` broadcast error (this subscriber fell more than the channel
/// capacity behind — e.g. a TV whose TCP send buffer stalled) SKIPS the
/// missed events and KEEPS forwarding: `BroadcastStream` resumes at the
/// oldest retained event. Breaking on lag — the previous behavior — left a
/// ZOMBIE socket: the read side stayed open so the client believed it was
/// connected, but no event (including `ndi_source_activated`) ever arrived
/// again until a manual page reload. Matches the Lagged handling in
/// `companion/mod.rs` and `state/mod.rs`.
async fn forward_live_events<E, S>(stream: &mut E, sender: &mut S) -> WsEndReason
where
    E: Stream<Item = Result<LiveEvent, BroadcastStreamRecvError>> + Unpin,
    S: futures_util::Sink<Message> + Unpin,
    S::Error: std::fmt::Debug,
{
    while let Some(item) = stream.next().await {
        match item {
            Ok(event) => match serde_json::to_string(&event) {
                Ok(payload) => {
                    if let Err(err) = sender.send(Message::Text(payload.into())).await {
                        return WsEndReason::SendFailed(format!("{err:?}"));
                    }
                }
                Err(err) => warn!(?err, "failed to serialise live event"),
            },
            Err(err) => {
                warn!(?err, "live subscriber lagged; skipping missed events");
            }
        }
    }
    WsEndReason::HubClosed
}

/// #732: emit ONE `presenter::stage::diag` INFO line for a recorded NDI
/// `<video>` diagnostics snapshot — but only when the tracker's rate-limiter
/// (change-triggered, else ≤1/30 s per stage) allowed it. This is the
/// evidence lane the owner reads live at the next event
/// (`journalctl -u presenter | grep stage::diag`).
fn log_stage_diag(client_ip: &str, id: Uuid, record: &DiagRecord) {
    if !record.should_log {
        return;
    }
    let d = record.snapshot.ndi_video.as_ref();
    info!(
        target: "presenter::stage::diag",
        client_ip = %client_ip,
        id = %id,
        layout = %record.snapshot.layout_code,
        paused = ?d.and_then(|v| v.paused),
        ready_state = ?d.and_then(|v| v.ready_state),
        video_width = ?d.and_then(|v| v.video_width),
        video_height = ?d.and_then(|v| v.video_height),
        current_time = ?d.and_then(|v| v.current_time),
        error_code = ?d.and_then(|v| v.error_code),
        has_src_object = ?d.and_then(|v| v.has_src_object),
        muted = ?d.and_then(|v| v.muted),
        controls = ?d.and_then(|v| v.controls),
        frames_decoded = ?d.and_then(|v| v.frames_decoded),
        frames_dropped = ?d.and_then(|v| v.frames_dropped),
        last_frame_age_ms = ?d.and_then(|v| v.last_frame_age_ms),
        playback_guard_replays = ?d.and_then(|v| v.playback_guard_replays),
        cover_visible = ?d.and_then(|v| v.cover_visible),
        "stage ndi video diagnostics (#732)"
    );
}

/// Who is on the other end of a live socket: a `/stage?preview=1` mirror
/// (#460) and whether its address is the socket's own DIRECT LAN peer (#1062:
/// only such a page may move an Android row — behind the tunnel the address is
/// a client-supplied header).
#[derive(Debug, Clone, Copy)]
struct LiveClientOrigin {
    preview: bool,
    direct: bool,
}

/// #1062: the socket's peer IS the client (a LAN device). A loopback peer is
/// the tunnel's `cloudflared` and no peer is a test server: neither proves
/// where the page is.
fn is_direct_peer(peer: Option<SocketAddr>) -> bool {
    peer.is_some_and(|addr| !addr.ip().to_canonical().is_loopback())
}

/// Route one parsed inbound message to its handler. Extracted from
/// `serve_websocket` so that function stays well under the fn-length cap
/// (#732 added the diagnostics arms).
async fn dispatch_inbound(
    inbound: InboundMessage,
    hub: &LiveHub,
    connections: &StageConnections,
    client_ip: &str,
    origin: LiveClientOrigin,
    registered_client: &mut Option<Uuid>,
) {
    match inbound {
        InboundMessage::StagePresence {
            client_id,
            layout_code,
            user_agent,
        } => {
            handle_stage_presence(
                client_id,
                layout_code,
                user_agent,
                hub,
                connections,
                client_ip,
                origin,
                registered_client,
            )
            .await;
        }
        InboundMessage::StageHeartbeatAck {
            client_id,
            heartbeat_id,
            ndi_video,
            layout_code,
        } => {
            handle_heartbeat_ack(
                client_id,
                heartbeat_id,
                ndi_video,
                layout_code,
                hub,
                connections,
                client_ip,
            )
            .await;
        }
        InboundMessage::StageDiag {
            client_id,
            ndi_video,
        } => {
            handle_stage_diag(client_id, ndi_video, hub, connections, client_ip).await;
        }
        InboundMessage::StageDisconnect { client_id } => {
            handle_stage_disconnect(client_id, hub, connections, registered_client).await;
        }
        InboundMessage::Unknown => {}
    }
}

/// A stage TV (or the operator preview mirror) announcing itself. A preview
/// client (`/stage?preview=1`, #460) renders live but is excluded from the
/// stage-monitor count, so it never registers. A real client registers,
/// records its `user_agent` (#732), and logs it once under
/// `presenter::stage::diag`.
#[allow(clippy::too_many_arguments)]
async fn handle_stage_presence(
    client_id: String,
    layout_code: String,
    user_agent: Option<String>,
    hub: &LiveHub,
    connections: &StageConnections,
    client_ip: &str,
    origin: LiveClientOrigin,
    registered_client: &mut Option<Uuid>,
) {
    if origin.preview {
        debug!(
            %client_id,
            %layout_code,
            "preview stage client — excluded from stage-monitor count"
        );
        return;
    }
    match Uuid::parse_str(&client_id) {
        Ok(id) => {
            let now = Utc::now();
            let snapshot = connections.register(id, &layout_code, now).await;
            connections.set_user_agent(id, user_agent.clone()).await;
            // #990: the Android keep-alive matches a display to its page by
            // this IP (`anonymous` → None: such a page proves nothing).
            let ip = client_ip.parse::<IpAddr>().ok();
            connections.set_client_ip(id, ip).await;
            // #1062: the Android rows learn where this display is now —
            // only from a direct LAN peer, never through the tunnel.
            if let (true, Some(ip)) = (origin.direct, ip) {
                connections.announce(id, ip).await;
            }
            hub.publish(LiveEvent::StageConnection { snapshot });
            *registered_client = Some(id);
            info!(
                target: "presenter::stage::diag",
                client_ip = %client_ip,
                %id,
                user_agent = ?user_agent,
                "stage display connected — user agent (#732)"
            );
        }
        Err(err) => warn!(?client_id, ?err, "invalid stage client id"),
    }
}

/// Heartbeat ACK — records the round-trip and, when the client attached a
/// diagnostics snapshot (#732 heartbeat cadence), stores + rate-limit-logs it.
/// A single `StageConnection` broadcast carries the freshest snapshot (the
/// diag one when present, else the ack one).
async fn handle_heartbeat_ack(
    client_id: String,
    heartbeat_id: Option<String>,
    ndi_video: Option<NdiVideoDiag>,
    layout_code: Option<String>,
    hub: &LiveHub,
    connections: &StageConnections,
    client_ip: &str,
) {
    let id = match Uuid::parse_str(&client_id) {
        Ok(id) => id,
        Err(err) => {
            warn!(?client_id, ?err, "invalid stage heartbeat id");
            return;
        }
    };
    let now = Utc::now();
    let heartbeat_uuid = heartbeat_id.as_ref().and_then(|v| Uuid::parse_str(v).ok());
    let ack = connections
        .record_heartbeat_ack(id, heartbeat_uuid, layout_code.as_deref(), now)
        .await;
    log_display_layout_switch(client_ip, id, &ack);
    if let Some(diag) = ndi_video {
        if let Some(record) = connections.record_diag(id, diag, now).await {
            log_stage_diag(client_ip, id, &record);
            hub.publish(LiveEvent::StageConnection {
                snapshot: record.snapshot,
            });
            return;
        }
    }
    if let Some(snapshot) = ack.snapshot {
        hub.publish(LiveEvent::StageConnection { snapshot });
    }
}

/// #797: one `presenter::stage::diag` INFO line when a display's heartbeat
/// ACK reports a DIFFERENT displayed layout than the tracker held — the
/// per-TV layout evidence for every layout, including non-NDI ones (the
/// diag-frame log only exists while an NDI video is mounted).
fn log_display_layout_switch(client_ip: &str, id: Uuid, ack: &HeartbeatAckRecord) {
    if let (Some(from), Some(snapshot)) = (&ack.layout_changed_from, &ack.snapshot) {
        info!(
            target: "presenter::stage::diag",
            client_ip = %client_ip,
            id = %id,
            from = %from,
            to = %snapshot.layout_code,
            "stage display layout reported (#797)"
        );
    }
}

/// An out-of-band diagnostics push (#732) — the client saw paused/error/cover
/// change between heartbeats. Store + rate-limit-log + rebroadcast the snapshot.
async fn handle_stage_diag(
    client_id: String,
    ndi_video: Option<NdiVideoDiag>,
    hub: &LiveHub,
    connections: &StageConnections,
    client_ip: &str,
) {
    let Some(diag) = ndi_video else { return };
    match Uuid::parse_str(&client_id) {
        Ok(id) => {
            if let Some(record) = connections.record_diag(id, diag, Utc::now()).await {
                log_stage_diag(client_ip, id, &record);
                hub.publish(LiveEvent::StageConnection {
                    snapshot: record.snapshot,
                });
            }
        }
        Err(err) => warn!(?client_id, ?err, "invalid stage diag id"),
    }
}

/// A stage client announcing an intentional disconnect.
async fn handle_stage_disconnect(
    client_id: String,
    hub: &LiveHub,
    connections: &StageConnections,
    registered_client: &mut Option<Uuid>,
) {
    match Uuid::parse_str(&client_id) {
        Ok(id) => {
            if let Some(snapshot) = connections.mark_disconnected(id).await {
                hub.publish(LiveEvent::StageConnection { snapshot });
            }
            if *registered_client == Some(id) {
                *registered_client = None;
            }
        }
        Err(err) => warn!(?client_id, ?err, "invalid stage disconnect id"),
    }
}

/// Read inbound frames until the socket ends (or the forward task — our write
/// side — ends), dispatching each parsed message, and return WHY it ended
/// (#793). The forward task is raced ONLY against `receiver.next()` (cancel
/// safe), never against an in-progress `dispatch_inbound`, so a stage
/// registration can never be cancelled between `register` and recording
/// `registered_client` (which would leave a ghost "connected" display).
async fn read_live_messages(
    receiver: &mut SplitStream<WebSocket>,
    forward_handle: &mut JoinHandle<WsEndReason>,
    hub: &LiveHub,
    connections: &StageConnections,
    client_ip: &str,
    origin: LiveClientOrigin,
    registered_client: &mut Option<Uuid>,
) -> WsEndReason {
    loop {
        let next = tokio::select! {
            next = receiver.next() => next,
            joined = &mut *forward_handle => {
                return joined.unwrap_or_else(|err| {
                    WsEndReason::SendFailed(format!("forward task ended: {err}"))
                });
            }
        };
        let msg = match next {
            None => return WsEndReason::StreamEnded,
            Some(Err(err)) => return WsEndReason::ReadError(err.to_string()),
            Some(Ok(msg)) => msg,
        };
        match msg {
            Message::Text(payload) => match serde_json::from_str::<InboundMessage>(&payload) {
                Ok(inbound) => {
                    dispatch_inbound(
                        inbound,
                        hub,
                        connections,
                        client_ip,
                        origin,
                        registered_client,
                    )
                    .await;
                }
                Err(err) => warn!(?err, "failed to parse inbound live message"),
            },
            Message::Close(frame) => return close_frame_reason(frame),
            Message::Ping(_) | Message::Pong(_) | Message::Binary(_) => {}
        }
    }
}

pub async fn serve_websocket(
    hub: LiveHub,
    connections: StageConnections,
    socket: WebSocket,
    client_ip: String,
    peer: Option<SocketAddr>,
    surface: String,
    preview: bool,
) {
    // Mirrors the companion connect/disconnect INFO logs (companion/mod.rs) but
    // carries the client IP and surface so live (stage/operator/tablet) clients
    // are attributable in the logs (#471). #793: `client_ip` is the real peer
    // IP (or the proxy-reported one); `peer` (ip:port) tells two sockets of the
    // same TV apart.
    let origin = LiveClientOrigin {
        preview,
        direct: is_direct_peer(peer),
    };
    let peer = peer.map_or_else(|| "-".to_string(), |addr| addr.to_string());
    info!(client_ip = %client_ip, peer = %peer, surface = %surface, preview, "live ws client connected");
    let connected_at = Instant::now();

    let rx = hub.subscribe();
    let mut stream = BroadcastStream::new(rx);
    let (mut sender, mut receiver) = socket.split();

    let mut forward_handle: JoinHandle<WsEndReason> =
        tokio::spawn(async move { forward_live_events(&mut stream, &mut sender).await });

    let mut registered_client: Option<Uuid> = None;

    // #793: the connection ends when EITHER side ends — a failed write of an
    // event/heartbeat now closes it promptly (previously the read loop kept a
    // write-dead socket open) — and the reason is logged below.
    let end_reason = read_live_messages(
        &mut receiver,
        &mut forward_handle,
        &hub,
        &connections,
        &client_ip,
        origin,
        &mut registered_client,
    )
    .await;

    let stage_client = registered_client;
    if let Some(id) = registered_client {
        if let Some(snapshot) = connections.mark_disconnected(id).await {
            hub.publish(LiveEvent::StageConnection { snapshot });
        }
    }

    forward_handle.abort();

    info!(
        client_ip = %client_ip,
        peer = %peer,
        surface = %surface,
        stage_client = ?stage_client,
        reason = %end_reason,
        connected_ms = u64::try_from(connected_at.elapsed().as_millis()).unwrap_or(u64::MAX),
        "live ws client disconnected"
    );
}

/// What an open sermon follows (#1114): a change of its slides, and the
/// heartbeat that keeps the socket alive.
fn is_study_event(event: &LiveEvent) -> bool {
    matches!(
        event,
        LiveEvent::Heartbeat { .. } | LiveEvent::BibleSlidesChanged { .. }
    )
}

/// The socket at the study's own address (#1114): only [`is_study_event`]s go
/// out and nothing that comes in is read, so its readers see nothing of the
/// service and cannot pose as a stage display.
pub(crate) async fn serve_study_websocket(hub: LiveHub, socket: WebSocket, client_ip: String) {
    info!(client_ip = %client_ip, surface = "study-site", "live ws client connected");
    let mut events = BroadcastStream::new(hub.subscribe())
        .filter(|item| std::future::ready(item.as_ref().map_or(true, is_study_event)));
    let (mut sender, mut receiver) = socket.split();
    let closed = async {
        loop {
            match receiver.next().await {
                None => return WsEndReason::StreamEnded,
                Some(Err(err)) => return WsEndReason::ReadError(err.to_string()),
                Some(Ok(Message::Close(frame))) => return close_frame_reason(frame),
                Some(Ok(_)) => {}
            }
        }
    };
    let reason = tokio::select! {
        reason = forward_live_events(&mut events, &mut sender) => reason,
        reason = closed => reason,
    };
    info!(client_ip = %client_ip, surface = "study-site", reason = %reason, "live ws client disconnected");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_lan_peer_may_announce_a_display() {
        let lan: SocketAddr = "10.77.8.86:50000".parse().unwrap();
        let tunnel: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let mapped_tunnel: SocketAddr = "[::ffff:127.0.0.1]:50000".parse().unwrap();
        assert!(is_direct_peer(Some(lan)));
        assert!(!is_direct_peer(Some(tunnel)));
        assert!(!is_direct_peer(Some(mapped_tunnel)));
        assert!(!is_direct_peer(None));
    }

    /// #1062: the presence handler announces a direct LAN page and never a
    /// tunnel one (whose address is a forwarded header).
    #[tokio::test]
    async fn only_a_direct_presence_is_announced() {
        let hub = LiveHub::new();
        let connections = StageConnections::new();
        let mut feed = connections.announcements();
        for (direct, id) in [(false, Uuid::new_v4()), (true, Uuid::new_v4())] {
            let mut registered = None;
            handle_stage_presence(
                id.to_string(),
                "worship-snv".into(),
                None,
                &hub,
                &connections,
                "10.77.8.86",
                LiveClientOrigin {
                    preview: false,
                    direct,
                },
                &mut registered,
            )
            .await;
            assert_eq!(registered, Some(id), "both pages register");
            let announced = feed.try_recv().ok().map(|a| a.client_id);
            assert_eq!(announced, direct.then_some(id), "direct = {direct}");
        }
    }
    use std::pin::Pin;
    use std::task::{Context, Poll};

    /// Test sink collecting every forwarded WS message.
    struct CollectSink {
        messages: Vec<Message>,
    }

    impl futures_util::Sink<Message> for CollectSink {
        type Error = std::convert::Infallible;

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
        fn start_send(mut self: Pin<&mut Self>, item: Message) -> Result<(), Self::Error> {
            self.messages.push(item);
            Ok(())
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
    }

    /// Regression (stage white-screen incident): a subscriber that LAGS the
    /// broadcast channel (TV with a stalled TCP send buffer) must SKIP the
    /// missed events and KEEP forwarding — not silently stop forever. A
    /// forwarder that dies on lag leaves the socket open as a zombie: the
    /// stage client never receives `NdiSourceActivated` again until a manual
    /// page reload.
    #[tokio::test]
    async fn forwarder_survives_broadcast_lag() {
        let hub = LiveHub::new();
        let rx = hub.subscribe();
        let mut stream = BroadcastStream::new(rx);

        // Overflow the 256-slot broadcast buffer BEFORE the subscriber polls:
        // its first poll yields Err(Lagged(..)), then the retained events.
        for i in 0..300 {
            hub.publish(LiveEvent::NdiConnectionStatus {
                status: format!("event-{i}"),
            });
        }
        // Activation arrives AFTER the lag — the event the stage must see.
        hub.publish(LiveEvent::NdiSourceActivated {
            source_id: "src-1".into(),
            ndi_name: "TEST (PRESENTER-TEST)".into(),
        });
        drop(hub); // close the channel so the stream terminates

        let mut sink = CollectSink {
            messages: Vec::new(),
        };
        forward_live_events(&mut stream, &mut sink).await;

        let activation_forwarded = sink.messages.iter().any(|m| {
            matches!(m, Message::Text(t) if t.contains("ndi_source_activated")
                || t.contains("NdiSourceActivated"))
        });
        assert!(
            activation_forwarded,
            "events published after a broadcast lag must still be forwarded \
             (got {} messages, none with the activation)",
            sink.messages.len()
        );
    }

    // ── #793: the WS END REASON is logged at disconnect ─────────────────────
    //
    // sd2–sd4 made 30–40 stage WS resets per TV during the 2026-09-27 event and
    // the log only said "live ws client disconnected" — no close code, no read
    // error, no "our heartbeat write failed". These pin the classification the
    // disconnect line now carries.

    /// A sink whose every send fails (the TV's TCP stream is gone).
    struct FailSink;

    impl futures_util::Sink<Message> for FailSink {
        type Error = String;

        fn poll_ready(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
        fn start_send(self: Pin<&mut Self>, _item: Message) -> Result<(), Self::Error> {
            Err("broken pipe".to_string())
        }
        fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
        fn poll_close(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
            Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn forwarder_reports_send_failure_as_end_reason() {
        let hub = LiveHub::new();
        let mut stream = BroadcastStream::new(hub.subscribe());
        hub.publish(LiveEvent::NdiConnectionStatus {
            status: "connected".into(),
        });

        let reason = forward_live_events(&mut stream, &mut FailSink).await;
        match reason {
            WsEndReason::SendFailed(detail) => assert!(
                detail.contains("broken pipe"),
                "the write error must be carried for the log: {detail}",
            ),
            other => panic!("a failed write must end as SendFailed, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn forwarder_reports_hub_closed_when_the_stream_ends() {
        let hub = LiveHub::new();
        let mut stream = BroadcastStream::new(hub.subscribe());
        drop(hub);
        let mut sink = CollectSink {
            messages: Vec::new(),
        };
        assert_eq!(
            forward_live_events(&mut stream, &mut sink).await,
            WsEndReason::HubClosed
        );
    }

    #[test]
    fn close_frame_carries_code_and_reason() {
        let reason = close_frame_reason(Some(axum::extract::ws::CloseFrame {
            code: 1001,
            reason: "going away".into(),
        }));
        assert_eq!(
            reason,
            WsEndReason::ClientClose {
                code: Some(1001),
                reason: "going away".to_string(),
            }
        );
        let text = reason.to_string();
        assert!(
            text.contains("1001") && text.contains("going away"),
            "the log text must show the close code and reason: {text}",
        );
    }

    #[test]
    fn close_without_frame_is_a_codeless_client_close() {
        assert_eq!(
            close_frame_reason(None),
            WsEndReason::ClientClose {
                code: None,
                reason: String::new(),
            }
        );
    }

    #[test]
    fn end_reasons_render_distinct_log_text() {
        let texts = [
            WsEndReason::ReadError("Connection reset without closing handshake".into()).to_string(),
            WsEndReason::StreamEnded.to_string(),
            WsEndReason::SendFailed("broken pipe".into()).to_string(),
            WsEndReason::HubClosed.to_string(),
        ];
        assert!(texts[0].contains("read error") && texts[0].contains("Connection reset"));
        assert!(texts[2].contains("send failed") && texts[2].contains("broken pipe"));
        let unique: std::collections::HashSet<_> = texts.iter().collect();
        assert_eq!(
            unique.len(),
            texts.len(),
            "each end reason must be distinguishable"
        );
    }
}
