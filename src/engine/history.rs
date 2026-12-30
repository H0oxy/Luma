//! Keep a complete rescue copy if the primary file cannot be replaced.
//! Never overwrite an unreadable history with an empty list.
use super::*;
use crate::twitch::{Decision, Reward};
use std::fs;

// Both outcomes have a current snapshot. Only an Err from persist_history
// means the decisions could not be saved for the next launch.
enum HistorySave {
    Complete,
    Retry(anyhow::Error),
}

fn decision(row: &Value) -> Decision {
    // Older players only saved the redemption ID.
    let reward = match (row["broadcaster_id"].as_str(), row["reward_id"].as_str()) {
        (Some(bid), Some(rid)) => Some(Reward {
            broadcaster_id: bid.to_owned(),
            reward_id: rid.to_owned(),
        }),
        _ => None,
    };
    Decision {
        played: row["decision"] == "played",
        reward,
    }
}

fn read_rows(path: &Path) -> Result<Option<VecDeque<Value>>> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    let rows: VecDeque<Value> = serde_json::from_slice(&bytes)?;
    anyhow::ensure!(
        rows.iter().all(|v| v.is_object()
            && v["id"].as_u64().is_some_and(|n| n < (1u64 << 53))
            && v["status"].is_string()
            && (v["status"] != "pending"
                || (!string(v, "oid").is_empty()
                    && matches!(string(v, "decision"), "played" | "refund" | "refused")))),
        crate::i18n::text("Неверная запись в истории", "Invalid history entry")
    );
    Ok(Some(rows))
}

impl Engine {
    // Never replay the viewer's identity, payment or redemption decision.
    pub fn history_track(&self, d: &Value) -> Option<Value> {
        if d["instance"] != self.instance {
            return None;
        }
        match (d.get("hid"), d.get("session")) {
            (Some(hid), None) => {
                let row = self.log.iter().find(|row| row["id"] == *hid)?;
                let url = row["url"].as_str().filter(|s| !s.is_empty())?;
                Some(
                    json!({"url":url,"title":row["title"],"artist":row["artist"],
                    "thumbnail":row["thumbnail"],"duration":row["duration"]}),
                )
            }
            (None, Some(id)) => {
                self.airtime_track(id.as_str()?, d["index"].as_u64()?.try_into().ok()?)
            }
            _ => None,
        }
    }

    pub(super) fn play_history(&mut self, d: &Value) -> Value {
        let Some(meta) = self.history_track(d) else {
            return json!({"error":crate::i18n::text("Нет в истории", "Not in history")});
        };
        if let Err(err) = music::allow(string(&meta, "url"), &self.s) {
            return json!({"error":err.to_string()});
        }
        let item = match self.manual_entry(meta, None) {
            Ok(item) => item,
            Err(error) => return error,
        };
        if self.playback.live() {
            self.arm(Mode::History, item);
        } else {
            self.play_selected(item);
        }
        json!({})
    }

    pub(super) fn load_history(&mut self) {
        let saved = read_rows(&self.dir.join("history.pending.json")).and_then(|rescue| {
            if let Some(rows) = rescue {
                self.history_dirty = true;
                Ok(rows)
            } else {
                Ok(read_rows(&self.dir.join("history.json"))?.unwrap_or_default())
            }
        });
        match saved {
            Ok(mut rows) => {
                self.history_blocked = false;
                Self::trim_history(&mut rows);
                self.next_id = self.next_id.max(
                    rows.iter()
                        .filter_map(|v| v["id"].as_u64())
                        .max()
                        .unwrap_or_default()
                        .saturating_add(1),
                );
                self.log = rows;
                if self.finish_donation_receipts().is_err() {
                    self.history_dirty = true;
                }
                self.log_rev += 1;
                self.retry_history();
            }
            Err(err) => {
                if !self.history_blocked {
                    self.notice(crate::tr!(
                        "Не удалось прочитать историю заказов. Восстановление Twitch приостановлено: {err}",
                        "Could not read request history. Twitch recovery paused: {err}"
                    ));
                }
                self.history_blocked = true;
            }
        }
    }

