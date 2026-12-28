mod chat;
use super::{Api, MAX_ORDERS, Twitch};
use anyhow::{Context, Result, bail, ensure};
use futures_util::{SinkExt, StreamExt, stream};
use reqwest::Method;
use serde_json::{Value, json};
use std::{collections::VecDeque, time::Duration};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{Instant, sleep, sleep_until, timeout, timeout_at},
};
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async, tungstenite::Message};

const WS_URL: &str = "wss://eventsub.wss.twitch.tv/ws";
const SUBSCRIPTION: &str = "channel.channel_points_custom_reward_redemption.add";
const UPDATE: &str = "channel.channel_points_custom_reward_redemption.update";
// Leave a small margin before Twitch's ten-second first-subscription deadline.
const SUBSCRIBE_TIMEOUT: Duration = Duration::from_secs(9);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Order = (String, String, Option<(String, super::access::Audience)>);
type Queue = mpsc::Sender<Order>;

pub(super) fn viewer(event: &Value) -> (String, String) {
    let user = event["user_name"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or_else(|| event["user_login"].as_str())
        .unwrap_or("?");
    let text = event["user_input"].as_str().unwrap_or("");
    (
        user.chars().take(50).collect(),
        text.chars().take(500).collect(),
    )
}

// Read the socket throughout the Helix scan. Announce receipt immediately but
// merge by purchase time before handing orders to validation.
pub(super) struct Inbox<'a> {
    tx: &'a Queue,
    staged: Vec<(Option<OffsetDateTime>, Order)>,
    collecting: bool,
}

impl<'a> Inbox<'a> {
    pub(super) fn new(tx: &'a Queue) -> Self {
        Self {
            tx,
            staged: Vec::new(),
            collecting: false,
        }
    }

    fn offer(&mut self, tw: &Twitch, event: &Value) {
        let Some(order) = tw.redeem(event) else {
            return;
        };
        let full = tw.engine.lock().order_count() > MAX_ORDERS;
        if self.collecting {
            let stamp = event["redeemed_at"]
                .as_str()
                .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok());
            if full {
                let paid = tw.engine.lock().already_fulfilled(&order.0);
                let Some(later) = self.displace_refundable(tw, stamp, paid) else {
                    tw.overflow(&order.0);
                    return;
                };
                tw.overflow(&later.0);
            }
            self.staged.push((stamp, order));
        } else if full {
            tw.overflow(&order.0);
        } else if let Err(e) = self.tx.try_send(order) {
            tw.overflow(&e.into_inner().0);
        }
    }

    // A confirmed charge cannot be undone. Among refundable requests keep
    // the earliest ones. Never displace a purchase outside this scan.
    fn displace_refundable(
        &mut self,
        tw: &Twitch,
        stamp: Option<OffsetDateTime>,
        paid: bool,
    ) -> Option<Order> {
        let state = tw.state.lock();
        let (index, _) = self
            .staged
            .iter()
            .enumerate()
            .filter(|(_, (at, order))| {
                (paid || stamp.is_some() && *at > stamp)
                    && state
                        .pending
                        .get(&order.0)
                        .is_some_and(|p| p.answer.is_none())
            })
            .max_by_key(|(_, (at, _))| *at)?;
        Some(self.staged.remove(index).1)
    }

    pub(super) fn merge(&mut self, tw: &Twitch, missed: Vec<Value>) {
        self.collecting = true;
        for event in missed {
            self.offer(tw, &event);
        }
        self.staged.sort_by_key(|(stamp, _)| *stamp);
        for (_, order) in self.staged.drain(..) {
            if let Err(e) = self.tx.try_send(order) {
                tw.overflow(&e.into_inner().0);
            }
        }
        self.collecting = false;
    }
}

pub(super) struct Connection {
    socket: Socket,
    wait: Duration,
    id: String,
    pending: VecDeque<Value>,
}

impl Connection {
    pub(super) async fn next_frame(&mut self) -> Result<Value> {
        if let Some(data) = self.pending.pop_front() {
            Ok(data)
        } else {
            frame(&mut self.socket).await
        }
    }
}

async fn frame(socket: &mut Socket) -> Result<Value> {
    loop {
        match socket
            .next()
            .await
            .context(crate::i18n::text("Нет связи", "Connection lost"))??
        {
            Message::Text(text) => return Ok(serde_json::from_str(&text)?),
            Message::Close(Some(close)) => {
                bail!("WebSocket close {}: {}", close.code, close.reason)
            }
            Message::Close(None) => {
                bail!(crate::i18n::text("Соединение закрыто", "Connection closed"))
            }
            // Tungstenite queues the Pong automatically on receipt of Ping.
            Message::Ping(_) => socket.flush().await?,
            _ => continue,
        }
    }
}

