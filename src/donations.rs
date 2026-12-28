//! Only host-selected, authenticated donation feeds can submit music requests.
#[cfg(test)]
mod auth_tests;
mod credentials;
mod donatello;
mod donatepay;
mod donatex;
mod live;
mod poll;
mod rules;
#[cfg(test)]
mod tests;
use rules::Payment;
pub use rules::Rules;

use crate::{Shared, engine, store};
use anyhow::{Context, Result, ensure};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, watch};

fn services() -> [(&'static str, &'static str); 7] {
    [
        ("donationalerts", "DonationAlerts"),
        ("donatex", "DonateX"),
        ("donatty", "Donatty"),
        ("donatepay_ru", "DonatePay"),
        ("donatepay_eu", "DonatePay"),
        ("donatello", "Donatello"),
        ("local", crate::i18n::text("Бот", "Bot")),
    ]
}

struct Link {
    path: PathBuf,
    auth: Mutex<Option<(String, Instant)>>,
    key: watch::Sender<Option<String>>,
    status: Mutex<&'static str>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Request {
    pub id: String,
    name: String,
    pub label: String,
    pub user: String,
    pub query: String,
    // Older receipts kept only the parsed query, without the original command.
    #[serde(default)]
    pub roulette: Option<bool>,
    pub test: bool,
}

// Old installations saved just the completed IDs. Accepted requests now stay
// in the same journal until their terminal history record has been saved.
#[derive(Clone, Deserialize, Serialize)]
#[serde(untagged)]
enum Receipt {
    Done(String),
    Pending(Request),
}

impl Receipt {
    fn id(&self) -> &str {
        match self {
            Self::Done(id) => id,
            Self::Pending(request) => &request.id,
        }
    }
}

pub(crate) struct ReceiptBook {
    rows: Mutex<Option<VecDeque<Receipt>>>,
    path: PathBuf,
}

impl ReceiptBook {
    pub(crate) fn new(dir: &Path) -> Self {
        let path = dir.join("donation-receipts.json");
        let rows = Mutex::new(Self::load(&path));
        Self { rows, path }
    }

    fn load(path: &Path) -> Option<VecDeque<Receipt>> {
        match std::fs::read(path) {
            Ok(raw) => serde_json::from_slice(&raw).ok(),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Some(VecDeque::new()),
            Err(_) => None,
        }
    }

    fn rows(&self) -> parking_lot::MutexGuard<'_, Option<VecDeque<Receipt>>> {
        let mut rows = self.rows.lock();
        if rows.is_none() {
            *rows = Self::load(&self.path);
        }
        rows
    }

    fn pending(&self) -> Vec<Request> {
        self.rows()
            .iter()
            .flatten()
            .filter_map(|row| match row {
                Receipt::Pending(request) => Some(request.clone()),
                Receipt::Done(_) => None,
            })
            .collect()
    }

    fn is_pending(&self, id: &str) -> bool {
        self.rows()
            .iter()
            .flatten()
            .any(|row| matches!(row, Receipt::Pending(r) if r.id == id))
    }

    // Keep at most 4096 terminal IDs, but never evict an unfinished payment.
    fn trim(rows: &mut VecDeque<Receipt>) {
        let excess = rows
            .iter()
            .filter(|row| matches!(row, Receipt::Done(_)))
            .count()
            .saturating_sub(4096);
        let mut remaining = excess;
        rows.retain(|row| {
            if remaining > 0 && matches!(row, Receipt::Done(_)) {
                remaining -= 1;
                false
            } else {
                true
            }
        });
    }

    pub(crate) fn complete(&self, ids: &HashSet<&str>) -> Result<()> {
        if ids.is_empty() {
            return Ok(());
        }
        let mut rows = self.rows();
        let saved = rows
            .as_mut()
            .context("Could not read the donation history")?;
        let mut next = saved.clone();
        let mut changed = false;
        for row in &mut next {
            if matches!(row, Receipt::Pending(_)) && ids.contains(row.id()) {
                *row = Receipt::Done(row.id().to_owned());
                changed = true;
            }
        }
        if changed {
            Self::trim(&mut next);
            store::write_synced_json(&self.path, &next)?;
            *saved = next;
        }
        Ok(())
    }
}

