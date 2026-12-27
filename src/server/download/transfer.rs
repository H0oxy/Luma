//! Only direct HTTP objects are byte-addressable. A journal contains no
//! credentials, signed URLs, arbitrary paths or reusable permission grants.
use super::*;
use reqwest::{Client, StatusCode, header::*};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tokio::io::AsyncWriteExt;

#[derive(Debug)]
pub(super) struct Restart;
impl std::fmt::Display for Restart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::text(
            "Источник изменился или не поддерживает продолжение. Начните заново.",
            "Source changed or resume unavailable. Restart this download.",
        ))
    }
}
impl std::error::Error for Restart {}

#[derive(Debug)]
struct Interrupted;
impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::text(
            "Соединение прервано. Повторите загрузку.",
            "Connection interrupted. Retry the download.",
        ))
    }
}
impl std::error::Error for Interrupted {}

#[derive(Serialize, Deserialize, Default)]
struct Part {
    validator: Option<String>,
    total: Option<u64>,
    complete: bool,
}

#[derive(Serialize, Deserialize)]
struct Journal {
    page: String,
    resource: Value,
    title: String,
    height: Option<u64>,
    suffix: u64,
    parts: [Part; 2],
    converting: bool,
    done: bool,
}

fn validator(headers: &HeaderMap) -> Option<String> {
    let tag = headers
        .get(ETAG)
        .and_then(|v| v.to_str().ok())
        .filter(|s| s.starts_with('"') && s.ends_with('"') && s.len() >= 2);
    tag.or_else(|| {
        headers.get(LAST_MODIFIED)?.to_str().ok().filter(|s| {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc2822).is_ok()
        })
    })
    .map(str::to_owned)
}

fn object_size(headers: &HeaderMap, partial: bool, start: u64) -> Result<Option<u64>> {
    ensure!(
        headers
            .get(CONTENT_ENCODING)
            .is_none_or(|v| v == "identity"),
        Restart
    );
    let len = headers
        .get(CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok());
    if !partial {
        ensure!(start == 0 && !headers.contains_key(CONTENT_RANGE), Restart);
        return Ok(len);
    }
    let raw = headers
        .get(CONTENT_RANGE)
        .and_then(|v| v.to_str().ok())
        .ok_or(Restart)?;
    let total = raw
        .split_once('/')
        .and_then(|(_, v)| v.parse::<u64>().ok())
        .ok_or(Restart)?;
    ensure!(
        total > start
            && raw == format!("bytes {start}-{}/{total}", total - 1)
            && len.is_none_or(|n| n == total - start),
        Restart
    );
    Ok(Some(total))
}

fn client(slot: &Slot, proxy: &str) -> Result<Client> {
    let mut pool = slot.client.lock();
    if let Some((route, client)) = pool.as_ref()
        && route == proxy
    {
        return Ok(client.clone());
    }
    let mut builder = Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(4)
        .pool_idle_timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(12))
        .read_timeout(Duration::from_secs(25));
    if !proxy.is_empty() {
        builder = builder
            .proxy(reqwest::Proxy::all(proxy).map_err(|_| anyhow::anyhow!("Invalid proxy"))?);
    }
    let client = builder.build()?;
    *pool = Some((proxy.into(), client.clone()));
    Ok(client)
}

