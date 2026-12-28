//! Optimistic library writes shared by creation, catalogue load, row batches
//! and dismissal. Only the short publication step locks the player and job.
use super::*;
use crate::store::{Library, Playlist as LocalList};

fn write_error(err: impl std::fmt::Display) -> String {
    crate::log(format!("Import save: {err}"));
    i18n::text(
        "Не удалось записать плейлист. Проверьте доступ к папке Playlists и свободное место.",
        "Could not save the playlist. Check the Playlists folder permissions and free space.",
    )
    .into()
}

pub(super) async fn edit<T: Send + 'static>(
    server: &Server,
    key: &str,
    route: Option<&Value>,
    prepare: impl Fn(&mut Library, &Value) -> Result<T, String> + Send + 'static,
    publish: impl FnOnce(&mut Job, &T),
) -> Result<T, String> {
    let mut prepare = prepare;
    let mut rebuilt = false;
    loop {
        let (mut snapshot, rules) = {
            let jobs = server.spotify.jobs.lock();
            jobs.front()
                .filter(|j| j.running(key))
                .ok_or_else(changed)?;
            let e = server.app.inner.lock();
            // seed checks the starting location. Later writes validate the
            // actual destination, which may be a separate new playlist.
            if route.is_some_and(|r| Server::route(&e) != *r) {
                return Err(changed());
            }
            if let Some(message) = e.lib.save_error()
                && !e.lib.can_retry()
            {
                return Err(message.into());
            }
            (e.lib.clone(), e.s["blacklist"].clone())
        };
        let (retry, rules, batch, output) = tokio::task::spawn_blocking(move || {
            let output = prepare(&mut snapshot, &rules)?;
            let batch = snapshot.prepare_import().map_err(write_error)?;
            Ok::<_, String>((prepare, rules, batch, output))
        })
        .await
        .map_err(write_error)??;
        let mut jobs = server.spotify.jobs.lock();
        let job = jobs
            .front_mut()
            .filter(|j| j.running(key))
            .ok_or_else(changed)?;
        let mut e = server.app.inner.lock();
        if route.is_some_and(|r| Server::route(&e) != *r) {
            return Err(changed());
        }
        // Release both locks before dropping stale temporary files or the
        // previous revision's track arrays.
        if rules == e.s["blacklist"] && e.lib.accepts_import(&batch) {
            let Some(old) = e.lib.publish_import(batch).map_err(write_error)? else {
                if rebuilt {
                    return Err(changed());
                }
                rebuilt = true;
                prepare = retry;
                continue;
            };
            publish(job, &output);
            e.wake();
            drop(e);
            drop(jobs);
            drop(old);
            return Ok(output);
        }
        prepare = retry;
    }
}

impl Target {
    pub(super) fn set_title(&mut self, list: &mut LocalList) {
        if self.rename_from.take().as_deref() == Some(list.name.as_str())
            && let Some(data) = self.data.as_ref()
            && !data.list.title.trim().is_empty()
        {
            list.name = data.list.title.trim().chars().take(60).collect();
            list.source.clone_from(&data.link);
        }
    }

    pub(super) fn write(&self, list: &mut LocalList) -> Result<(), String> {
        list.import = Some(Arc::new(serde_json::to_value(self).map_err(write_error)?));
        Ok(())
    }

    pub(super) fn list<'a>(&self, lib: &'a mut Library) -> Result<&'a mut LocalList, String> {
        lib.import_list(&self.pid)
            .filter(|list| list.import.as_ref().is_some_and(|v| v["key"] == self.key))
            .ok_or_else(changed)
    }
}