pub struct Hub {
    inner: Shared,
    links: BTreeMap<&'static str, Link>,
    enabled: watch::Sender<bool>,
    dx: Mutex<donatex::Session>,
    dx_rotation: tokio::sync::Mutex<()>,
    last: Mutex<String>,
    stop: tokio::sync::Notify,
    tx: mpsc::Sender<Request>,
    rx: Mutex<Option<mpsc::Receiver<Request>>>,
    receipts: Arc<ReceiptBook>,
}

pub(super) struct Sink {
    hub: Arc<Hub>,
    provider: &'static str,
}

impl Sink {
    fn connected(&self) {
        *self.hub.links[self.provider].status.lock() = "online";
    }
    // A polled feed can retry a local failure before advancing its cursor.
    fn event(&self, data: &Value) -> bool {
        if let Some(payment) = Payment::read(self.provider, data)
            && let Err(err) = self.hub.submit(self.provider, payment)
        {
            *self.hub.last.lock() =
                crate::tr!("Донат не принят · {err}", "Donation rejected · {err}");
            return false;
        }
        true
    }
}

impl Hub {
    pub fn new(inner: Shared) -> Arc<Self> {
        let dir = inner.lock().dir.clone();
        let enabled = inner.lock().s["donation_rules"]["enabled"] == true;
        let mut dx = donatex::Session::default();
        let links = services()
            .into_iter()
            .map(|(provider, _)| {
                let path = dir.join(format!("donations-{provider}"));
                let (token, status) = match credentials::read(&path) {
                    Ok(Some(v)) if provider == "donatex" && v.is_object() => match dx.restore(v) {
                        Ok(key) => (Some(key), "waiting"),
                        Err(_) => (None, "vault"),
                    },
                    Ok(Some(v)) => (v.as_str().map(str::to_owned), "waiting"),
                    Ok(None) => (None, "off"),
                    Err(_) => (None, "vault"),
                };
                (
                    provider,
                    Link {
                        path,
                        auth: Mutex::new(None),
                        key: watch::channel(token).0,
                        status: Mutex::new(status),
                    },
                )
            })
            .collect();
        let receipts = inner.lock().donation_receipts.clone();
        let (tx, rx) = mpsc::channel(64);
        Arc::new(Self {
            inner,
            links,
            enabled: watch::channel(enabled).0,
            dx: Mutex::new(dx),
            dx_rotation: Default::default(),
            last: Mutex::default(),
            stop: Default::default(),
            tx,
            rx: Mutex::new(Some(rx)),
            receipts,
        })
    }

    pub fn set_enabled(&self, value: bool) {
        self.enabled.send_if_modified(|old| {
            let changed = *old != value;
            *old = value;
            changed
        });
    }

    pub fn start(self: &Arc<Self>) -> tokio::task::JoinHandle<Result<()>> {
        let rx = self.rx.lock().take().unwrap();
        tokio::spawn(self.clone().run(rx))
    }

    pub async fn shutdown(&self, worker: tokio::task::JoinHandle<Result<()>>) -> Result<()> {
        self.stop.notify_one();
        worker.await?
    }