fn regular(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            ensure!(meta.is_file(), Restart);
            Ok(true)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

async fn fetch(
    client: &Client,
    stream: &music::Stream,
    file: &Path,
    index: usize,
    log: &Path,
    journal: &mut Journal,
) -> Result<()> {
    let dir = file.parent().unwrap();
    let part = &journal.parts[index];
    let exists = regular(file)?;
    let start = if exists { fs::metadata(file)?.len() } else { 0 };
    if part.complete {
        ensure!(start > 0 && part.total == Some(start), Restart);
        return Ok(());
    }
    let mut request = client.get(&stream.url).header(ACCEPT_ENCODING, "identity");
    for line in stream.headers.lines() {
        if let Some((key, value)) = line.split_once(':')
            && matches!(
                key.to_ascii_lowercase().as_str(),
                "user-agent" | "referer" | "accept" | "accept-language" | "origin"
            )
        {
            request = request.header(key, value.trim());
        }
    }
    if start > 0 {
        ensure!(
            journal.resource[0].as_str().is_some_and(|s| !s.is_empty())
                && journal.resource[1].as_str().is_some_and(|s| !s.is_empty()),
            Restart
        );
        let tag = part.validator.as_deref().ok_or(Restart)?;
        request = request
            .header(RANGE, format!("bytes={start}-"))
            .header(IF_RANGE, tag);
    }
    let mut response = request.send().await.map_err(|_| Interrupted)?;
    let status = response.status();
    match status.as_u16() {
        200 | 206 => (),
        408 | 500 | 502 | 503 | 504 => return Err(Interrupted.into()),
        416 => return Err(Restart.into()),
        _ => anyhow::bail!("HTTP {status}"),
    }
    let total = object_size(
        response.headers(),
        status == StatusCode::PARTIAL_CONTENT,
        start,
    )?;
    let tag = validator(response.headers());
    if start > 0 {
        ensure!(
            tag == part.validator && part.total.is_none_or(|n| Some(n) == total),
            Restart
        );
    }
    load::space(dir, total.unwrap_or_default().saturating_sub(start))?;
    let handle = fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create_new(!exists)
        .open(file)?;
    handle.try_lock()?;
    ensure!(handle.metadata()?.len() == start, Restart);
    journal.parts[index] = Part {
        validator: tag,
        total,
        complete: false,
    };
    crate::store::write_synced_json(log, journal)?;
    let mut out = tokio::fs::File::from_std(handle);
    let mut offset = start;
    let mut next_check = start;
    loop {
        let bytes = match response.chunk().await {
            Ok(Some(bytes)) => bytes,
            Ok(None) => break,
            Err(_) => {
                out.flush().await?;
                ensure!(
                    offset == 0 || journal.parts[index].validator.is_some(),
                    Restart
                );
                return Err(Interrupted.into());
            }
        };
        let end = offset.checked_add(bytes.len() as u64).ok_or(Restart)?;
        ensure!(total.is_none_or(|n| end <= n), Restart);
        if end >= next_check {
            load::space(dir, bytes.len() as u64)?;
            next_check = end + (4 << 20);
        }
        out.write_all(&bytes).await?;
        offset = end;
    }
    out.flush().await?;
    ensure!(offset > 0 && total.is_none_or(|n| offset == n), Interrupted);
    out.sync_all().await?;
    journal.parts[index].total = Some(offset);
    journal.parts[index].complete = true;
    crate::store::write_synced_json(log, journal)
}

fn key(batch: &str, page: &str, output: music::Export) -> String {
    use ring::digest::{SHA256, digest};
    let identity = format!("{batch}\n{page}\n{output:?}");
    digest(&SHA256, identity.as_bytes()).as_ref()[..16]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn paths(log: &Path, suffix: u64) -> [PathBuf; 2] {
    [0, 1].map(|i| log.with_extension(format!("{suffix:x}.{i}.part")))
}

pub(super) async fn save(
    slot: &Slot,
    dir: &Path,
    page: &str,
    mut track: music::Track,
    output: music::Export,
    d: &Value,
) -> Result<Value> {
    let batch = text(&d["batch"]);
    ensure!(
        !batch.is_empty()
            && batch.len() <= 64
            && batch
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "Invalid batch"
    );
    let video = output != music::Export::Mp3;
    let temp = dir.join(".luma-parts");
    fs::create_dir_all(&temp)?;
    ensure!(fs::symlink_metadata(&temp)?.is_dir(), Restart);
    let log = temp.join(key(batch, page, output)).with_extension("json");
    let fresh = || Journal {
        page: page.into(),
        resource: track.meta["resource"].clone(),
        title: text(&track.meta["title"]).into(),
        height: track.meta["height"].as_u64(),
        suffix: rand::random(),
        parts: Default::default(),
        converting: false,
        done: false,
    };
    let mut state: Journal = if regular(&log)? {
        match serde_json::from_slice(&fs::read(&log)?) {
            Ok(state) => state,
            Err(_) if d["restart"] == true => fresh(),
            Err(_) => return Err(Restart.into()),
        }
    } else {
        fresh()
    };
    ensure!(state.page == page, Restart);
    let old_name = filename(&state.title, video, state.suffix);
    if (state.done || state.converting) && regular(&dir.join(&old_name))? {
        return Ok(json!({"path":dir.join(old_name),"height":state.height,"cached":true}));
    }
    if d["restart"] == true {
        for p in paths(&log, state.suffix) {
            if regular(&p)? {
                fs::remove_file(p)?;
            }
        }
        state = fresh();
    }
    let direct = track.meta["direct"] == true;
    ensure!(
        state.resource == track.meta["resource"]
            && state.title == track.meta["title"]
            && !state.done
            && (direct || !state.converting),
        Restart
    );
    let files = paths(&log, state.suffix);
    let name = filename(&state.title, video, state.suffix);
    ensure!(!dir.join(&name).try_exists()?, "Output exists");
    let split = video
        && track
            .video
            .as_ref()
            .is_some_and(|v| v.url != track.audio.url);
    if direct {
        let client = client(slot, &track.proxy)?;
        let mut retries = 0;
        for (index, file) in files.iter().enumerate().take(1 + usize::from(split)) {
            loop {
                let stream = if index == 0 {
                    &track.audio
                } else {
                    track.video.as_ref().ok_or(Restart)?
                };
                match fetch(&client, stream, file, index, &log, &mut state).await {
                    Ok(()) => break,
                    Err(err) if err.is::<Interrupted>() && retries < 2 => {
                        slot.load.lock().slow();
                        retries += 1;
                        tokio::time::sleep(Duration::from_secs(1 << retries)).await;
                        if retries == 2 {
                            let next = music::download_track(page, &track.proxy, output).await?;
                            ensure!(
                                next.meta["resource"] == state.resource
                                    && next.meta["direct"] == true
                                    && next.meta["title"] == state.title
                                    && next.meta["artist"] == track.meta["artist"]
                                    && (video
                                        && next
                                            .video
                                            .as_ref()
                                            .is_some_and(|v| v.url != next.audio.url))
                                        == split,
                                Restart
                            );
                            track = next;
                        }
                    }
                    Err(err) => return Err(err),
                }
            }
        }
    }
    let _lock = slot.converter.lock().await;
    let size = state
        .parts
        .iter()
        .filter_map(|p| p.total)
        .fold(0u64, u64::saturating_add);
    load::space(dir, size.saturating_add(size / 4))?;
    state.converting = true;
    crate::store::write_synced_json(&log, &state)?;
    let result = export(
        dir,
        &name,
        &track,
        video,
        direct.then_some(files.as_slice()),
    )
    .await;
    if !direct && let Err(err) = &result {
        return Ok(json!({"error":format!("{err}. {Restart}"),"restart":true}));
    }
    let path = result?;
    state.done = true;
    crate::store::write_synced_json(&log, &state)?;
    for file in files {
        let _ = fs::remove_file(file);
    }
    Ok(json!({"path":path,"height":track.meta["height"]}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{Router, routing::get};

    #[tokio::test]
    async fn only_matching_ranges_may_extend_a_reopened_file() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new()
            .route("/ignore", get(|| async { "abcdef" }))
            .route(
                "/changed",
                get(|| async {
                    (
                        StatusCode::PARTIAL_CONTENT,
                        [(ETAG, "\"two\""), (CONTENT_RANGE, "bytes 3-5/6")],
                        "xyz",
                    )
                }),
            )
            .route(
                "/wrong",
                get(|| async {
                    (
                        StatusCode::PARTIAL_CONTENT,
                        [(ETAG, "\"one\""), (CONTENT_RANGE, "bytes 2-4/6")],
                        "xyz",
                    )
                }),
            )
            .route(
                "/good",
                get(|h: HeaderMap| async move {
                    assert_eq!(h[RANGE], "bytes=3-");
                    assert_eq!(h[IF_RANGE], "\"one\"");
                    assert!(!h.contains_key(COOKIE) && !h.contains_key(AUTHORIZATION));
                    (
                        StatusCode::PARTIAL_CONTENT,
                        [(ETAG, "\"one\""), (CONTENT_RANGE, "bytes 3-5/6")],
                        "def",
                    )
                }),
            )
            .route("/denied", get(|| async { StatusCode::FORBIDDEN }))
            .route("/rate", get(|| async { StatusCode::TOO_MANY_REQUESTS }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("resume.json");
        let file = dir.path().join("audio.part");
        fs::write(&file, b"abc").unwrap();
        let mut state = Journal {
            page: "fixture".into(),
            resource: json!(["same", "mp3"]),
            title: "sample".into(),
            height: None,
            suffix: 123,
            parts: Default::default(),
            converting: false,
            done: false,
        };
        state.parts[0].total = Some(6);
        state.parts[0].validator = Some("\"one\"".into());
        crate::store::write_synced_json(&log, &state).unwrap();
        let client = client(&Slot::default(), "").unwrap();
        for endpoint in ["ignore", "wrong", "changed", "denied", "rate", "good"] {
            let stream = music::Stream {
                url: format!("{base}/{endpoint}?secret=private"),
                headers: "Cookie: ignored\r\nAuthorization: secret\r\nRange: bytes=0-\r\n".into(),
            };
            let mut reopened = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
            let result = fetch(&client, &stream, &file, 0, &log, &mut reopened).await;
            if endpoint == "good" {
                result.unwrap();
                assert_eq!(fs::read(&file).unwrap(), b"abcdef");
                assert!(reopened.parts[0].complete);
                assert!(!fs::read_to_string(&log).unwrap().contains("secret"));
            } else {
                let err = result.unwrap_err();
                if matches!(endpoint, "rate" | "denied") {
                    let data = failure(err);
                    assert_eq!(data["rateLimited"], endpoint == "rate");
                    assert_eq!(data["retryable"], false);
                } else {
                    assert!(err.is::<Restart>());
                }
                assert_eq!(fs::read(&file).unwrap(), b"abc");
            }
        }
        server.abort();
    }

    #[test]
    fn weak_tags_are_not_valid_if_range_values() {
        let mut h = HeaderMap::new();
        h.insert(ETAG, "W/\"weak\"".parse().unwrap());
        assert_eq!(validator(&h), None);
        let date = "Wed, 21 Oct 2015 07:28:00 GMT";
        h.insert(LAST_MODIFIED, date.parse().unwrap());
        assert_eq!(validator(&h).as_deref(), Some(date));
        h.insert(CONTENT_ENCODING, "gzip".parse().unwrap());
        assert!(object_size(&h, false, 0).is_err());
    }
}