async fn open(url: &str) -> Result<Connection> {
    let (mut socket, _) = connect_async(url).await?;
    let data = frame(&mut socket).await?;
    ensure!(
        data["metadata"]["message_type"] == "session_welcome",
        crate::i18n::text(
            "Twitch не подтвердил подключение",
            "Twitch did not confirm the connection"
        )
    );
    let session = &data["payload"]["session"];
    let seconds = session["keepalive_timeout_seconds"]
        .as_u64()
        .unwrap_or(10)
        .clamp(1, 600);
    let id = session["id"]
        .as_str()
        .context(crate::i18n::text("Нет ID сессии", "Missing session ID"))?
        .to_owned();
    Ok(Connection {
        socket,
        wait: Duration::from_secs(seconds + 5),
        id,
        pending: VecDeque::new(),
    })
}

// Prefer verifying the grant before opening the socket. An OAuth outage
// does not prove that the current token is invalid; Helix can still work.
// Read the socket throughout subscription so Ping and early events are handled.
pub(super) async fn subscribe_socket(
    api: &Api,
    url: &str,
    subscriptions: &[(&str, Value)],
    subscribe_timeout: Duration,
) -> Result<Connection> {
    match timeout(Duration::from_secs(3), api.revalidate()).await {
        Ok(Ok(true)) => {}
        Ok(Ok(false)) => {
            api.recheck.notify_one();
            bail!(crate::i18n::text(
                "Требуется повторная авторизация",
                "Sign in again"
            ));
        }
        Ok(Err(e)) if e.is::<super::api::ClientIssue>() => {
            api.recheck.notify_one();
            return Err(e);
        }
        _ => api.recheck.notify_one(),
    }
    let mut conn = timeout(Duration::from_secs(15), open(url)).await??;
    for (kind, condition) in subscriptions {
        let subscribe = timeout(
            subscribe_timeout,
            api.request(
                Method::POST,
                "/eventsub/subscriptions",
                &[],
                json!({
                    "type":kind, "version":"1", "condition":condition,
                    "transport":{"method":"websocket","session_id":conn.id},
                }),
            ),
        );
        tokio::pin!(subscribe);
        loop {
            tokio::select! {
                result = &mut subscribe => {
                    result.context("EventSub subscription timed out")??;
                    break;
                }
                data = frame(&mut conn.socket) => {
                    let data = data?;
                    if data["metadata"]["message_type"] == "revocation"
                        && data["payload"]["subscription"]["status"] == "authorization_revoked"
                    {
                        api.recheck.notify_one();
                    }
                    if data["metadata"]["message_type"] != "session_keepalive" {
                        // Do not lose events arriving after the first subscription.
                        ensure!(conn.pending.len() < 512, "EventSub initial inbox full");
                        conn.pending.push_back(data);
                    }
                }
            }
        }
    }
    Ok(conn)
}

async fn handoff_socket(
    old: &mut Connection,
    url: &str,
    mut receive: impl FnMut(Value),
) -> Result<Connection> {
    // Drain early events before starting the new connection. Twitch can
    // deliver notifications on the old socket throughout the handoff.
    for data in old.pending.drain(..) {
        receive(data);
    }
    let welcome = timeout(Duration::from_secs(25), open(url));
    tokio::pin!(welcome);
    loop {
        tokio::select! {
            result = &mut welcome => return result?,
            msg = frame(&mut old.socket) => match msg {
                Ok(data) => receive(data),
                Err(_) => return welcome.await?,
            }
        }
    }
}

