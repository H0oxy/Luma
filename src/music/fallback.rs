//! Match a YouTube recording or catalog entry to a playable SoundCloud release.
use super::{Track, allow, check, extract, host, http, live, metadata, one, parse_track, string};
use crate::store;
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::{Value, json};
use std::{sync::LazyLock, time::Duration};
use tokio::time::timeout;

pub fn youtube(page: &str) -> bool {
    let domain = host(page);
    matches!(domain.as_str(), "youtube.com" | "youtu.be") || domain.ends_with(".youtube.com")
}

pub fn enabled(settings: &Value) -> bool {
    allow("https://soundcloud.com", settings).is_ok()
}

pub(super) fn clean(text: &str) -> String {
    static LABELS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?i)[(\[]\s*(?:official\s+)?",
            r"(?:lyrics?|lyric video|audio|music video|video|visualizer|hd|4k)\s*[\])]|\s*-\s*topic$"
        )).unwrap()
    });
    LABELS
        .replace_all(text, " ")
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

// These suffixes describe the upload. Never discard an edition name.
fn song_title(text: &str) -> String {
    static LABEL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\s*[(\[]\s*(?:официальное\s+аудио|официальный\s+клип|official\s+visualiser)\s*[)\]]\s*$").unwrap()
    });
    clean(&LABEL.replace(text, ""))
}

fn byline(title: &str) -> Option<String> {
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    [" – ", " — ", " - "]
        .iter()
        .filter_map(|s| title.split_once(s))
        .min_by_key(|(name, _)| name.len())
        .map(|(name, _)| clean(name))
        .filter(|s| !s.is_empty())
}

const MAX_QUERY_BYTES: usize = 300;

struct Recording {
    query: String,
    artist: Option<String>,
    seconds: f64,
}

impl Recording {
    fn from_entry(meta: &Value) -> Self {
        let title = string(meta, "title");
        let name = song_title(title);
        let artist = clean(string(meta, "artist"));
        let (query, artist) = if let Some(credit) = byline(title) {
            (name, Some(credit))
        } else if artist.is_empty() {
            (name, None)
        } else if name.starts_with(&format!("{artist} ")) {
            (name, Some(artist))
        } else {
            (format!("{artist} {name}"), Some(artist))
        };
        Self {
            query,
            artist,
            seconds: meta["duration"].as_f64().unwrap_or_default(),
        }
    }