    async fn run(self: Arc<Self>, mut rx: mpsc::Receiver<Request>) -> Result<()> {
        let mut feeds = tokio::task::JoinSet::new();
        for (provider, _) in services() {
            if provider != "local" {
                feeds.spawn(self.clone().follow(provider));
            }
        }
        feeds.spawn(self.clone().retry_donatex_saves());
        let mut waiting = Vec::new();
        let mut handled = HashSet::new();
        let mut recovery = VecDeque::new();
        let mut retry = tokio::time::interval(Duration::from_secs(3));
        loop {
            let recovering = !recovery.is_empty();
            let r = tokio::select! {
                biased;
                _ = self.stop.notified() => break,
                r = async { recovery.pop_front().unwrap() }, if recovering => r,
                _ = retry.tick() => {
                    if self.inner.lock().history_available() {
                        let pending = self.receipts.pending();
                        handled.retain(|id| pending.iter().any(|r| &r.id == id));
                        recovery.extend(pending.into_iter().filter(|r| !handled.contains(&r.id)));
                    }
                    continue;
                }
                Some(r) = rx.recv() => r,
            };
            let eligible = {
                let mut e = self.inner.lock();
                e.history_available() && !e.donation_recorded(&r.id)
            };
            if !eligible || !self.receipts.is_pending(&r.id) || !handled.insert(r.id.clone()) {
                continue;
            }
            let name = r.name.clone();
            // Keep the original until the engine has either queued the track or
            // recorded its refusal. Never block exit on a catalogue lookup.
            let result = tokio::select! {
                biased;
                _ = self.stop.notified() => {
                    waiting.push(r);
                    break;
                }
                result = engine::donation(self.inner.clone(), &r) => result,
            };
            let status = match result {
                Ok(()) => crate::tr!("{name} · Трек в очереди", "{name} · Track queued"),
                Err(e) => {
                    let reason = crate::tr!(
                        "{name} · Заказ не принят. {e}",
                        "{name} · Request rejected. {e}"
                    );
                    self.inner.lock().notice(reason.clone());
                    reason
                }
            };
            *self.last.lock() = status;
        }
        // close rejects new permits, recv waits for a submission that already
        // reserved space and is still committing its receipt on disk.
        rx.close();
        // A refresh can spend the previous token before its response arrives.
        // Wait for that bounded exchange and prevent another one during shutdown.
        let _rotation = self.dx_rotation.lock().await;
        feeds.shutdown().await;
        while rx.recv().await.is_some() {}
        // Include recovered requests and submissions not yet handled, but never
        // write a second result for a donation already settled in history.
        for r in self.receipts.pending() {
            if !handled.contains(&r.id) && !self.inner.lock().donation_recorded(&r.id) {
                waiting.push(r);
            }
        }
        self.inner.lock().interrupt_donations(waiting);
        self.flush_donatex()
    }

    async fn follow(self: Arc<Self>, provider: &'static str) {
        let link = &self.links[provider];
        let mut key = link.key.subscribe();
        let mut enabled = self.enabled.subscribe();
        let sink = Sink {
            hub: self.clone(),
            provider,
        };
        let mut delay = 2;
        loop {
            let token = key.borrow_and_update().clone();
            let active = *enabled.borrow_and_update();
            let Some(token) = token.filter(|_| active) else {
                tokio::select! { _=key.changed()=>{}, _=enabled.changed()=>{} }
                delay = 2;
                continue;
            };
            *link.status.lock() = "connecting";
            let started = Instant::now();
            let failed_refresh = if provider == "donatex" {
                match donatex::renew(&self, &token, donatex::TOKEN_URL).await {
                    Ok(true) => continue,
                    Ok(false) => false,
                    Err(_) => true,
                }
            } else {
                false
            };
            if !failed_refresh {
                tokio::select! {
                    biased;
                    _=key.changed()=>{delay=2;continue;}
                    _=enabled.changed()=>{delay=2;continue;}
                    _=live::listen(&sink,&token)=>{}
                }
            }
            if started.elapsed() > Duration::from_secs(60) {
                delay = 2;
            }
            *link.status.lock() = if failed_refresh { "renew" } else { "retry" };
            tokio::select! {
                _=key.changed()=>delay=2,
                _=enabled.changed()=>delay=2,
                _=tokio::time::sleep(Duration::from_secs(delay))=>delay=(delay*2).min(60),
            }
        }
    }

    pub fn summary(&self) -> Value {
        let receipts_ready = self.receipts.rows().is_some();
        let unsaved = self.dx.lock().unsaved();
        let (instance, port, history_blocked) = {
            let mut e = self.inner.lock();
            (
                e.instance,
                e.s["port"].as_u64().unwrap_or(8735),
                !e.history_available(),
            )
        };
        let mut sources = json!({});
        for (provider, link) in &self.links {
            let saved = link.key.borrow().is_some();
            let reported = *link.status.lock();
            let status = match (saved, reported) {
                (false, "vault") => "vault",
                (false, _) => "off",
                (true, _) if !*self.enabled.borrow() => "paused",
                (true, _) if *provider == "local" => "online",
                _ => reported,
            };
            sources[*provider] = json!({"saved":saved,"status":status});
        }
        sources["donatex"]["unsaved"] = json!(unsaved);
        json!({"instance":instance,"sources":sources,"last":*self.last.lock(),
          "receipts_ready":receipts_ready, "history_blocked":history_blocked,
          "redirect":format!("http://127.0.0.1:{port}/donations/auth"),
          "donatex_redirect":donatex::redirect(port),
          "endpoint":format!("http://127.0.0.1:{port}/api/donations/incoming")})
    }

