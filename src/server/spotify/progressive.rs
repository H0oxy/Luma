//! Collection import lifecycle. Nothing resumes on its own after a restart.
//! Only the catalogue links, resolved source slots and saved ranks go to disk.
mod batches;
mod storage;
#[cfg(test)]
mod tests;

use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Mark {
    Pending,
    Saved,
    Blocked,
    Missing,
    Failed,
}

#[derive(Clone, Serialize, Deserialize)]
struct Target {
    key: String,
    group: usize,
    yandex: bool,
    flat: bool,
    destination: Destination,
    pid: String,
    name: String,
    #[serde(default)]
    rename_from: Option<String>,
    links: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner: Option<LikesOwner>,
    data: Option<Arc<Loaded>>,
    base: usize,
    marks: Vec<Mark>,
    // Verify the visible imported range before inserting into it. A user edit
    // must not redirect a late slot to an unrelated row.
    order: Vec<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_saved: Option<String>,
    #[serde(skip)]
    preview: Vec<Value>,
}

impl Target {
    fn count(&self, mark: Mark) -> usize {
        self.marks.iter().filter(|v| **v == mark).count()
    }

    fn total(&self) -> usize {
        self.marks
            .len()
            .saturating_add(self.data.as_ref().map_or(0, |d| d.list.skipped))
    }

    fn preview(&mut self, list: &crate::store::Playlist) {
        let end = self.base.saturating_add(self.count(Mark::Saved));
        let rows = &list.tracks[self.base..end];
        self.first_saved = rows
            .first()
            .and_then(|r| r["row_id"].as_str())
            .map(str::to_owned);
        self.preview = rows
            .iter()
            .rev()
            .take(3)
            .rev()
            .map(|row| json!({"title":row["title"],"artist":row["artist"]}))
            .collect();
    }
}

#[derive(Default)]
pub(super) struct Progress {
    // The stable public ID survives a restart. Each worker gets a different
    // lease so a cancelled worker cannot publish into a resumed job.
    attempt: Option<String>,
    targets: Vec<Arc<Target>>,
    current: Option<Arc<Target>>,
    direct: bool,
}

impl Job {
    fn new(key: String, destination: Destination, collections: usize, yandex: bool) -> Self {
        Self {
            key,
            destination,
            collections,
            yandex,
            completed: Vec::new(),
            pending: VecDeque::new(),
            title: String::new(),
            total: 0,
            processed: 0,
            matched: 0,
            result: None,
            task: None,
            progress: Progress::default(),
        }
    }

    pub(super) fn service(&self) -> &'static str {
        if self.progress.direct {
            "link"
        } else if self.yandex {
            "yandex"
        } else {
            "spotify"
        }
    }

    pub(super) fn running(&self, attempt: &str) -> bool {
        self.progress.attempt.as_ref().unwrap_or(&self.key) == attempt && self.result.is_none()
    }

    pub(super) fn attempt(&self) -> Option<&str> {
        self.progress.attempt.as_deref()
    }

    pub(super) fn resumable(&self) -> bool {
        !self.progress.targets.is_empty()
    }

    pub(super) fn visible(&self) -> bool {
        self.resumable() || (self.destination.dialog() && self.result.is_none())
    }

    fn show(&mut self, target: Arc<Target>) {
        self.title = target
            .data
            .as_ref()
            .map_or(&target.name, |data| &data.list.title)
            .clone();
        self.total = target.total();
        self.processed = self.total - target.count(Mark::Pending);
        self.matched = target.count(Mark::Saved) + target.count(Mark::Blocked);
        self.progress.direct = target.flat;
        self.progress.current = Some(target);
    }

    pub(super) fn add_progress(&self, data: &mut Value) {
        if let Some(attempt) = self.attempt() {
            data["attempt"] = json!(attempt);
        }
        data["resumable"] = (self.result.is_some() && self.resumable()).into();
        if let Some(target) = &self.progress.current {
            data["pid"] = json!(target.pid);
            data["name"] = json!(target.name);
            data["saved"] = target.count(Mark::Saved).into();
            data["failed"] = target.count(Mark::Failed).into();
            data["blocked"] = target.count(Mark::Blocked).into();
            data["preview"] = json!(target.preview);
            data["dialog"] = true.into();
        }
    }

    pub(super) fn show_remaining(&mut self) {
        if let Some(target) = self.progress.targets.first() {
            self.show(target.clone());
        }
    }
}