    fn catalog(artist: &str, title: &str, seconds: f64) -> Option<Self> {
        // Unlike a video title, a catalog title can contain a dash before the edition.
        let artist = clean(artist);
        let title = song_title(title);
        if artist.is_empty() || title.is_empty() {
            return None;
        }
        let query = format!("{artist} {title}");
        (query.len() <= MAX_QUERY_BYTES).then_some(Self {
            query,
            artist: Some(artist),
            seconds,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Evidence {
    Byline,
    Credit,
}

fn evidence(recording: &Recording, info: &Value) -> Option<Evidence> {
    let seconds = recording.seconds;
    let duration = info["duration"].as_f64()?;
    if duration <= 0.
        || live(info)
        || (seconds > 0. && (duration - seconds).abs() > (seconds * 0.05).clamp(3., 12.))
    {
        return None;
    }
    if (!info["artists"].is_null() && !info["artists"].is_array())
        || (!info["artist"].is_null() && !info["artist"].is_string())
    {
        return None;
    }
    let credit = clean(string(info, "artist"));
    let (artist, rank) = if info["artists"].as_array().is_some_and(|a| !a.is_empty()) {
        let listed = clean(&super::artists(info)?);
        if !credit.is_empty() && credit != listed {
            return None;
        }
        (listed, Evidence::Credit)
    } else if !credit.is_empty() {
        (credit, Evidence::Credit)
    } else {
        // A label's account alone cannot establish who performed this track.
        let name = byline(string(info, "title"))?;
        if seconds <= 0. || name != clean(super::first(info, &["channel", "uploader"])) {
            return None;
        }
        (name, Evidence::Byline)
    };
    if artist.is_empty() || recording.artist.as_ref().is_some_and(|a| a != &artist) {
        return None;
    }
    let wanted = recording.query.strip_prefix(&format!("{artist} "))?;
    let track = song_title(string(info, "track"));
    let title = song_title(string(info, "title"));
    let same = |name: &str| name.is_empty() || name == wanted || name == recording.query;
    // The full title may identify a remix even when track names the original.
    (!wanted.is_empty() && (!track.is_empty() || !title.is_empty()) && same(&track) && same(&title))
        .then_some(rank)
}

fn validate(meta: &Value, settings: &Value, order: bool) -> Result<()> {
    let url = string(meta, "url");
    ensure!(
        host(url) == "soundcloud.com",
        crate::i18n::text("неверный адрес SoundCloud", "invalid SoundCloud URL")
    );
    allow(url, settings)?;
    if order {
        let mut info = meta.clone();
        info["webpage_url"] = json!(url);
        check(&info, settings)?;
    }
    if let Some(reason) = store::banned(settings, meta) {
        bail!(reason);
    }
    Ok(())
}

pub fn recheck(track: &Track, settings: &Value, order: bool) -> Result<()> {
    validate(&track.meta, settings, order)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Miss {
    Disabled,
    Insufficient,
    Empty,
    Mismatch,
    Ambiguous,
    Restricted,
    Policy,
    Offline,
    Timeout,
    Failed,
}

impl Miss {
    fn message(self) -> &'static str {
        use crate::i18n::text;
        match self {
            Self::Disabled => text("SoundCloud отключён", "SoundCloud is disabled"),
            Self::Insufficient => text(
                "Не хватает данных для поиска на SoundCloud",
                "Not enough information to search SoundCloud",
            ),
            Self::Empty => text(
                "Поиск SoundCloud не вернул результатов",
                "SoundCloud search returned no results",
            ),
            Self::Mismatch => text(
                "SoundCloud не подтвердил совпадение исполнителя, названия, версии и длительности",
                "SoundCloud metadata did not confirm the artist, title, version and duration",
            ),
            Self::Ambiguous => text(
                "На SoundCloud несколько равнозначных записей. Автозамена отменена",
                "Several SoundCloud recordings match equally. No automatic replacement",
            ),
            Self::Restricted => text(
                "Полная запись на SoundCloud недоступна или доступен только фрагмент",
                "The full SoundCloud recording is unavailable or limited to a preview",
            ),
            Self::Policy => text(
                "Запись SoundCloud отклонена по правилам плеера",
                "Player rules rejected the SoundCloud recording",
            ),
            Self::Offline => text(
                "Нет соединения с SoundCloud. Проверьте сеть и прокси",
                "Cannot reach SoundCloud. Check the network and proxy",
            ),
            Self::Timeout => text("SoundCloud не ответил вовремя", "SoundCloud timed out"),
            Self::Failed => text(
                "Не удалось проверить результаты SoundCloud",
                "Could not verify the SoundCloud results",
            ),
        }
    }

    fn from_lookup(err: anyhow::Error) -> Self {
        if super::connection_lost(&err) {
            return Self::Offline;
        }
        let issue = err
            .downcast_ref::<super::Issue>()
            .copied()
            .unwrap_or_else(|| super::Issue::classify(&err.to_string().to_ascii_lowercase()));
        if matches!(
            issue,
            super::Issue::Format
                | super::Issue::Restricted
                | super::Issue::Missing
                | super::Issue::Login
        ) {
            Self::Restricted
        } else {
            Self::Failed
        }
    }
}

impl std::fmt::Display for Miss {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Miss {}

fn permitted_page(info: &Value, settings: &Value) -> Result<String, Miss> {
    let limited = |f: &Value| {
        f["is_drm"] == true
            || f["has_drm"] == true
            || ["format_id", "format_note"]
                .iter()
                .any(|k| string(f, k).to_ascii_lowercase().contains("preview"))
    };
    if limited(info)
        || info["requested_formats"]
            .as_array()
            .is_some_and(|fs| fs.iter().any(limited))
        || (!info["availability"].is_null() && info["availability"] != "public")
    {
        return Err(Miss::Restricted);
    }
    let raw = string(info, "webpage_url");
    if !http(raw) || host(raw) != "soundcloud.com" {
        return Err(Miss::Failed);
    }
    let page = public_page(raw).ok_or(Miss::Restricted)?;
    if settings["blacklist"].as_array().is_none_or(Vec::is_empty) {
        return Ok(page);
    }
    let mut meta = metadata(info);
    meta["url"] = json!(page);
    if store::banned(settings, &meta).is_some() {
        return Err(Miss::Policy);
    }
    // A publisher credit must not hide a previously blocked channel.
    if string(info, "artist").is_empty() && info["artists"].is_array() {
        meta["artist"] = json!(super::first(info, &["channel", "uploader"]));
        if store::banned(settings, &meta).is_some() {
            return Err(Miss::Policy);
        }
    }
    Ok(page)
}

fn playable(
    info: &Value,
    recording: &Recording,
    settings: &Value,
    order: bool,
) -> Result<(Track, Evidence), Miss> {
    let page = permitted_page(info, settings)?;
    let rank = evidence(recording, info).ok_or(Miss::Mismatch)?;
    let mut track =
        parse_track(info, string(settings, "music_proxy")).map_err(|_| Miss::Restricted)?;
    track.meta["url"] = json!(page);
    recheck(&track, settings, order).map_err(|_| Miss::Policy)?;
    Ok((track, rank))
}

async fn select<F: Future<Output = Result<Value>> + Send>(
    results: &Value,
    recording: &Recording,
    settings: &Value,
    order: bool,
    mut resolve: impl FnMut(String) -> F,
) -> Result<Track, Miss> {
    let entries = results["entries"].as_array().ok_or(Miss::Failed)?;
    if entries.is_empty() {
        return Err(Miss::Empty);
    }
    let mut candidates: Vec<(Evidence, String)> = Vec::new();
    let mut miss = Miss::Mismatch;
    for row in entries.iter().take(5) {
        let Some(rank) = evidence(recording, row) else {
            continue;
        };
        match permitted_page(row, settings) {
            Ok(page) => candidates.push((rank, page)),
            Err(why) => miss = why,
        }
    }
    // A credit beats an uploader-confirmed byline. Never break ties by search order.
    candidates.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
    let mut seen = std::collections::HashSet::new();
    candidates.retain(|(_, page)| seen.insert(page.clone()));
    for (i, (rank, page)) in candidates.iter().take(2).enumerate() {
        if candidates.get(i + 1).is_some_and(|(next, _)| next == rank) {
            return Err(Miss::Ambiguous);
        }
        let info = resolve(page.clone()).await.map_err(Miss::from_lookup)?;
        if public_page(string(&info, "webpage_url")).as_ref() != Some(page) {
            return Err(Miss::Failed);
        }
        match playable(&info, recording, settings, order) {
            Ok((track, actual)) if actual >= *rank => return Ok(track),
            Ok(_) => return Err(Miss::Mismatch),
            Err(why) => miss = why,
        }
    }
    Err(miss)
}

pub async fn find(original: &Value, settings: &Value, order: bool) -> Result<Track> {
    if store::banned(settings, original).is_some() {
        return Err(Miss::Policy.into());
    }
    let recording = Recording::from_entry(original);
    ensure!(
        recording.query.split_whitespace().count() >= 2 && recording.query.len() <= MAX_QUERY_BYTES,
        Miss::Insufficient
    );
    lookup(recording, settings, order).await.map_err(Into::into)
}

pub async fn lookup_catalog(
    artist: &str,
    title: &str,
    seconds: f64,
    settings: &Value,
) -> Result<Option<Track>> {
    let Some(recording) = Recording::catalog(artist, title, seconds) else {
        return Ok(None);
    };
    match lookup(recording, settings, false).await {
        Ok(track) => Ok(Some(track)),
        Err(Miss::Empty | Miss::Mismatch | Miss::Ambiguous | Miss::Restricted | Miss::Policy) => {
            Ok(None)
        }
        Err(why) => Err(why.into()),
    }
}

async fn lookup(recording: Recording, settings: &Value, order: bool) -> Result<Track, Miss> {
    if !enabled(settings) {
        return Err(Miss::Disabled);
    }
    let proxy = string(settings, "music_proxy");
    timeout(Duration::from_secs(18), async {
        let results = extract(
            &format!("scsearch5:{}", recording.query),
            proxy,
            &["--flat-playlist"],
        )
        .await
        .map_err(|err| {
            if super::connection_lost(&err) {
                Miss::Offline
            } else {
                Miss::Failed
            }
        })?;
        select(&results, &recording, settings, order, |page| async move {
            one(&page, proxy, false).await
        })
        .await
    })
    .await
    .map_err(|_| Miss::Timeout)?
}

fn video_page(query: &str) -> Option<String> {
    let key = store::url_key(query);
    let id = key.strip_prefix("yt:")?;
    Some(format!("https://www.youtube.com/watch?v={id}"))
}

async fn oembed(page: &str, proxy: &str, limit: Duration) -> Result<Value> {
    let fetch = std::pin::pin!(read_embed(page, proxy, limit));
    timeout(limit, super::youtube_budget::oembed(page, proxy, fetch)).await?
}

async fn read_embed(page: &str, proxy: &str, limit: Duration) -> Result<Value> {
    let mut client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(limit);
    if !proxy.is_empty() {
        client = client.proxy(reqwest::Proxy::all(proxy)?);
    }
    let endpoint = if page.starts_with("https://soundcloud.com/") {
        "https://soundcloud.com/oembed"
    } else {
        "https://www.youtube.com/oembed"
    };
    let (permit, ()) = super::youtube_budget::admit(youtube(page), async { Ok(()) }).await?;
    let reply = client
        .build()?
        .get(endpoint)
        .query(&[("url", page), ("format", "json")])
        .send()
        .await?;
    if permit.is_some() {
        super::youtube_budget::response(reply.status(), reply.headers())?;
    }
    Ok(reply.error_for_status()?.json().await?)
}

// Only send the public identifier to its provider. In particular, SoundCloud
// private share links have a third path component or a secret_token parameter.
pub(crate) fn public_page(page: &str) -> Option<String> {
    if page.len() > 4096 || page.contains(['\\', '\r', '\n', '\t']) {
        return None;
    }
    let url = url::Url::parse(page)
        .or_else(|_| url::Url::parse(&format!("https://{page}")))
        .ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.port().is_some()
        || url
            .query_pairs()
            .any(|(key, _)| key.eq_ignore_ascii_case("secret_token"))
    {
        return None;
    }
    match url.host_str()? {
        "soundcloud.com" | "www.soundcloud.com" | "m.soundcloud.com" => {
            let path = url.path().strip_prefix('/')?.trim_end_matches('/');
            let (artist, slug) = path.split_once('/')?;
            if [artist, slug].iter().any(|s| {
                s.is_empty()
                    || !s
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
            }) || matches!(
                artist,
                "discover" | "search" | "stations" | "you" | "charts"
            ) || matches!(
                slug,
                "sets"
                    | "tracks"
                    | "albums"
                    | "reposts"
                    | "likes"
                    | "popular-tracks"
                    | "followers"
                    | "following"
            ) {
                return None;
            }
            Some(format!("https://soundcloud.com/{path}"))
        }
        _ => video_page(url.as_str()),
    }
}

fn title(info: &Value, soundcloud: bool) -> Option<String> {
    let mut title = string(info, "title").trim();
    if soundcloud {
        let author = string(info, "author_name").trim();
        if !author.is_empty()
            && let Some(song) = title.strip_suffix(&format!(" by {author}"))
        {
            title = song.trim();
        }
    }
    (!title.is_empty()).then(|| title.split_whitespace().collect::<Vec<_>>().join(" "))
}

pub async fn blocked_title(page: &str, proxy: &str) -> Option<String> {
    let page = public_page(page)?;
    let info = oembed(&page, proxy, Duration::from_secs(3)).await.ok()?;
    title(&info, page.starts_with("https://soundcloud.com/"))
}

// A blocked direct order may have only a video ID. Ask YouTube for the
// public title before searching. Never use an opaque ID as a song name.
pub async fn order_meta(query: &str, proxy: &str) -> Result<Value> {
    if let Some(name) = query.strip_prefix("ytsearch1:") {
        return Ok(json!({"title":name}));
    }
    let page = video_page(query).context(crate::i18n::text(
        "неизвестно название видео",
        "unknown video title",
    ))?;
    let info = oembed(&page, proxy, Duration::from_secs(4)).await?;
    ensure!(
        !string(&info, "title").is_empty(),
        crate::i18n::text("неизвестно название видео", "unknown video title")
    );
    Ok(json!({"title":info["title"],"artist":info["author_name"],"url":query}))
}

#[cfg(test)]
mod fixtures;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_titles_use_only_a_canonical_track_page() {
        let youtube = "https://www.youtube.com/watch?v=jirQpN2wr9A";
        for page in [
            "youtu.be/jirQpN2wr9A?si=sharing",
            "https://music.youtube.com/watch?list=RD&v=jirQpN2wr9A#t=23",
            "https://www.youtube.com/shorts/jirQpN2wr9A",
        ] {
            assert_eq!(public_page(page).as_deref(), Some(youtube));
        }
        assert_eq!(
            public_page("http://m.soundcloud.com/forss/flickermood/?utm_source=abc#t=1").as_deref(),
            Some("https://soundcloud.com/forss/flickermood")
        );
        for page in [
            "not a link",
            "yt:jirQpN2wr9A",
            "ytsearch1:track",
            "https://youtube.com/watch?v=short",
            "https://youtube.com.evil.example/watch?v=jirQpN2wr9A",
            "https://user:password@youtu.be/jirQpN2wr9A",
            "file://soundcloud.com/user/song",
            "http://127.0.0.1/user/song",
            "https://soundcloud.com:8080/user/song",
            "https://on.soundcloud.com/private",
            "https://soundcloud.com/user/sets",
            "https://soundcloud.com/user/title/s-abcdef",
            "https://soundcloud.com/user/title%2Fs-abcdef",
            "https://soundcloud.com/user/title?secret_token=redacted",
        ] {
            assert_eq!(public_page(page), None, "{page}");
        }
    }

    #[test]
    fn public_titles_remove_only_the_soundcloud_author_suffix() {
        let info = json!({"title":"  Written by Us by Forss ", "author_name":"Forss"});
        assert_eq!(title(&info, true).as_deref(), Some("Written by Us"));
        assert_eq!(
            title(&info, false).as_deref(),
            Some("Written by Us by Forss")
        );
        assert_eq!(title(&json!({"title":"  "}), true), None);
        assert_eq!(title(&json!({"error":"private"}), false), None);
    }

    fn result() -> Value {
        json!({"title":"Folded","track":"Folded","artist":"Kehlani","duration":238.2,
            "webpage_url":"https://soundcloud.com/artist/folded", "url":"https://snd.example/audio",
            "vcodec":"none","acodec":"mp3","view_count":530,"like_count":74})
    }

    #[test]
    fn matches_the_recording_and_rejects_other_versions() {
        let recording = Recording::from_entry(
            &json!({"title":"Kehlani - Folded (Lyrics)", "artist":"Lyrics Channel", "duration":239.}),
        );
        assert_eq!(recording.query, "kehlani folded");
        assert_eq!(
            recording.query,
            Recording::from_entry(
                &json!({"title":"Folded [Official Audio]","artist":"Kehlani - Topic"})
            )
            .query
        );
        let s = json!({"music_sites":["soundcloud.com"]});
        assert!(playable(&result(), &recording, &s, true).is_ok());
        for (k, v) in [
            ("title", json!("Folded (Acapella)")),
            ("title", json!("Folded - Remix")),
            ("artist", json!("Someone Else")),
            ("duration", json!(30.)),
            ("webpage_url", json!("https://soundcloud.com.example/fake")),
            ("is_live", json!(true)),
            ("has_drm", json!(true)),
            ("format_id", json!("preview_mp3")),
        ] {
            let mut other = result();
            other[k] = v;
            assert!(playable(&other, &recording, &s, true).is_err(), "{other}");
        }
    }

    #[test]
    fn catalog_editions_keep_the_artist_and_match_both_titles() {
        let mut info = result();
        info["artist"] = json!("Blue Sky");
        info["track"] = json!("Night (Radio Edit)");
        info["title"] = json!("Blue Sky - Night (Radio Edit)");
        for dash in ["-", "–", "—"] {
            let title = format!("Night {dash} Radio Edit");
            let song = Recording::catalog("Blue Sky", &title, 238.).unwrap();
            assert_eq!(song.query, "blue sky night radio edit");
            assert!(evidence(&song, &info).is_some());
            let mut other = info.clone();
            other["title"] = json!("Blue Sky - Night");
            assert!(evidence(&song, &other).is_none());
            other["artist"] = json!("Blue");
            other["track"] = json!("Sky Night (Radio Edit)");
            other["title"] = info["title"].clone();
            assert!(evidence(&song, &other).is_none());
        }
    }

    #[test]
    fn catalog_query_limit_counts_utf8_bytes() {
        let title = "я".repeat(148);
        assert!(Recording::catalog("AB", &title, 180.).is_some());
        assert!(Recording::catalog("ABC", &title, 180.).is_some());
        assert!(Recording::catalog("ABCD", &title, 180.).is_none());
    }

    #[test]
    fn fallback_obeys_policy_for_the_actual_soundcloud_track() {
        let s = json!({"music_sites":["youtube.com","soundcloud.com"]});
        let recording = Recording::catalog("Kehlani", "Folded", 238.).unwrap();
        assert!(youtube("https://music.youtube.com/watch?v=abcdefghijk"));
        assert!(!youtube("https://notyoutube.com/watch?v=abcdefghijk"));
        for (k, v) in [
            ("music_sites", json!(["youtube.com"])),
            ("music_max_minutes", json!(3)),
            ("music_min_views", json!(1000)),
            ("music_min_likes", json!(75)),
            ("blacklist", json!(["Folded"])),
            ("blacklist", json!(["https://soundcloud.com/artist/folded"])),
        ] {
            let mut changed = s.clone();
            changed[k] = v;
            assert!(
                playable(&result(), &recording, &changed, true).is_err(),
                "{changed}"
            );
        }
    }
}