    pub fn configure(&self, d: &Value) -> Result<Value> {
        let action = d["action"].as_str().unwrap_or_default();
        let provider = d["provider"].as_str().unwrap_or_default();
        let link = self
            .links
            .get(provider)
            .context(crate::i18n::text("Неизвестный сервис", "Unknown service"))?;
        if action == "oauth" && provider == "donatex" {
            return self.authorize_donatex(d["client_id"].as_str().unwrap_or_default());
        }
        if action == "oauth" {
            ensure!(
                provider == "donationalerts",
                crate::i18n::text(
                    "Сервис не поддерживает вход через браузер",
                    "This service does not support browser sign-in"
                )
            );
            let id = d["client_id"].as_str().unwrap_or_default().trim();
            ensure!(
                !id.is_empty() && id.len() <= 32 && id.bytes().all(|c| c.is_ascii_digit()),
                crate::i18n::text("Укажите числовой Client ID", "Enter a numeric Client ID")
            );
            let nonce = format!("{:032x}", rand::random::<u128>());
            let mut url = url::Url::parse("https://www.donationalerts.com/oauth/authorize")?;
            url.query_pairs_mut()
                .append_pair("client_id", id)
                .append_pair("response_type", "token")
                .append_pair("redirect_uri", self.summary()["redirect"].as_str().unwrap())
                .append_pair("scope", "oauth-user-show oauth-donation-subscribe")
                .append_pair("state", &nonce);
            *link.auth.lock() = Some((nonce, Instant::now()));
            crate::open_url(url.as_str());
            return Ok(json!({}));
        }
        // Keep validation, the vault operation and publication in order for
        // this provider, even when two docks submit changes concurrently.
        let mut auth = link.auth.lock();
        if action == "callback" {
            ensure!(
                provider == "donationalerts"
                    && auth
                        .as_ref()
                        .is_some_and(|(key, start)| start.elapsed() < Duration::from_secs(600)
                            && d["state"] == *key),
                crate::i18n::text(
                    "Начните вход заново из плеера",
                    "Restart sign-in from the player"
                )
            );
        }
        *auth = None;
        let dx = (provider == "donatex").then(|| self.dx.lock());
        if action == "disconnect" {
            credentials::delete(&link.path).context(crate::i18n::text(
                "Не удалось удалить ключ из Windows",
                "Could not delete the key from Windows",
            ))?;
            link.key.send_replace(None);
            *link.status.lock() = "off";
        } else {
            ensure!(
                matches!(action, "connect" | "callback"),
                crate::i18n::text("Неизвестное действие", "Unknown action")
            );
            let token = d["token"].as_str().unwrap_or_default().trim();
            ensure!(
                (8..=2400).contains(&token.len())
                    && token.bytes().all(|b| b.is_ascii_graphic())
                    && (!token.contains("://")
                        || provider == "donatello" && poll::widget_key(token).is_some()),
                crate::i18n::text(
                    "Укажите ключ без пробелов и адреса сайта",
                    "Enter the key without spaces or a website address"
                )
            );
            ensure!(
                provider != "local" || token.len() >= 32,
                crate::i18n::text(
                    "Для бота нужен ключ от 32 символов",
                    "The bot key must be at least 32 characters long"
                )
            );
            credentials::write(&link.path, &json!(token)).context(crate::i18n::text(
                "Не удалось сохранить ключ в Windows",
                "Could not save the key in Windows",
            ))?;
            *link.status.lock() = "waiting";
            link.key.send_replace(Some(token.to_owned()));
        }
        if let Some(mut session) = dx {
            session.reset();
        }
        Ok(json!({}))
    }