    pub fn history_available(&mut self) -> bool {
        if self.history_blocked {
            self.load_history();
        }
        !self.history_blocked
    }

    fn persist_history(&mut self) -> Result<HistorySave> {
        let path = self.dir.join("history.json");
        let rescue = self.dir.join("history.pending.json");
        // Completing a pending payment in the receipt journal depends on its
        // final history row being durable, even if the primary file is locked.
        let recovering = rescue.try_exists()?;
        let paid = self
            .log
            .iter()
            .any(|row| row["donation_receipt"].is_string());
        let write = |path: &Path| {
            if paid || recovering {
                store::write_synced_json(path, &self.log)
            } else {
                store::write_compact_json(path, &self.log)
            }
        };
        // Once present, the rescue copy is authoritative across a crash.
        if recovering {
            write(&rescue)?;
        }
        if let Err(e) = write(&path) {
            if !recovering {
                write(&rescue).context(crate::i18n::text(
                    "Не удалось записать и резервную копию. Решения пока только в памяти",
                    "Could not save the backup either. Request decisions are only in memory",
                ))?;
            }
            return Ok(HistorySave::Retry(e.context(crate::i18n::text(
                "Решения в history.pending.json",
                "Request decisions saved to history.pending.json",
            ))));
        }
        if recovering && let Err(e) = fs::remove_file(rescue) {
            return Ok(HistorySave::Retry(e.into()));
        }
        Ok(match self.finish_donation_receipts() {
            Ok(()) => HistorySave::Complete,
            Err(e) => HistorySave::Retry(e),
        })
    }

    pub(crate) fn donation_recorded(&self, id: &str) -> bool {
        self.log.iter().any(|row| row["donation_receipt"] == id)
    }

    // First persist the terminal history row. Only then turn its pending
    // receipt into a completed ID. A crash between writes is reconciled on load.
    fn finish_donation_receipts(&mut self) -> Result<()> {
        let ids = self
            .log
            .iter()
            .filter_map(|row| row["donation_receipt"].as_str())
            .collect();
        self.donation_receipts.complete(&ids)?;
        for row in &mut self.log {
            if let Some(fields) = row.as_object_mut() {
                fields.remove("donation_receipt");
            }
        }
        Ok(())
    }

    pub(super) fn save_history(&mut self) {
        Self::trim_history(&mut self.log);
        self.log_rev += 1;
        if self.history_blocked {
            return;
        }
        let was_dirty = self.history_dirty;
        match self.persist_history() {
            Ok(HistorySave::Complete) => self.history_dirty = false,
            Ok(HistorySave::Retry(e)) | Err(e) => {
                self.history_dirty = true;
                if !was_dirty {
                    self.notice(crate::tr!(
                        "История заказов: {e:#}. Повторю запись автоматически",
                        "Request history: {e:#}. Saving will retry automatically"
                    ));
                }
            }
        }
    }

    pub fn retry_history(&mut self) {
        if self.history_dirty && !self.history_blocked {
            self.save_history();
        }
    }

    fn check_history_on_exit(&mut self) -> Result<()> {
        if self.history_dirty && !self.history_blocked {
            self.history_dirty = matches!(self.persist_history()?, HistorySave::Retry(_));
        }
        Ok(())
    }

    pub(crate) async fn flush_history_on_exit(inner: &Shared) -> Result<()> {
        if inner.lock().check_history_on_exit().is_ok() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        inner.lock().check_history_on_exit().context(crate::i18n::text(
            "Не удалось сохранить решения по заказам. Перед следующим запуском проверьте свободное место и права на запись",
            "Could not save request decisions. Check disk space and write permissions before restarting",
        ))
    }

    pub(crate) fn closed_redemption(&self, oid: &str) -> bool {
        self.log
            .iter()
            .rev()
            .take(200)
            .any(|row| row["status"] != "pending" && row["oid"] == oid)
    }

    pub(super) fn pending_rows(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.log
            .iter()
            .filter(|v| v["status"] == "pending")
            .filter_map(|v| Some((v["oid"].as_str()?, v)))
    }

