//! Resolve independent source rows without letting an earlier slow lookup
//! hold up later saves. Work is bounded by the existing two lookup slots.
use super::*;
use crate::store::{Blacklist, Playlist as LocalList};
use futures_util::{StreamExt, stream};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};

const BATCH: usize = 128;
// Publish the first hit immediately, then bound both latency and write volume.
fn max_wait(saved: usize) -> Duration {
    Duration::from_millis(match saved {
        0..=8 => 250,
        9..=128 => 500,
        _ => 900,
    })
}

struct Outcome {
    slots: Vec<usize>,
    hit: Result<Option<Value>, String>,
}

fn requests(target: &Target) -> Vec<Vec<usize>> {
    let source = target.data.as_ref().unwrap();
    let mut ids = HashMap::<&str, usize>::new();
    let mut work: Vec<Vec<usize>> = Vec::new();
    for (slot, mark) in target.marks.iter().enumerate() {
        if !matches!(mark, Mark::Pending | Mark::Failed) {
            continue;
        }
        // One match may fill several different source slots. Direct entries
        // carry their own per-row metadata, so keep each entry intact.
        if let Some(song) = source.list.songs.get(slot) {
            let at = *ids.entry(&song.id).or_insert(work.len());
            if at < work.len() {
                work[at].push(slot);
                continue;
            }
        }
        work.push(vec![slot]);
    }
    work
}

pub(super) async fn resolve<F>(
    server: &Server,
    key: &str,
    route: &Value,
    target: Arc<Target>,
    new_source: bool,
    lookup: &impl Fn(api::Song) -> F,
) -> Result<(), String>
where
    F: Future<Output = Result<Option<Value>, String>>,
{
    let work = requests(&target);
    let source = target.data.as_ref().unwrap().clone();
    if target.flat {
        // The extractor has already resolved this bounded list. Persist all
        // ready entries in one edit, without another pass through the pool.
        let batch = work
            .into_iter()
            .map(|slots| Outcome {
                hit: Ok(Some(source.direct[slots[0]].clone())),
                slots,
            })
            .collect();
        let output = save(server, key, route, target, batch, true, None).await?;
        output.fill(server);
        return Ok(());
    }

    let remaining = work.len();
    let (send, receive) = tokio::sync::mpsc::channel(crate::server::BACKGROUND_LIMIT);
    let resolve = async move {
        let state = &server.spotify;
        let items = stream::iter(work)
            .map(|slots| {
                let data = &source;
                async move {
                    if server.import_settings() != *route {
                        return Err(changed());
                    }
                    let slot = slots[0];
                    let hit = {
                        let song = &data.list.songs[slot];
                        let name = format!("{} — {}", song.artists.join(", "), song.title);
                        state.update(key, |job| job.pending.push_back(name.clone()));
                        let hit = lookup(song.clone()).await;
                        state.update(key, |job| {
                            if let Some(i) = job.pending.iter().position(|v| v == &name) {
                                job.pending.remove(i);
                            }
                        });
                        hit
                    };
                    Ok::<_, String>(Outcome { slots, hit })
                }
            })
            .buffer_unordered(crate::server::BACKGROUND_LIMIT);
        futures_util::pin_mut!(items);
        let mut failures = 0;
        while let Some(outcome) = items.next().await {
            let outcome = outcome?;
            failures = if outcome.hit.is_err() {
                failures + 1
            } else {
                0
            };
            if send.send(outcome).await.is_err() || failures >= 4 {
                break;
            }
        }
        Ok::<_, String>(())
    };
    let writer = async move {
        let current = if new_source {
            storage::catalogue(server, key, route, target).await?
        } else {
            target
        };
        consume(server, key, route, current, remaining, receive).await
    };
    tokio::try_join!(resolve, writer)?;
    Ok(())
}

async fn consume(
    server: &Server,
    key: &str,
    route: &Value,
    mut target: Arc<Target>,
    mut remaining: usize,
    mut ready: tokio::sync::mpsc::Receiver<Outcome>,
) -> Result<(), String> {
    let mut failures = 0;
    let mut reason = None;
    loop {
        let saved = target.count(Mark::Saved);
        let mut batch = Vec::new();
        let mut deadline = Instant::now();
        while remaining != 0 && batch.len() < BATCH {
            let outcome = if batch.is_empty() {
                let item = ready.recv().await;
                deadline = Instant::now() + max_wait(saved);
                item
            } else {
                let Ok(item) = timeout_at(deadline, ready.recv()).await else {
                    break;
                };
                item
            };
            let outcome = outcome.ok_or_else(changed)?;
            remaining -= 1;
            if let Err(message) = &outcome.hit {
                failures += 1;
                reason = Some(message.clone());
            } else {
                failures = 0;
            }
            let show_first = saved == 0 && matches!(outcome.hit, Ok(Some(_)));
            batch.push(outcome);
            if show_first || failures >= 4 {
                break;
            }
        }
        let last = remaining == 0 || failures >= 4;
        let output = save(server, key, route, target, batch, last, reason.clone()).await?;
        if last {
            output.fill(server);
            return Ok(());
        }
        target = output.target;
    }
}

impl Saved {
    fn fill(self, server: &Server) {
        if !self.bare.is_empty() {
            tokio::spawn(crate::server::fill(
                server.app.clone(),
                self.target.pid.clone(),
                self.bare,
            ));
        }
    }
}