    pub fn local(&self, auth: &str, d: &Value) -> Result<Value> {
        let token = self.links["local"].key.borrow();
        ensure!(
            token
                .as_ref()
                .is_some_and(|key| auth.strip_prefix("Bearer ") == Some(key.as_str())),
            crate::i18n::text("Неверный ключ бота", "Invalid bot key")
        );
        let event = Payment::read("local", d).context(crate::i18n::text(
            "Проверьте поля доната",
            "Check the donation details",
        ))?;
        self.submit("local", event)
    }

    pub fn preview(&self, d: &Value) -> Result<Value> {
        let e = self.inner.lock();
        let rules = Rules::parse(&d["rules"])?;
        let payment = Payment::read("local", &d["sample"]).context(crate::i18n::text(
            "Проверьте пример",
            "Check the sample donation",
        ))?;
        let (query, _) = rules.select(&payment, &e.s)?;
        Ok(json!({"query":query}))
    }

    fn submit(&self, provider: &'static str, payment: Payment) -> Result<Value> {
        let (query, roulette) = {
            let mut e = self.inner.lock();
            let rules = Rules::parse(&e.s["donation_rules"])?;
            ensure!(
                rules.enabled,
                crate::i18n::text(
                    "Заказы за донаты отключены",
                    "Donation requests are disabled"
                )
            );
            if payment.donatex_test && !rules.donatex_tests {
                *self.last.lock() = crate::i18n::text(
                    "Тест DonateX пропущен. Приём тестовых донатов выключен.",
                    "Skipped the DonateX test. Test donations are disabled.",
                )
                .into();
                return Ok(json!({"accepted":false}));
            }
            match rules.select(&payment, &e.s) {
                Ok(query) => {
                    ensure!(
                        e.history_available(),
                        crate::i18n::text(
                            "История заказов недоступна",
                            "Request history is unavailable"
                        )
                    );
                    query
                }
                Err(err) => {
                    *self.last.lock() = crate::tr!("Без заказа · {err}", "No request · {err}");
                    return Ok(json!({"accepted":false,"reason":err.to_string()}));
                }
            }
        };
        // Test receipts must never suppress a payment with the same provider ID.
        let namespace = if payment.donatex_test {
            "donatex-test"
        } else {
            provider
        };
        let id = format!("{namespace}/{}", payment.id);
        let mut receipts = self.receipts.rows();
        let seen = receipts.as_mut().context(crate::i18n::text(
            "Не удалось прочитать историю донатов",
            "Could not read the donation history",
        ))?;
        if seen.iter().any(|row| row.id() == id) {
            return Ok(json!({"accepted":false,"duplicate":true}));
        }
        let permit = self.tx.try_reserve().context(crate::i18n::text(
            "Очередь проверок заполнена",
            "The verification queue is full",
        ))?;
        let name = if payment.donatex_test {
            crate::i18n::text("Тест DonateX", "DonateX test")
        } else {
            services()
                .into_iter()
                .find(|(k, _)| *k == provider)
                .unwrap()
                .1
        };
        let request = Request {
            id,
            name: name.into(),
            label: format!("{name} · {} {}", payment.amount, payment.currency),
            test: payment.donatex_test,
            user: payment.user,
            query,
            roulette: Some(roulette),
        };
        // A crash after this write no longer loses the accepted request.
        ensure!(
            seen.iter()
                .filter(|row| matches!(row, Receipt::Pending(_)))
                .count()
                < 4096,
            "Too many unfinished donation requests"
        );
        let mut next = seen.clone();
        next.push_back(Receipt::Pending(request.clone()));
        ReceiptBook::trim(&mut next);
        store::write_synced_json(&self.receipts.path, &next).context(crate::i18n::text(
            "Не удалось сохранить номер доната",
            "Could not save the donation ID",
        ))?;
        *seen = next;
        *self.last.lock() = crate::i18n::text("Проверяю трек…", "Checking the track…").into();
        permit.send(request);
        Ok(json!({"accepted":true}))
    }
}