pub(super) async fn seed(
    server: &Server,
    key: &str,
    route: &Value,
    seeds: Vec<Target>,
) -> Result<Vec<Arc<Target>>, String> {
    edit(
        server,
        key,
        Some(route),
        move |lib, _| {
            let mut ready = Vec::new();
            for mut target in seeds.clone() {
                let append = matches!(target.destination, Destination::Append(_));
                target.pid = lib
                    .import_target(
                        target.destination.id(),
                        append,
                        &target.name,
                        &target.source(),
                    )
                    .ok_or_else(|| {
                        i18n::text(
                            "Плейлист удалён или в нём остался незавершённый импорт.",
                            "The playlist was removed or has an unfinished import.",
                        )
                        .to_string()
                    })?;
                let list = lib.import_list(&target.pid).ok_or_else(changed)?;
                target.name.clone_from(&list.name);
                target.rename_from = (!append).then(|| list.name.clone());
                target.base = list.tracks.len();
                target.write(list)?;
                ready.push(Arc::new(target));
            }
            Ok(ready)
        },
        |job, ready| {
            job.progress.targets.clone_from(ready);
            job.show(ready[0].clone());
        },
    )
    .await
}

pub(super) async fn catalogue(
    server: &Server,
    key: &str,
    route: &Value,
    target: Arc<Target>,
) -> Result<Arc<Target>, String> {
    edit(
        server,
        key,
        Some(route),
        move |lib, _| {
            let list = target.list(lib)?;
            let mut target = (*target).clone();
            if target.destination.id() != Some(list.id.as_str()) {
                target.set_title(list);
            }
            target.name.clone_from(&list.name);
            target.write(list)?;
            Ok(Arc::new(target))
        },
        |job, target| {
            job.update_target(target.clone(), false);
        },
    )
    .await
}

impl Job {
    pub(super) fn record_error(&mut self, target: &Target, reason: String) {
        let mut report = error(reason).0;
        report["pid"] = json!(target.pid);
        report["name"] = json!(target.name);
        self.record(report);
    }

    pub(super) fn update_target(&mut self, target: Arc<Target>, finished: bool) {
        if finished {
            self.progress.targets.retain(|t| t.pid != target.pid);
        } else if let Some(slot) = self
            .progress
            .targets
            .iter_mut()
            .find(|t| t.pid == target.pid)
        {
            *slot = target.clone();
        }
        self.show(target);
    }
}

// A local edit only invalidates this group. A lost worker, a route change
// or a failed disk write must still stop the entire job.
pub(super) fn check_conflict(
    server: &Server,
    key: &str,
    route: &Value,
    reason: String,
) -> Result<(), String> {
    let (target, list) = {
        let jobs = server.spotify.jobs.lock();
        let target = jobs
            .front()
            .filter(|j| j.running(key))
            .and_then(|j| j.progress.current.clone())
            .ok_or_else(changed)?;
        let e = server.app.inner.lock();
        if Server::route(&e) != *route {
            return Err(changed());
        }
        let list = e
            .lib
            .get(&target.pid)
            .filter(|list| list.import.as_ref().is_some_and(|v| v["key"] == target.key))
            .cloned();
        (target, list)
    };
    if list.as_ref().and_then(|p| target.saved_start(p)).is_some() {
        return Err(reason);
    }
    let mut jobs = server.spotify.jobs.lock();
    let job = jobs
        .front_mut()
        .filter(|j| j.running(key))
        .ok_or_else(changed)?;
    if list.is_none() {
        job.progress.targets.retain(|t| t.pid != target.pid);
    }
    if job.collections == 1 {
        return Err(reason);
    }
    job.record_error(&target, reason);
    Ok(())
}

pub(super) async fn keep(server: &Server, key: &str) -> Result<(), String> {
    let targets = {
        let jobs = server.spotify.jobs.lock();
        jobs.front()
            .filter(|j| j.running(key))
            .ok_or_else(changed)?
            .progress
            .targets
            .clone()
    };
    edit(
        server,
        key,
        None,
        move |lib, _| {
            for target in &targets {
                // Deleting a playlist already removed its private checkpoint.
                if let Ok(list) = target.list(lib) {
                    list.import = None;
                }
            }
            Ok(())
        },
        |job, _| {
            job.progress.targets.clear();
            job.result = Some(json!({"ok":true,"kept":true}));
        },
    )
    .await
}