impl Twitch {
    pub(super) async fn listen(&self, api: &Api) {
        let (tx, rx) = mpsc::channel::<Order>(MAX_ORDERS);
        // buffered() polls both lookups concurrently but yields results in FIFO order.
        let consume = async {
            let checks = stream::unfold(rx, |mut rx| async move {
                rx.recv().await.map(|order| (order, rx))
            })
            .map(|(id, text, check)| async move {
                let canceled = std::sync::Arc::new(tokio::sync::Notify::new());
                if let Some(p) = self.state.lock().pending.get_mut(&id) {
                    p.cancel = Some(canceled.clone());
                }
                tokio::select! {
                    _ = canceled.notified() => None,
                    result = async {
                        api.check_spin(check).await?;
                        crate::engine::validate(self.engine.clone(), id.clone(), text.clone()).await
                    } =>
                        Some((id, text, result)),
                }
            })
            .buffered(2);
            tokio::pin!(checks);
            while let Some(checked) = checks.next().await {
                if let Some((id, text, result)) = checked {
                    self.engine.lock().commit_order(id, text, result);
                }
            }
        };
        let network = async {
            let mut first = true;
            let mut delay = 1;
            loop {
                let result = async {
                    {
                        let _guard = self.commands.lock().await;
                        self.refresh(api).await?;
                    }
                    if first {
                        self.restore(api).await?;
                        first = false;
                    }
                    self.session(api, WS_URL, &tx).await
                }
                .await;
                let Err(e) = result else { return }; // authorization revoked
                {
                    let mut state = self.state.lock();
                    if state.online {
                        delay = 1;
                    }
                    state.online = false;
                }
                if e.is::<super::api::PointsUnavailable>() {
                    // Returning from listen would revoke the whole login. Park only
                    // the rewards listener until an explicit retry or logout.
                    let retry = std::sync::Arc::new(tokio::sync::Notify::new());
                    self.state.lock().points_retry = Some(retry.clone());
                    self.engine.lock().events.state_changed();
                    retry.notified().await;
                    delay = 1;
                    continue;
                }
                self.notice(format!("EventSub: {e}"));
                sleep(Duration::from_secs(delay)).await;
                delay = (delay * 2).min(30);
            }
        };
        tokio::select! {
            _ = network => (),
            _ = consume => unreachable!(),
        }
    }

    pub(super) async fn subscribe(&self, api: &Api, url: &str) -> Result<Connection> {
        let condition = json!({"broadcaster_user_id":api.bid});
        let conn = subscribe_socket(
            api,
            url,
            &[(SUBSCRIPTION, condition.clone()), (UPDATE, condition)],
            SUBSCRIBE_TIMEOUT,
        )
        .await?;
        self.state.lock().online = true;
        Ok(conn)
    }

    pub(super) async fn session(&self, api: &Api, url: &str, tx: &Queue) -> Result<()> {
        let mut conn = self.subscribe(api, url).await?;
        let mut inbox = Inbox::new(tx);
        let mut retry = false;
        let mut next_scan = Instant::now();
        let mut deadline = Instant::now() + conn.wait;
        let mut scan = Box::pin(self.scan(api));
        inbox.collecting = true;
        let result = async {
            loop {
                tokio::select! {
                    (missed, partial) = &mut scan, if inbox.collecting => {
                        inbox.merge(self, missed);
                        if partial && !retry {
                            self.notice(crate::i18n::text(
                                "Не все награды удалось сверить. Повторю автоматически",
                                "Could not verify all rewards. Retrying automatically",
                            ));
                        }
                        retry = partial;
                        next_scan = Instant::now() + Duration::from_secs(30);
                    }
                    _ = self.rescan.notified(), if !inbox.collecting => {
                        scan = Box::pin(self.scan(api));
                        inbox.collecting = true;
                    }
                    _ = sleep_until(next_scan), if retry && !inbox.collecting => {
                        scan = Box::pin(self.scan(api));
                        inbox.collecting = true;
                    }
                    data = timeout_at(deadline, conn.next_frame()) => {
                        let data = data??;
                        let payload = &data["payload"];
                        match data["metadata"]["message_type"].as_str() {
                            Some("notification") => self.notification(payload, &mut inbox),
                            Some("session_reconnect") => {
                                let url = payload["session"]["reconnect_url"].as_str().context(crate::i18n::text(
                                    "Нет адреса переноса сессии",
                                    "Missing session reconnect URL",
                                ))?;
                                ensure!(url.starts_with("wss://"), crate::i18n::text(
                                    "Некорректный адрес переноса сессии",
                                    "Invalid session reconnect URL",
                                ));
                                conn = self.handoff(&mut conn, url, &mut inbox).await?;
                            }
                            Some("revocation") if payload["subscription"]["status"] == "authorization_revoked" => {
                                // A single subscription is not proof that the OAuth grant is invalid.
                                api.recheck.notify_one();
                                bail!("Twitch: authorization_revoked");
                            },
                            Some("revocation") => bail!(crate::i18n::text(
                                "Подписка отозвана Twitch",
                                "Twitch revoked the subscription",
                            )),
                            _ => (),
                        }
                        deadline = Instant::now() + conn.wait;
                    }
                }
            }
        }.await;
        // A socket can close while the scan is in flight. Its live reservations
        // must not be stranded (the next scan would skip them as duplicates).
        if result.is_err() && inbox.collecting {
            inbox.merge(self, Vec::new());
        }
        result
    }

