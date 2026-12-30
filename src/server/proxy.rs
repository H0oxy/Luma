//! Only the local settings panel may request a check of the saved route.
use super::*;
use crate::{
    i18n::text as tr,
    music::proxy::{Failure, Route},
};
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::digest::{SHA256, digest};

// Keep the binding in the same private file as the route. An older version
// or a manual edit can change the address or credentials while Luma is off.
fn binding(saved: &str) -> String {
    URL_SAFE_NO_PAD.encode(digest(&SHA256, saved.as_bytes()))
}

#[derive(serde::Serialize, Deserialize)]
struct Check {
    route: String,
    checked_at: u64,
    ms: u64,
    outcome: Result<(), Failure>,
}

impl Check {
    fn public(self) -> Value {
        json!({"status":self.outcome.err().map_or("connected", Failure::code),
               "checked_at":self.checked_at, "ms":self.ms})
    }
}

pub(super) fn describe(out: &mut Value, e: &Engine) {
    let saved = text(&e.s["music_proxy"]);
    let parsed = Route::parse(saved);
    out["proxy_revision"] = json!(e.proxy_revision);
    out["proxy_auth"] = json!(parsed.as_ref().is_some_and(Route::has_auth));
    out["proxy_invalid"] = json!(!saved.is_empty() && parsed.is_none());
    if parsed.is_some()
        && let Ok(check) = Check::deserialize(&e.s["proxy_check"])
        && check.route == binding(saved)
    {
        out["proxy_check"] = check.public();
    }
    out["music_proxy"] = json!(parsed.map(|route| route.display()).unwrap_or_default());
}

pub(super) fn changed() -> &'static str {
    tr(
        "Настройки прокси изменились. Откройте настройки заново.",
        "Proxy settings changed. Reopen settings.",
    )
}

pub(super) async fn action(State(server): State<Server>, Json(d): Json<Value>) -> Reply {
    if !d.as_object().is_some_and(|fields| {
        fields.len() == 3
            && fields.contains_key("instance")
            && fields.contains_key("revision")
            && fields.contains_key("action")
    }) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let is_current = |e: &Engine| d["instance"] == e.instance && d["revision"] == e.proxy_revision;
    let route = {
        let e = server.app.inner.lock();
        if !is_current(&e) {
            return Ok(error(changed()));
        }
        let saved = text(&e.s["music_proxy"]);
        let Some(route) = Route::parse(saved) else {
            return Ok(error(tr(
                "Сначала сохраните адрес прокси.",
                "Save a proxy address first.",
            )));
        };
        match text(&d["action"]) {
            "reveal" if route.has_auth() => return Ok(response(json!({"value":saved}))),
            "check" => route,
            _ => return Err(StatusCode::BAD_REQUEST),
        }
    };
    static CHECK: Semaphore = Semaphore::const_new(1);
    let Ok(_permit) = CHECK.try_acquire() else {
        return Ok(error(tr(
            "Проверка уже идёт.",
            "A check is already running.",
        )));
    };
    let start = Instant::now();
    let outcome = route.check().await;
    let ms = start.elapsed().as_millis() as u64;
    let mut e = server.app.inner.lock();
    if !is_current(&e) {
        return Ok(error(changed()));
    }
    Ok(record(&mut e, outcome, ms))
}

fn record(e: &mut Engine, outcome: Result<(), Failure>, ms: u64) -> Json<Value> {
    let check = Check {
        route: binding(text(&e.s["music_proxy"])),
        checked_at: std::time::UNIX_EPOCH
            .elapsed()
            .unwrap_or_default()
            .as_secs(),
        ms,
        outcome,
    };
    let saved = update_settings(e, |s| s["proxy_check"] = json!(check));
    if saved.0["ok"] != true {
        return response(json!({"status":"unsaved"}));
    }
    response(check.public())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn proxy_check_survives_restart_only_for_the_exact_saved_route() {
        let dir = tempfile::tempdir().unwrap();
        let original = "http://demo:synthetic-secret@127.0.0.1:8080";
        let (app, _) = App::new(dir.path());
        let check = {
            let mut e = app.inner.lock();
            assert_eq!(
                update_settings(&mut e, |s| s["music_proxy"] = json!(original)).0["ok"],
                true
            );
            record(&mut e, Ok(()), 152).0
        };
        assert_eq!(check["status"], "connected");
        assert!(check["checked_at"].as_u64().unwrap() > 0);
        let persisted = store::settings(dir.path());
        assert_eq!(persisted["music_proxy"], original);
        let entry = &persisted["proxy_check"];
        assert!(entry.is_object());
        for private in ["demo:", "synthetic-secret", "127.0.0.1"] {
            assert!(!entry.to_string().contains(private));
        }
        let (fresh, _) = App::new(dir.path());
        let mut e = fresh.inner.lock();
        let mut out = json!({});
        describe(&mut out, &e);
        assert_eq!(
            out["proxy_check"],
            json!({"status":"connected","ms":152,"checked_at":check["checked_at"]})
        );
        assert!(!out.to_string().contains("synthetic-secret"));
        for changed in [
            "http://demo:synthetic-secret@127.0.0.1:8081",
            "http://other:synthetic-secret@127.0.0.1:8080",
            "http://demo:changed@127.0.0.1:8080",
            "",
        ] {
            // An offline edit can leave the old record alongside different credentials.
            e.s["music_proxy"] = json!(changed);
            let mut stale = json!({});
            describe(&mut stale, &e);
            assert!(stale["proxy_check"].is_null());
            e.s["music_proxy"] = json!(original);
            let _ = update_settings(&mut e, |s| s["music_proxy"] = json!(changed));
            assert!(store::settings(dir.path()).get("proxy_check").is_none());
            let _ = update_settings(&mut e, |s| s["music_proxy"] = json!(original));
            assert!(e.s["proxy_check"].is_null());
            let _ = record(&mut e, Ok(()), 152);
        }
    }
}
