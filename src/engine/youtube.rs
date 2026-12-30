use super::*;
use crate::{
    i18n::text,
    music::youtube::{Source as Login, watch_url},
};
use tokio::sync::oneshot;

const SIGN_IN_URL: &str = "https://www.youtube.com/signin";

pub(super) struct Challenge {
    pub id: u64,
    pub choice: Option<Selection>,
    pub alternate: Option<music::fallback::Miss>,
    pub check: Option<(u64, oneshot::Sender<()>)>,
}

// Only a fixed SoundCloud reason may travel to the dialog.
pub(super) fn with_alternate(error: anyhow::Error, why: anyhow::Error) -> anyhow::Error {
    match why.downcast::<music::fallback::Miss>() {
        Ok(reason) => {
            let message = format!("{error}. {reason}");
            error.context(reason).context(message)
        }
        Err(_) => error,
    }
}

impl Engine {
    // A clicked row may still be loading while the previous song plays.
    // Preserve the choice without committing a skip or stopping its predecessor.
    pub(super) fn challenge_selection(&mut self, error: &anyhow::Error) -> bool {
        let Some(s) = &self.selection else {
            return false;
        };
        if s.item.is_request() || !self.valid_choice(s) || watch_url(s.item.url()).is_none() {
            return false;
        }
        self.youtube_source = None;
        self.youtube_prompt = Some(Challenge {
            id: self.id(),
            choice: self.selection.take(),
            alternate: error.downcast_ref().copied(),
            check: None,
        });
        self.wake();
        true
    }

    fn youtube_target(&self) -> Option<(&Entry, &Challenge)> {
        let prompt = self.youtube_prompt.as_ref()?;
        let item = match &prompt.choice {
            Some(s) if self.selection.is_none() && self.valid_choice(s) => &s.item,
            None if self.paused && !self.orders.iter().any(Entry::is_request) => {
                self.current.as_ref()?
            }
            _ => return None,
        };
        Some((item, prompt))
    }

    pub(super) fn youtube_prompt_view(&self) -> Value {
        match self.youtube_target() {
            Some((entry, prompt)) => {
                let check = prompt.check.as_ref().filter(|(_, tx)| !tx.is_closed());
                json!({"id":prompt.id, "eid":entry.id, "title":string(&entry.meta, "title"),
                    "check":check.map(|(id, _)| id),
                    "alternate":prompt.alternate.map(|why| why.to_string())})
            }
            None => Value::Null,
        }
    }