impl State {
    pub(in crate::server) fn restore(app: &crate::App) -> Self {
        let state = Self::default();
        let lists = app.inner.lock().lib.lists.clone();
        let mut jobs = state.jobs.lock();
        for list in lists {
            let Some(data) = list.import.as_deref() else {
                continue;
            };
            let Ok(mut target) = Target::deserialize(data) else {
                continue;
            };
            if target.pid != list.id
                || target.key.is_empty()
                || target.marks.len() != target.data.as_ref().map_or(0, |d| d.len())
                || target.data.as_ref().is_some_and(|d| {
                    !d.collection
                        || target.flat == d.direct.is_empty()
                        || (!d.direct.is_empty() && !d.list.songs.is_empty())
                        || (!d.rows.is_empty() && d.rows.len() != d.list.songs.len())
                })
                || (target.data.is_none() && target.links.is_empty())
            {
                continue;
            }
            if let Some(base) = target.saved_start(&list) {
                target.base = base;
                target.preview(&list);
            }
            target.name = list.name;
            let index = jobs
                .iter()
                .position(|j| j.key == target.key)
                .unwrap_or_else(|| {
                    let mut job = Job::new(
                        target.key.clone(),
                        target.destination.clone(),
                        0,
                        target.yandex,
                    );
                    job.result = Some(
                        error(i18n::text(
                            "Импорт был прерван. Можно продолжить с сохранённого места.",
                            "Import interrupted. Resume from the last save.",
                        ))
                        .0,
                    );
                    jobs.push_back(job);
                    jobs.len() - 1
                });
            let job = &mut jobs[index];
            job.collections += 1;
            job.progress.targets.push(Arc::new(target));
        }
        for job in jobs.iter_mut() {
            job.progress.targets.sort_by_key(|target| target.group);
            job.show_remaining();
        }
        drop(jobs);
        state
    }
}

pub(super) fn no_match() -> String {
    i18n::text(
        "В выбранных источниках нет подходящих записей",
        "No matching recordings in the enabled sources.",
    )
    .into()
}

pub(super) fn changed() -> String {
    text(&expired().0["error"]).into()
}

fn busy() -> Json<Value> {
    error(i18n::text("Импорт уже идёт", "An import is in progress."))
}

pub(super) fn launch(
    server: &Server,
    destination: Destination,
    route: Value,
    mut imports: Vec<Import>,
    add: Option<ManualAdd>,
) -> Json<Value> {
    let mut jobs = server.spotify.jobs.lock();
    if jobs.front().is_some_and(|j| j.result.is_none()) {
        return busy();
    }
    let key = rand::random::<u64>().to_string();
    let merge = destination == Destination::Merged;
    let collections = if merge { 1 } else { imports.len() };
    let yandex = matches!(imports.first(), Some(Import::Yandex(..)));
    let mut job = Job::new(key.clone(), destination, collections, yandex);
    let single_track = matches!(imports.as_slice(), [Import::Spotify(_,kind,_)] if kind=="track");
    job.progress.direct = matches!(imports.first(), Some(Import::Link(_) | Import::Direct(_)));
    let worker = server.clone();
    let attempt = key.clone();
    let task = tokio::spawn(async move {
        if single_track {
            return single(&worker, &attempt, &route, imports.remove(0), add).await;
        }
        let groups = if merge {
            vec![imports]
        } else {
            imports.into_iter().map(|one| vec![one]).collect()
        };
        execute(&worker, &attempt, &route, Some(groups), false).await;
    });
    job.task = Some(task.abort_handle());
    // Retain every unfinished checkpoint, plus the same recent receipts as before.
    let mut receipts = 0;
    jobs.retain(|j| {
        j.resumable() || {
            receipts += 1;
            receipts <= 3
        }
    });
    let reply = response(json!({"job":key,"service":job.service(),"collection":!single_track}));
    jobs.push_front(job);
    reply
}