    pub(super) async fn handoff(
        &self,
        old: &mut Connection,
        url: &str,
        inbox: &mut Inbox<'_>,
    ) -> Result<Connection> {
        handoff_socket(old, url, |data| {
            if data["metadata"]["message_type"] == "notification" {
                self.notification(&data["payload"], inbox);
            } else if data["metadata"]["message_type"] == "revocation"
                && data["payload"]["subscription"]["status"] == "authorization_revoked"
                && let Some(api) = self.state.lock().api.clone()
            {
                api.recheck.notify_one();
            }
        })
        .await
    }

    pub(super) fn notification(&self, payload: &Value, inbox: &mut Inbox<'_>) {
        let event = &payload["event"];
        if let Some(bid) = event["broadcaster_user_id"].as_str()
            && self
                .state
                .lock()
                .api
                .as_ref()
                .is_none_or(|api| api.bid != bid)
        {
            return;
        }
        match payload["subscription"]["type"].as_str() {
            Some(SUBSCRIPTION) => inbox.offer(self, event),
            Some(UPDATE) => {
                let (Some(id), Some(rid)) = (event["id"].as_str(), event["reward"]["id"].as_str())
                else {
                    return;
                };
                let Some(api) = self.state.lock().api.clone() else {
                    return;
                };
                let saved = self.engine.lock().pending_decision(id);
                let known = {
                    let state = self.state.lock();
                    match state.pending.get(id) {
                        Some(p) if p.rid != rid => return,
                        Some(_) => true,
                        None if !state.rewards.iter().any(|r| r["id"] == rid) => return,
                        None => state.seen.contains(id) || saved.is_some(),
                    }
                };
                if saved.is_some_and(|decision| !decision.matches(&api, rid)) {
                    return;
                }
                match event["status"].as_str() {
                    Some("canceled" | "CANCELED") => {
                        inbox.staged.retain(|(_, order)| order.0 != id);
                        self.confirm(id, false);
                    }
                    Some("fulfilled" | "FULFILLED") if known => self.confirm(id, true),
                    Some("fulfilled" | "FULFILLED") => self.early_fulfillment(id),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn early_fulfillment(&self, oid: &str) {
        // The two subscriptions can arrive out of order. An early fulfillment
        // prevents refunds, but must not suppress the subsequent add event.
        let mut state = self.state.lock();
        let early = &mut state.fulfilled_before_add;
        if !early.iter().any(|id| id == oid) {
            if early.len() >= MAX_ORDERS {
                early.pop_front();
            }
            early.push_back(oid.to_owned());
        }
    }

    fn overflow(&self, oid: &str) {
        self.engine.lock().reject_order(
            oid,
            crate::i18n::text("Слишком много заказов", "Too many requests"),
        );
        self.answer(oid, false);
    }

    // Twitch can deliver the same purchase several times, including across reconnects.
    pub(super) fn redeem(&self, event: &Value) -> Option<Order> {
        let rid = event["reward"]["id"].as_str()?;
        let oid = event["id"].as_str()?;
        let api = {
            let state = self.state.lock();
            if !state.rewards.iter().any(|r| r["id"] == rid) {
                return None;
            }
            state.api.clone()?
        };
        let saved = self.engine.lock().pending_decision(oid);
        if saved
            .as_ref()
            .is_some_and(|decision| !decision.matches(&api, rid))
            || !self.reserve(oid, rid)
        {
            return None;
        }
        if matches!(event["status"].as_str(), Some("canceled" | "CANCELED")) {
            self.confirm(oid, false);
            return None;
        }
        let fulfilled = matches!(event["status"].as_str(), Some("fulfilled" | "FULFILLED"));
        // A redelivery can beat the exact lookup during a reconnect.
        if let Some(decision) = saved {
            if fulfilled {
                self.confirm(oid, true);
            } else {
                self.answer(oid, decision.played);
            }
            return None;
        }
        let (user, text) = viewer(event);
        let mut engine = self.engine.lock();
        engine.receive_twitch(oid, &user, &text, Some(super::Reward::new(&api, rid)));
        let selection = engine.prepare_redemption(oid, event["user_id"].as_str(), rid, text);
        drop(engine);
        let early = {
            let mut state = self.state.lock();
            let ids = &mut state.fulfilled_before_add;
            let len = ids.len();
            ids.retain(|id| id != oid);
            ids.len() != len
        };
        if early || fulfilled {
            self.confirm(oid, true);
        }
        match selection {
            Ok((query, check)) => Some((oid.to_owned(), query, check)),
            Err(error) => {
                self.engine.lock().reject_order(oid, &error.to_string());
                None
            }
        }
    }
}