    fn challenged(&self, d: &Value) -> Result<&Entry, &'static str> {
        self.youtube_target()
            .filter(|(entry, prompt)| {
                d["prompt"] == prompt.id
                    && d["instance"] == self.instance
                    && d["eid"] == entry.id
                    && self.proxy == string(&self.s, "music_proxy")
                    && !entry.is_request()
                    && entry.alternative.is_none()
                    && watch_url(entry.url()).is_some()
            })
            .map(|(entry, _)| entry)
            .ok_or_else(|| {
                text(
                    "Запрос входа устарел. Повторите воспроизведение.",
                    "This sign-in request has expired. Try playing the track again.",
                )
            })
    }

    pub(crate) async fn youtube(inner: &Shared, d: &Value) -> Result<Value, &'static str> {
        Self::youtube_with(inner, d, Login::resolve).await
    }

    pub(super) async fn youtube_with(
        inner: &Shared,
        d: &Value,
        resolve: impl AsyncFnOnce(&Login, &str, &str) -> Result<music::Track, &'static str>,
    ) -> Result<Value, &'static str> {
        if !d.as_object().is_some_and(|fields| {
            fields.keys().all(|key| {
                matches!(key.as_str(), "instance" | "eid" | "prompt" | "action")
                    || (d["action"].is_null() && matches!(key.as_str(), "source" | "remember"))
                    || (d["action"] == "cancel" && key == "check")
            })
        }) {
            return Err(text(
                "Неизвестный параметр входа",
                "Unknown sign-in parameter",
            ));
        }
        if d["action"] == "disconnect" {
            let mut e = inner.lock();
            if d["instance"] == e.instance {
                e.youtube_source = None;
                e.wake();
            }
            return Ok(json!({}));
        }
        if d["action"] == "open" {
            inner.lock().challenged(d)?;
            // Never send the challenged URL, browser choice or profile to the shell.
            if !crate::launch_url(SIGN_IN_URL).await.unwrap_or(false) {
                return Err(text(
                    "Не удалось открыть YouTube. Проверьте браузер по умолчанию в Windows.",
                    "Could not open YouTube. Check the default browser in Windows.",
                ));
            }
            return Ok(json!({}));
        }
        if d["action"] == "cancel" {
            let mut e = inner.lock();
            e.challenged(d)?;
            let check = &mut e.youtube_prompt.as_mut().unwrap().check;
            if let Some((_, stop)) = check.take_if(|(id, _)| d["check"] == *id) {
                let _ = stop.send(());
                e.events.state_changed();
                return Ok(json!({"cancelled":true}));
            }
            return Err(text(
                "Проверка уже завершена",
                "The check has already ended",
            ));
        }
        if d["action"] == "sources" {
            // Directory metadata stays out of the public state and the engine lock.
            inner.lock().challenged(d)?;
            let mut methods = music::youtube::sources().await?;
            let e = inner.lock();
            let entry = e.challenged(d)?;
            methods["video"] = json!(watch_url(entry.url()));
            return Ok(methods);
        }
        if d["action"] == "skip" {
            let mut e = inner.lock();
            e.challenged(d)?;
            if e.youtube_prompt
                .as_ref()
                .is_some_and(|p| p.choice.is_some())
            {
                // Advance from the held selection, never skip its audible predecessor.
                e.skip_live();
                e.youtube_prompt = None;
                e.wake();
            } else {
                e.command(&json!({"cmd":"skip","eid":d["eid"],"instance":d["instance"]}));
            }
            return Ok(json!({}));
        }
        let guest = d["action"] == "guest";
        if !d["action"].is_null() && !guest {
            return Err(text("Неизвестное действие", "Unknown action"));
        }
        // Multiple local docks can be showing the same challenge.
        static SIGN_IN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
        let _guard = SIGN_IN
            .try_lock()
            .map_err(|_| text("Вход уже выполняется", "Sign-in is already in progress"))?;
        let (page, proxy, interrupted) = {
            let e = inner.lock();
            let entry = e.challenged(d)?;
            (
                entry.url().to_owned(),
                e.proxy.clone(),
                e.interrupted.clone().notified_owned(),
            )
        };
        let source = if guest {
            Login::Guest
        } else if let Some(source) = Login::choose(string(d, "source")).await? {
            source
        } else {
            return Ok(json!({"cancelled":true}));
        };
        // The native picker and the helper can both outlive a song change.
        let (stop, cancelled) = oneshot::channel();
        {
            let mut e = inner.lock();
            e.challenged(d)?;
            let id = e.id();
            e.youtube_prompt.as_mut().unwrap().check = Some((id, stop));
            e.events.state_changed();
        }
        let track = tokio::select! {
            biased;
            _ = cancelled => return Ok(json!({"cancelled":true})),
            _ = interrupted => None,
            result = music::URGENT.scope(None, resolve(&source, &page, &proxy)) => Some(result),
        };
        let mut e = inner.lock();
        e.challenged(d)?;
        // A cancellation can race the helper's final response under the shared lock.
        let pending = e.youtube_prompt.as_mut().unwrap().check.take();
        e.events.state_changed();
        let (Some(_), Some(track)) = (pending, track) else {
            return Ok(json!({"cancelled":true}));
        };
        let track = track?;
        let ready = Arc::new(OnceCell::new_with(Some(Ok(Arc::new(track)))));
        if !guest && d["remember"] == true {
            e.youtube_source = Some(Arc::new(source));
        }
        // Reuse the normal play path, including policy checks and cache handling.
        if let Some(mut selection) = e.youtube_prompt.take().and_then(|p| p.choice) {
            selection.item.ready = ready;
            e.arm(selection.mode, selection.item);
        } else {
            e.current.as_mut().unwrap().ready = ready;
            e.command(&json!({"cmd":"pause","eid":d["eid"],"instance":d["instance"]}));
        }
        Ok(json!({}))
    }
}