pub(super) fn control(server: &Server, d: &Value) -> Json<Value> {
    let mut jobs = server.spotify.jobs.lock();
    let Some(index) = jobs.iter().position(|job| job.key == text(&d["job"])) else {
        return error(i18n::text(
            "Задача импорта не найдена",
            "Import job not found.",
        ));
    };
    if jobs[index].result.is_none()
        || !jobs[index].resumable()
        || jobs[index].attempt() != d["attempt"].as_str()
    {
        return jobs[index].view();
    }
    if jobs.front().is_some_and(|j| j.result.is_none()) {
        return busy();
    }
    let keep = d["cmd"] == "spotify_keep";
    let route = server.import_settings();
    if !keep && !jobs[index].progress.direct && !sources_enabled(&route) {
        return enable_sources();
    }
    let mut job = jobs.remove(index).unwrap();
    let attempt = rand::random::<u64>().to_string();
    job.progress.attempt = Some(attempt.clone());
    job.completed.clear();
    job.pending.clear();
    job.result = None;
    job.collections = job.progress.targets.len();
    job.show_remaining();
    let worker = server.clone();
    let task = tokio::spawn(async move {
        execute(&worker, &attempt, &route, None, keep).await;
    });
    job.task = Some(task.abort_handle());
    let reply = job.view();
    jobs.push_front(job);
    reply
}

async fn execute(
    server: &Server,
    key: &str,
    route: &Value,
    groups: Option<Vec<Vec<Import>>>,
    keep: bool,
) {
    let result = if keep {
        storage::keep(server, key).await
    } else {
        run(server, key, route, groups, |song| {
            matching::lookup(server, song, route)
        })
        .await
    };
    if let Err(message) = result {
        server
            .spotify
            .update(key, |job| job.result = Some(error(message).0));
    }
}

fn group_name(yandex: bool) -> &'static str {
    if yandex {
        i18n::text("Яндекс Музыка", "Yandex Music")
    } else {
        "Spotify"
    }
}

fn reopen(server: &Server, target: &Target) -> Result<Vec<Import>, String> {
    if target.flat {
        return Ok(vec![Import::Link(target.source())]);
    }
    let dir = server.app.inner.lock().dir.clone();
    target
        .links
        .iter()
        .map(|link| {
            if target.yandex {
                let resource = yandex::Source::parse(link).ok_or_else(changed)?;
                Ok(Import::Yandex(yandex::Api::load(&dir)?, resource))
            } else {
                let (kind, id) = source(link)
                    .filter(|(kind, _)| kind != "track")
                    .ok_or_else(changed)?;
                Ok(Import::Spotify(
                    server.spotify.api(server).clone(),
                    kind,
                    id,
                ))
            }
        })
        .collect()
}

// The explicit merge mode filters overlaps between lists only. Within a
// source list, every occurrence owns a slot, even for the same recording.
async fn load_group(
    server: &Server,
    route: &Value,
    mut group: Vec<Import>,
    target: &Target,
) -> Result<Loaded, String> {
    if group.is_empty() {
        group = reopen(server, target)?;
    }
    let mut group = group.into_iter();
    let load = |source: Import| async move {
        crate::engine::Engine::while_current(
            &server.app.inner,
            |e| Server::current_route(e, route),
            source.load(route, target.owner.as_ref()),
        )
        .await
        .ok_or_else(changed)?
    };
    let mut loaded = load(group.next().ok_or_else(changed)?).await?;
    if target.destination == Destination::Merged {
        let mut previous: HashSet<_> = loaded.list.songs.iter().map(|s| s.id.clone()).collect();
        for next in group {
            let mut other = load(next).await?;
            let n = other.list.songs.len();
            other.list.songs.retain(|s| !previous.contains(&s.id));
            previous.extend(other.list.songs.iter().map(|s| s.id.clone()));
            loaded.list.skipped += other.list.skipped + n - other.list.songs.len();
            loaded.list.songs.extend(other.list.songs);
            loaded.public |= other.public;
        }
        loaded.list.title = group_name(target.yandex).to_owned();
        loaded.link = target.source();
    }
    if loaded.list.title.trim().is_empty() {
        loaded.list.title = loaded
            .list
            .songs
            .first()
            .map_or_else(|| target.name.clone(), |song| song.title.clone());
    }
    Ok(loaded)
}