fn signature(rows: &[Value]) -> Vec<u8> {
    if rows.is_empty() {
        return vec![];
    }
    use ring::digest::{Context, SHA256};
    let mut digest = Context::new(&SHA256);
    for row in rows {
        let url = text(&row["url"]);
        digest.update(text(&row["row_id"]).as_bytes());
        digest.update(&(url.len() as u64).to_le_bytes());
        digest.update(url.as_bytes());
    }
    digest.finish().as_ref().to_vec()
}

struct Saved {
    target: Arc<Target>,
    report: Option<Value>,
    bare: Vec<(usize, String)>,
    finished: bool,
}

impl Target {
    pub(super) fn saved_start(&self, list: &LocalList) -> Option<usize> {
        let count = self.count(Mark::Saved);
        // Deleting an earlier song can move an intact block. Never infer
        // ownership from a URL, even if a recording appears only once.
        let start = if count == 0 {
            self.base.min(list.tracks.len())
        } else if let Some(first) = &self.first_saved {
            let mut matches = list
                .tracks
                .iter()
                .enumerate()
                .filter(|(_, row)| row["row_id"].as_str() == Some(first));
            let start = matches.next()?.0;
            if matches.next().is_some() {
                return None;
            }
            start
        } else {
            // Older checkpoints have only the signed range.
            self.base
        };
        let rows = list.tracks.get(start..start.checked_add(count)?)?;
        (signature(rows) == self.order).then_some(start)
    }

    fn apply(
        &mut self,
        list: &mut LocalList,
        batch: &[Outcome],
        route: &Value,
        rules: &Value,
    ) -> Result<(), String> {
        self.base = self.saved_start(list).ok_or_else(changed)?;
        let source = self.data.as_ref().unwrap();
        if self.flat && music::allow(&source.link, route).is_err() {
            return Err(changed());
        }
        let blacklist = Blacklist::new(&json!({"blacklist":rules}));
        let mut added = Vec::new();
        for outcome in batch {
            let mark = match &outcome.hit {
                Err(_) => Mark::Failed,
                Ok(None) => Mark::Missing,
                Ok(Some(row)) => {
                    if music::allow(text(&row["url"]), route).is_err() {
                        return Err(changed());
                    }
                    if blacklist.reason(row).is_some() {
                        Mark::Blocked
                    } else {
                        for &slot in &outcome.slots {
                            let mut row = row.clone();
                            // Playback and list controls must address this occurrence
                            // even when other slots resolve to the very same URL.
                            row["row_id"] = format!("{:016x}", rand::random::<u64>()).into();
                            if let Some(attrs) = source.rows.get(slot) {
                                row["spotify_mix"] = attrs.clone();
                            }
                            added.push((slot, row));
                        }
                        Mark::Saved
                    }
                }
            };
            for &slot in &outcome.slots {
                self.marks[slot] = mark;
            }
        }
        added.sort_unstable_by_key(|(slot, _)| *slot);
        let mut cursor = 0;
        let mut rank = self.base;
        for (slot, row) in added {
            rank += self.marks[cursor..slot]
                .iter()
                .filter(|v| **v == Mark::Saved)
                .count();
            list.insert_import(rank, row);
            cursor = slot;
        }
        if self.rename_from.is_some() && self.marks.contains(&Mark::Saved) {
            self.set_title(list);
        }
        self.name.clone_from(&list.name);
        self.preview(list);
        self.order = signature(&list.tracks[self.base..self.base + self.count(Mark::Saved)]);
        Ok(())
    }
}

async fn save(
    server: &Server,
    key: &str,
    route: &Value,
    target: Arc<Target>,
    batch: Vec<Outcome>,
    last: bool,
    reason: Option<String>,
) -> Result<Saved, String> {
    let settings = route.clone();
    let result = storage::edit(server, key, Some(route), move |lib, rules| {
        let list = target.list(lib)?;
        let mut next = (*target).clone();
        next.apply(list, &batch, &settings, rules)?;
        let failed = next.count(Mark::Failed);
        let finished = last && failed == 0;
        if finished {
            list.import = None;
        } else {
            next.write(list)?;
        }
        let mut bare = vec![];
        let report = if last {
            let data = next.data.as_ref().unwrap();
            let added = next.count(Mark::Saved);
            let banned = next.count(Mark::Blocked);
            if finished {
                bare = list.tracks[next.base..next.base+added].iter().enumerate()
                    .filter(|(_, row)| row["duration"].as_f64().unwrap_or_default() <= 0.)
                    .map(|(i, row)| (next.base+i, text(&row["url"]).to_owned())).collect();
            }
            let mut report = json!({
                "ok":finished, "pid":next.pid, "name":next.name, "added":added, "found":added+banned,
                "banned":banned, "failed":failed, "filling":bare.len(), "truncated":data.truncated,
                "public_card":data.public,
            });
            if finished && !data.rows.is_empty() && added > 0 {
                let pairs = list.tracks.windows(2)
                    .filter(|rows| crate::audio::crossfade::Reference::pair(&rows[0],&rows[1]).is_some())
                    .count();
                if pairs > 0 {
                    list.preserve_mix_order();
                }
                report["mix_pairs"] = pairs.into();
            }
            if failed > 0 || added+banned == 0 {
                report["ok"] = false.into();
                report["error"] = json!(reason.clone().unwrap_or_else(no_match));
            }
            Some(report)
        } else { None };
        Ok(Saved { target: Arc::new(next), report, bare, finished })
    }, |job, result| {
        job.update_target(result.target.clone(), result.finished);
        if let Some(report) = &result.report { job.record(report.clone()); }
    }).await?;
    Ok(result)
}