    pub(crate) fn pending_decisions(&self) -> HashMap<String, Decision> {
        self.pending_rows()
            .map(|(id, row)| (id.to_owned(), decision(row)))
            .collect()
    }

    pub(crate) fn pending_decision(&self, oid: &str) -> Option<Decision> {
        self.pending_rows()
            .find(|(id, _)| *id == oid)
            .map(|(_, row)| decision(row))
    }

    pub fn unconfirmed(&mut self, ids: &HashSet<&str>) -> bool {
        let mut changed = false;
        for row in self
            .log
            .iter_mut()
            .filter(|r| r["status"] == "pending" && ids.contains(string(r, "oid")))
        {
            row["status"] = json!("unconfirmed");
            row["reason"] = json!(crate::i18n::text(
                "Награда удалена. Twitch не подтвердил решение по баллам",
                "Reward deleted. Twitch did not confirm the points transaction"
            ));
            changed = true;
        }
        if changed {
            self.save_history();
        }
        changed
    }

    pub fn offline_refund(&mut self, oid: &str, user: &str, text: &str, reward: Option<Reward>) {
        if self.log.iter().any(|r| r["oid"] == oid) {
            return;
        }
        let mut item = self.entry(
            Origin::Order(oid.to_owned()),
            json!({"title":text}),
            user.into(),
        );
        item.reward = reward;
        self.record(
            "refund",
            &item,
            crate::i18n::text(
                "Заказ получен вне сеанса",
                "Request received outside the session",
            ),
        );
        self.save_history();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::App;

    #[tokio::test]
    async fn shutdown_reports_missing_history_but_accepts_a_current_rescue() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data = dir.path().join("data");
        let offline = dir.path().join("offline");
        fs::create_dir(&data)?;
        let (app, _) = App::new(&data);
        fs::rename(&data, &offline)?;
        {
            let mut e = app.inner.lock();
            let item = e.entry(Origin::Order("played".into()), json!({}), "u".into());
            e.record("played", &item, "");
            e.save_history();
            assert!(e.history_dirty);
        }
        let result = tokio::time::timeout(
            Duration::from_secs(3),
            Engine::flush_history_on_exit(&app.inner),
        )
        .await?;
        assert!(result.is_err());
        // Poll the failed write first, then restore access during the retry delay.
        let (flush, repair) = tokio::join!(
            biased;
            Engine::flush_history_on_exit(&app.inner),
            async {
                assert!(app.inner.try_lock().is_some());
                fs::rename(&offline, &data)?;
                fs::create_dir(data.join("history.json"))
            }
        );
        repair?;
        flush?;
        assert!(app.inner.lock().history_dirty);
        drop(app);
        let (reboot, _) = App::new(&data);
        assert_eq!(
            reboot.inner.lock().pending_answers(),
            [("played".to_string(), true)]
        );
        Ok(())
    }

    #[tokio::test]
    async fn shutdown_accepts_saved_donation_when_receipt_completion_needs_a_retry() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("donation-receipts.json");
        let backup = dir.path().join("original");
        let pending = json!([{
            "id":"d", "name":"source", "label":"tip", "user":"u", "query":"song", "test":false
        }]);
        store::write_json(&path, &pending)?;
        let (app, _) = App::new(dir.path());
        fs::rename(&path, &backup)?;
        fs::create_dir(&path)?;
        {
            let mut e = app.inner.lock();
            let mut item = e.entry(
                Origin::Donation(Donation {
                    label: "tip".into(),
                    test: false,
                }),
                json!({}),
                "u".into(),
            );
            item.donation_receipt = Some("d".into());
            e.record("played", &item, "");
            e.save_history();
            assert!(e.history_dirty && e.donation_recorded("d"));
        }
        Engine::flush_history_on_exit(&app.inner).await?;
        drop(app);
        fs::remove_dir(&path)?;
        fs::rename(&backup, &path)?;
        let (reboot, _) = App::new(dir.path());
        assert!(!reboot.inner.lock().donation_recorded("d"));
        assert_eq!(store::read_json(&path, Value::Null), json!(["d"]));
        Ok(())
    }
}