impl Target {
    fn source(&self) -> String {
        if self.destination == Destination::Merged {
            return if self.yandex {
                "https://music.yandex.ru/collection/playlists"
            } else {
                "https://open.spotify.com/collection/playlists"
            }
            .into();
        }
        self.data
            .as_ref()
            .map_or_else(|| self.links[0].clone(), |data| data.link.clone())
    }
}

pub(super) async fn run<F>(
    server: &Server,
    key: &str,
    route: &Value,
    groups: Option<Vec<Vec<Import>>>,
    lookup: impl Fn(api::Song) -> F,
) -> Result<(), String>
where
    F: Future<Output = Result<Option<Value>, String>>,
{
    let state = &server.spotify;
    let (id, destination, yandex, mut targets) = {
        let jobs = state.jobs.lock();
        let job = jobs
            .front()
            .filter(|j| j.running(key))
            .ok_or_else(changed)?;
        (
            job.key.clone(),
            job.destination.clone(),
            job.yandex,
            job.progress.targets.clone(),
        )
    };
    let mut loaders = VecDeque::new();
    let mut first_page = None;
    if let Some(groups) = groups {
        let mut seeds = Vec::new();
        for (group, mut imports) in groups.into_iter().enumerate() {
            let links = imports.iter().map(Import::link).collect();
            let flat = matches!(imports.first(), Some(Import::Link(_) | Import::Direct(_)));
            // Mix and ordinary flat lists already contain every source row.
            // Their first durable revision must be recoverable without a re-read.
            let data = if matches!(imports.as_slice(), [Import::Mix(_) | Import::Direct(_)]) {
                Some(Arc::new(imports.remove(0).load(route, None).await?))
            } else {
                None
            };
            let name = match &data {
                Some(data) => data.list.title.clone(),
                None if flat => i18n::text("Импорт плейлиста", "Playlist import").into(),
                None if destination == Destination::Merged => group_name(yandex).into(),
                None => format!("{} · {}", group_name(yandex), group + 1),
            };
            let marks = vec![Mark::Pending; data.as_ref().map_or(0, |d| d.len())];
            seeds.push(Target {
                key: id.clone(),
                group,
                yandex,
                flat,
                destination: destination.clone(),
                links,
                owner: LikesOwner::group(&imports)?,
                data,
                name,
                pid: String::new(),
                rename_from: None,
                base: 0,
                order: vec![],
                first_saved: None,
                preview: vec![],
                marks,
            });
            loaders.push_back(imports);
        }
        // A slow catalogue and the first synced write need not wait for one
        // another. Matching still cannot publish before the target exists.
        let initial = seeds[0].clone();
        let group = std::mem::take(loaders.front_mut().unwrap());
        let load = async {
            if initial.data.is_none() {
                first_page = Some(load_group(server, route, group, &initial).await);
            }
            Ok::<_, String>(())
        };
        (targets, _) = tokio::try_join!(storage::seed(server, key, route, seeds), load)?;
    }
    for mut target in targets {
        let mut active = false;
        state.update(key, |job| {
            job.show(target.clone());
            active = true;
        });
        if !active || server.import_settings() != *route {
            return Err(changed());
        }
        let group = loaders.pop_front().unwrap_or_default();
        let new_source = target.data.is_none();
        if new_source {
            let page = match first_page.take() {
                Some(data) => data,
                None => load_group(server, route, group, &target).await,
            };
            match page {
                Ok(data) => {
                    let loaded = Arc::make_mut(&mut target);
                    loaded.marks = vec![Mark::Pending; data.len()];
                    loaded.owner = None;
                    loaded.data = Some(Arc::new(data));
                }
                Err(reason) => {
                    state.update(key, |job| job.record_error(&target, reason));
                    continue;
                }
            }
        }
        if let Err(reason) = batches::resolve(server, key, route, target, new_source, &lookup).await
        {
            storage::check_conflict(server, key, route, reason)?;
        }
    }
    Ok(())
}
