use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use url::Url;

mod imports;
mod playlists;
mod shuffle;

pub fn read_json(path: &Path, default: Value) -> Value {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or(default)
}

pub(crate) fn prepare_json(
    path: &Path,
    data: &impl Serialize,
    format: impl serde_json::ser::Formatter,
) -> Result<tempfile::NamedTempFile> {
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
    {
        let mut writer = BufWriter::new(tmp.as_file_mut());
        data.serialize(&mut serde_json::Serializer::with_formatter(
            &mut writer,
            format,
        ))?;
        writer.flush()?;
    }
    Ok(tmp)
}

pub fn write_json(path: &Path, data: &impl Serialize) -> Result<()> {
    prepare_json(path, data, serde_json::ser::PrettyFormatter::new())?.persist(path)?;
    Ok(())
}

// Playlists and request history are rewritten frequently and can contain
// thousands of entries. Keep editable settings in their indented format.
pub fn write_compact_json(path: &Path, data: &impl Serialize) -> Result<()> {
    prepare_json(path, data, serde_json::ser::CompactFormatter)?.persist(path)?;
    Ok(())
}

// A receipt may become the only copy of a paid request. Flush its contents
// before publishing the replacement and before acknowledging the write.
pub fn write_synced_json(path: &Path, data: &impl Serialize) -> Result<()> {
    let tmp = prepare_json(path, data, serde_json::ser::CompactFormatter)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

// Never silently replace an unreadable user library with a fresh empty playlist.
fn load_config<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(T::default()),
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice(&bytes) {
        Ok(config) => Ok(config),
        Err(err) => {
            let mut backup = tempfile::Builder::new()
                .prefix(&format!(
                    "{}-",
                    path.file_name().unwrap_or_default().to_string_lossy()
                ))
                .suffix(".bak")
                .tempfile_in(path.parent().unwrap_or(Path::new(".")))?;
            backup.write_all(&bytes)?;
            let (_, saved) = backup.keep()?;
            crate::log(format!(
                "{}: {err}, backup: {}",
                path.display(),
                saved.display()
            ));
            Ok(T::default())
        }
    }
}

pub fn widget_mode(value: &Value) -> bool {
    matches!(
        value.as_str(),
        Some("auto" | "cover" | "mini" | "clip" | "off")
    )
}

pub fn uses_glass(value: &Value) -> bool {
    matches!(value.as_str(), Some("glass" | "pulse_glass"))
}

// The first activation starts with the user's current design. Once selected,
// the desktop theme is independent, even when the OBS source is turned off.
pub fn personal_theme(s: &Value) -> &str {
    [&s["personal_overlay"]["theme"], &s["widget_theme"]]
        .into_iter()
        .find(|v| widget_theme(v))
        .and_then(Value::as_str)
        .unwrap_or("island")
}

pub fn personal_mode(s: &Value) -> &str {
    match s["personal_overlay"]["mode"].as_str() {
        Some(v @ ("mini" | "auto")) => v,
        _ => "cover",
    }
}

pub fn widget_theme(value: &Value) -> bool {
    matches!(
        value.as_str(),
        Some(
            "island"
                | "glass"
                | "mist"
                | "panorama"
                | "orbit"
                | "ticket"
                | "cassette"
                | "xp"
                | "deck"
                | "snapshot"
                | "turntable"
                | "garden"
                | "jelly"
                | "cat"
                | "pulse"
                | "pulse_mist"
                | "pulse_glass"
                | "thorns"
                | "thorns_ink"
                | "shards"
                | "zine"
        )
    )
}

pub fn normalize_client_id(cid: &str) -> String {
    cid.trim().chars().take(100).collect()
}

#[cfg(test)]
pub fn settings(dir: &Path) -> Value {
    try_settings(dir).unwrap()
}

const MUSIC_SITES: [&str; 3] = ["youtube.com", "youtu.be", "soundcloud.com"];

// Accept older domain lists, keeping opted-out services disabled. Both
// YouTube hostnames belong to the same switch, including short links.
pub fn music_sites(sites: &[Value]) -> Value {
    let mut youtube = false;
    let mut cloud = false;
    for site in sites.iter().filter_map(Value::as_str) {
        let site = site.trim().to_ascii_lowercase();
        match site.strip_prefix("www.").unwrap_or(&site) {
            "youtube.com" | "youtu.be" | "music.youtube.com" | "m.youtube.com" => youtube = true,
            "soundcloud.com" | "on.soundcloud.com" | "m.soundcloud.com" => cloud = true,
            _ => {}
        }
    }
    json!(
        MUSIC_SITES
            .into_iter()
            .filter(|s| if *s == "soundcloud.com" {
                cloud
            } else {
                youtube
            })
            .collect::<Vec<_>>()
    )
}

#[cfg(test)]
pub fn try_settings(dir: &Path) -> Result<Value> {
    let (settings, missing) = read_settings(dir)?;
    if missing {
        ensure_settings(dir, &settings)?;
    }
    Ok(settings)
}

pub const MIX_KEYS: [&str; 15] = [
    "switch_fade_ms",
    "switch_fade_manual_ms",
    "crossfade_seconds",
    "crossfade_gapless",
    "switch_fade_manual",
    "crossfade_curve",
    "crossfade_bass",
    "crossfade_beat",
    "ducking",
    "ducking_device",
    "ducking_threshold",
    "ducking_reduction",
    "ducking_hold_ms",
    "ducking_release_ms",
    "ducking_monitor",
];

pub fn valid_mix_option(key: &str, value: &Value) -> bool {
    let within = |low, high| value.as_i64().is_some_and(|n| (low..=high).contains(&n));
    match key {
        "switch_fade_ms" => within(100, 5000) || value == 0,
        "switch_fade_manual_ms" => within(100, 3000),
        "crossfade_seconds" => within(0, i64::from(crate::audio::crossfade::MAX_SECONDS)),
        "crossfade_curve" => matches!(value.as_str(), Some("auto" | "fade" | "rise" | "linear")),
        "crossfade_bass" | "crossfade_beat" | "crossfade_gapless" | "switch_fade_manual"
        | "ducking" | "ducking_monitor" => value.is_boolean(),
        "ducking_threshold" => within(-60, -10),
        "ducking_reduction" => within(3, 30),
        "ducking_hold_ms" => within(200, 4000),
        "ducking_release_ms" => within(100, 3000),
        "ducking_device" => value
            .as_str()
            .is_some_and(|name| name.len() <= 1024 && !name.contains(char::is_control)),
        _ => false,
    }
}

// Reading the port must not create files before this instance owns the listener.
pub fn read_settings(dir: &Path) -> Result<(Value, bool)> {
    let path = dir.join("player.json");
    let mut s = json!({
        "port": 8735, "language": "auto", "client_id": "", "music_min_views": 0, "music_min_likes": 0,
        "music_max_minutes": 10, "music_proxy": "",
        "music_sites": MUSIC_SITES, "donation_rules": crate::donations::Rules::default(),
        "device_self": "", "device_stream": "", "volume_self": 0.5, "volume_stream": 0.7,
        "switch_fade_ms": 5000, "switch_fade_manual": true, "crossfade_gapless": true,
        "crossfade_seconds": 5, "crossfade_curve": "auto", "crossfade_bass": true, "crossfade_beat": true,
        "ducking": false, "ducking_device": "",
        "ducking_threshold": -36, "ducking_reduction": 12, "ducking_monitor": false,
        "ducking_hold_ms": 1200, "ducking_release_ms": 900,
        "widget_mode": "cover", "widget_theme": "island", "widget_expand": 8, "normalize": true, "orders_first": true,
        "obs_bridge": false, "obs_canvas": false, "obs_port": 4455,
        "cover_transition": true, "music_glow": false, "prefetch_count": 5,
        "blacklist": [], "blacklist_titles": {}, "rewards": []
    });
    s["switch_fade_manual_ms"] = json!(1500);
    // Only a genuinely new installation can start with empty settings.
    // Otherwise shutdown or a delayed slider write would replace the original.
    match fs::read(&path) {
        Ok(bytes) => {
            let saved = serde_json::from_slice::<serde_json::Map<String, Value>>(&bytes).context(
                crate::i18n::text(
                    "Повреждён player.json. Проверьте файл настроек и запустите плеер снова",
                    "Invalid player.json. Check your settings file and restart Luma.",
                ),
            )?;
            // A corrupted named input must not silently open the system microphone.
            let bad_input = saved
                .get("ducking_device")
                .is_some_and(|v| !valid_mix_option("ducking_device", v));
            for (key, mut value) in saved {
                let valid = match key.as_str() {
                    "ducking" if bad_input => false,
                    k if MIX_KEYS.contains(&k) => valid_mix_option(k, &value),
                    "obs_password" => false,
                    "port" | "obs_port" => value.as_u64().is_some_and(|n| (1..=65535).contains(&n)),
                    "volume_self" | "volume_stream" => {
                        value.as_f64().is_some_and(|n| (0.0..=1.0).contains(&n))
                    }
                    "music_min_views" | "music_min_likes" => {
                        value.as_u64().is_some_and(|n| n <= 2_000_000_000)
                    }
                    "music_max_minutes" => value.as_u64().is_some_and(|n| n <= 600),
                    "widget_expand" => value.as_u64().is_some_and(|n| n <= 60),
                    "prefetch_count" => value.as_u64().is_some_and(|n| (3..=5).contains(&n)),
                    "language" => crate::i18n::valid(&value),
                    "widget_mode" => widget_mode(&value),
                    "widget_theme" if value == "poster" => {
                        value = json!("deck");
                        true
                    }
                    "widget_theme" if value == "vinyl" => {
                        value = json!("panorama");
                        true
                    }
                    "widget_theme" if value == "spectrum" => {
                        value = json!("ticket");
                        true
                    }
                    "widget_theme" => widget_theme(&value),
                    "donation_rules" => crate::donations::Rules::parse(&value).is_ok(),
                    "blacklist_titles" => value.is_object(),
                    "music_sites" => {
                        let Some(list) = value.as_array() else {
                            continue;
                        };
                        value = music_sites(list);
                        true
                    }
                    "blacklist" | "rewards" => {
                        let Some(list) = value.as_array_mut() else {
                            continue;
                        };
                        list.retain(Value::is_string);
                        true
                    }
                    _ => match s.get(&key) {
                        Some(Value::String(_)) => value.is_string(),
                        Some(Value::Bool(_)) => value.is_boolean(),
                        _ => true, // Keep extension fields from other versions.
                    },
                };
                if valid {
                    s[key] = value;
                }
            }
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((s, true)),
        Err(err) => return Err(err).context(crate::i18n::text(
            "Не удалось прочитать player.json. Проверьте доступ к файлу и запустите плеер снова",
            "Could not read player.json. Check file permissions and restart Luma.",
        )),
    }
    s["client_id"] = json!(normalize_client_id(
        s["client_id"].as_str().unwrap_or_default()
    ));
    Ok((s, false))
}

pub fn ensure_settings(dir: &Path, settings: &Value) -> Result<()> {
    let path = dir.join("player.json");
    let message = crate::i18n::text(
        "Не удалось создать файл настроек player.json",
        "Could not create the settings file player.json",
    );
    prepare_json(&path, settings, serde_json::ser::PrettyFormatter::new())
        .context(message)?
        .persist_noclobber(path)
        .context(message)?;
    Ok(())
}

/// Only known services have aliases. For other hosts even a trailing
/// slash, a fragment or the name of a query parameter can select a track.
pub fn url_key(url: &str) -> String {
    let Some(parsed) = Url::parse(url)
        .ok()
        .filter(Url::has_host)
        .or_else(|| Url::parse(&format!("https://{url}")).ok())
    else {
        return url.to_owned();
    };
    let Some(host) = parsed.host_str() else {
        return url.to_owned();
    };
    let alias = host.strip_prefix("www.").unwrap_or(host);
    let alias = alias.strip_prefix("m.").unwrap_or(alias);
    if !matches!(
        alias,
        "youtube.com"
            | "youtu.be"
            | "music.youtube.com"
            | "rutube.ru"
            | "soundcloud.com"
            | "vk.com"
            | "vkvideo.ru"
    ) || !matches!(parsed.scheme(), "http" | "https")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return parsed.into();
    }
    let host = alias;
    let path = parsed.path().trim_end_matches('/');
    let id = if host == "youtu.be" {
        Some(path.trim_start_matches('/').to_owned())
    } else if host == "youtube.com" || host.ends_with(".youtube.com") {
        if path == "/watch" {
            parsed
                .query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
        } else {
            ["/embed/", "/shorts/", "/live/"]
                .iter()
                .find_map(|p| path.strip_prefix(p).map(str::to_owned))
        }
    } else {
        None
    };
    if parsed.port().is_none()
        && let Some(id) = id.filter(|id| {
            id.len() == 11
                && id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
        })
    {
        return format!("yt:{id}");
    }
    let mut key = format!("{}://{host}", parsed.scheme());
    if let Some(port) = parsed.port() {
        key.push(':');
        key.push_str(&port.to_string());
    }
    key.push_str(path);
    if parsed.query().is_some() {
        // Keep unknown parameters, including duplicate keys in their original order.
        // A host can use the query as the only identifier of a track.
        let mut pairs: Vec<_> = parsed
            .query_pairs()
            .filter(|(k, _)| {
                let k = k.to_ascii_lowercase();
                !k.starts_with("utm_")
                    && !matches!(k.as_str(), "ref" | "ref_src" | "fbclid" | "gclid" | "yclid")
            })
            .collect();
        if !pairs.is_empty() {
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
            key.push('?');
            key.push_str(
                &url::form_urlencoded::Serializer::new(String::new())
                    .extend_pairs(pairs)
                    .finish(),
            );
        }
    }
    if let Some(fragment) = parsed.fragment() {
        key.push('#');
        key.push_str(fragment);
    }
    key
}

fn norm(s: &str) -> String {
    s.to_lowercase().replace('ё', "е")
}

// Match trackUrl in the panel. A slash in a name such as AC/DC is text.
pub fn blacklist_link(entry: &str) -> bool {
    static LINK: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(?i)^https?://|^[a-z0-9_-]+(?:\.[a-z0-9_-]+)+(?::[0-9]+)?/\S*$").unwrap()
    });
    LINK.is_match(entry.trim())
}

pub fn blacklist_key(entry: &str) -> Option<String> {
    blacklist_link(entry).then(|| url_key(entry.trim()))
}

pub fn add_blacklist_entry(s: &mut Value, entry: &str, title: Option<&str>) -> bool {
    let Some(list) = s["blacklist"].as_array_mut() else {
        return false;
    };
    if entry.is_empty() {
        return false;
    }
    let key = blacklist_key(entry);
    let existing = list
        .iter()
        .filter_map(Value::as_str)
        .find(|v| *v == entry || (key.is_some() && blacklist_key(v) == key));
    let added = existing.is_none();
    let saved = existing.unwrap_or(entry).to_owned();
    if added {
        list.push(json!(entry));
    }
    let named = title.is_some() && set_blacklist_title(s, &saved, title);
    added || named
}

pub struct Blacklist {
    rules: Value,
    urls: HashSet<String>,
    words: Vec<Arc<Regex>>,
}

impl Blacklist {
    pub fn new(s: &Value) -> Arc<Self> {
        // Settings snapshots can differ while an order is being checked.
        // Reuse only an exact match and never hold this lock during compilation.
        static LAST: parking_lot::Mutex<Option<Arc<Blacklist>>> = parking_lot::Mutex::new(None);
        let rules = &s["blacklist"];
        let previous = LAST.lock().clone();
        if let Some(list) = &previous
            && list.rules == *rules
        {
            return list.clone();
        }
        let list = Arc::new(Self::compile(rules, previous.as_deref()));
        *LAST.lock() = Some(list.clone());
        list
    }

    fn compile(rules: &Value, previous: Option<&Self>) -> Self {
        // An edit may add, remove or reorder rules. Keep the new order when
        // reporting the first match, sharing any unchanged regular expressions.
        let compiled: HashMap<_, _> = previous
            .into_iter()
            .flat_map(|b| &b.words)
            .map(|rx| (rx.as_str(), rx))
            .collect();
        let mut urls = HashSet::new();
        let mut words = Vec::new();
        for item in rules
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
        {
            if let Some(key) = blacklist_key(item) {
                urls.insert(key);
            } else if !item.trim_matches('*').is_empty() {
                let pattern = regex::escape(&norm(item)).replace(r"\*", r"\w*");
                let pattern = format!(r"\b{pattern}\b");
                if let Some(&rx) = compiled.get(pattern.as_str()) {
                    words.push(rx.clone());
                } else if let Ok(rx) = Regex::new(&pattern) {
                    words.push(Arc::new(rx));
                }
            }
        }
        Self {
            rules: rules.clone(),
            urls,
            words,
        }
    }

    pub fn reason(&self, t: &Value) -> Option<String> {
        if !self.urls.is_empty()
            && t["url"]
                .as_str()
                .is_some_and(|url| self.urls.contains(&url_key(url)))
        {
            return Some(
                crate::i18n::text("трек в чёрном списке", "Track is on the blocklist").into(),
            );
        }
        let title = t["title"].as_str().unwrap_or_default();
        let artist = t["artist"].as_str().unwrap_or_default();
        if self.words.is_empty() || (title.is_empty() && artist.is_empty()) {
            return None;
        }
        let text = norm(&format!("{title} {artist}"));
        self.words.iter().find_map(|rx| rx.find(&text)).map(|m| {
            crate::tr!(
                "«{}» в чёрном списке",
                "“{}” is on the blocklist",
                m.as_str()
            )
        })
    }
}

// Catalogue placeholders are sometimes the URL itself. Never promote a
// playback URL (which may contain a signature) to a displayed track title.
pub fn blacklist_name<'a>(entry: &str, name: &'a str) -> Option<&'a str> {
    let name = name.trim();
    (!name.is_empty()
        && !name.contains("://")
        && !name.chars().any(char::is_control)
        && (!name.contains('/') || url_key(name) != url_key(entry.trim())))
    .then_some(name)
}

pub fn set_blacklist_title(s: &mut Value, entry: &str, title: Option<&str>) -> bool {
    let Some(title) = title else {
        return s["blacklist_titles"]
            .as_object_mut()
            .is_some_and(|titles| titles.remove(entry).is_some());
    };
    let Some(name) = blacklist_name(entry, title) else {
        return false;
    };
    if !blacklist_link(entry)
        || !s["blacklist"]
            .as_array()
            .is_some_and(|list| list.iter().any(|item| item == entry))
        || s["blacklist_titles"][entry] == name
    {
        return false;
    }
    if !s["blacklist_titles"].is_object() {
        s["blacklist_titles"] = json!({});
    }
    s["blacklist_titles"][entry] = json!(name);
    true
}

pub fn banned(s: &Value, t: &Value) -> Option<String> {
    if s["blacklist"].as_array().is_none_or(Vec::is_empty) {
        return None;
    }
    Blacklist::new(s).reason(t)
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub pos: usize,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub tracks: Arc<Vec<Value>>,
    // Each mixed row points to its slot in the original order. Clients
    // only need a flag, the full permutation belongs in the playlist file.
    #[serde(
        default,
        rename(serialize = "smart_mix"),
        skip_serializing_if = "Option::is_none",
        serialize_with = "mix_flag"
    )]
    original_order: Option<Arc<Vec<usize>>>,
    #[serde(default, skip_serializing)]
    mix_version: u32,
    // An edit or a saved-only reorder can leave new inputs unscanned.
    #[serde(default, skip_serializing)]
    mix_pending: bool,
    // Private recovery data belongs to the exact playlist revision on disk.
    // Never include catalogue rows or job state in the client library view.
    #[serde(default, skip_serializing)]
    pub(crate) import: Option<Arc<Value>>,
}

fn mix_flag<S: serde::Serializer>(
    order: &Option<Arc<Vec<usize>>>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_bool(order.is_some())
}

pub(crate) fn same_mix_duration(measured: f64, actual: f64) -> bool {
    measured <= 0. || actual <= 0. || (measured - actual).abs() <= 1.
}

// A provisional annotation must not survive the discovery of a different cut.
pub(crate) fn check_mix_duration(track: &mut Value) {
    let Some(measured) = track["mix_duration"].as_f64() else {
        return;
    };
    let Some(actual) = track["duration"].as_f64().filter(|v| *v > 0.) else {
        return;
    };
    if let Some(fields) = track.as_object_mut() {
        let usable = same_mix_duration(measured, actual);
        if !usable || measured == actual.round() {
            fields.remove("mix_duration");
        }
        if !usable {
            for key in ["mix_bpm", "mix_key", "mix_intro", "mix_outro"] {
                fields.remove(key);
            }
        }
    }
}

pub(crate) fn row_key(track: &Value) -> &str {
    track["row_id"]
        .as_str()
        .or_else(|| track["url"].as_str())
        .unwrap_or_default()
}

pub fn track_keys(tracks: &[Value]) -> Vec<String> {
    tracks
        .iter()
        .map(|t| {
            t["url"]
                .as_str()
                .filter(|url| !url.is_empty())
                .map(url_key)
                .unwrap_or_default()
        })
        .collect()
}

pub(crate) enum MixFocus {
    Playing(String),
    Resume(usize),
}

impl Playlist {
    // Bump when cached measurements should be ranked again.
    const MIX_VERSION: u32 = 5;

    pub(crate) fn needs_mix_refresh(&self) -> bool {
        self.smart_mix() && self.mix_version < Self::MIX_VERSION
    }

    pub fn smart_mix(&self) -> bool {
        self.original_order.is_some()
    }

    fn playing_slot(&self, key: &str) -> Option<usize> {
        if key.is_empty() {
            return None;
        }
        self.pos
            .checked_sub(1)
            .filter(|&i| self.tracks.get(i).is_some_and(|t| row_key(t) == key))
            .or_else(|| self.tracks.iter().position(|t| row_key(t) == key))
    }

    fn mix_position(
        &self,
        focus: Option<MixFocus>,
        remap: impl Fn(usize) -> Option<usize>,
    ) -> usize {
        // A live song advances to its successor. A return from a request
        // stays on the queued occurrence, including a wrap back to slot zero.
        match focus {
            Some(MixFocus::Resume(i)) => return remap(i).unwrap_or(0),
            Some(MixFocus::Playing(key)) => {
                if let Some(i) = self.playing_slot(&key).and_then(&remap) {
                    return i + 1;
                }
            }
            None => {}
        }
        if self.pos == 0 {
            0
        } else {
            remap(self.pos).unwrap_or(0)
        }
    }

    pub(crate) fn preserve_mix_order(&mut self) {
        if self.original_order.is_none() {
            self.original_order = Some(Arc::new((0..self.tracks.len()).collect()));
            self.mix_pending = true;
        }
        self.mix_version = Self::MIX_VERSION;
    }

    pub(crate) fn original_slots(&self) -> Option<Arc<Vec<usize>>> {
        self.original_order.clone()
    }

    pub(crate) fn completed_mix_rows(&self) -> Option<Vec<&Value>> {
        if self.mix_pending {
            return None;
        }
        let order = self.original_order.as_deref()?;
        // The loader validated this permutation. Rebuild only references,
        // leaving the saved order and the playback cursor untouched.
        let mut original: Vec<_> = self.tracks.iter().collect();
        for (row, &slot) in self.tracks.iter().zip(order) {
            original[slot] = row;
        }
        Some(original)
    }

    // Both imports and history are bounded batches. Index the requested
    // keys and scan the playlist without retaining all its normalized URLs.
    pub fn missing_keys<'a>(&self, keys: &'a [String]) -> HashSet<&'a str> {
        let mut missing: HashSet<_> = keys
            .iter()
            .map(String::as_str)
            .filter(|key| !key.is_empty())
            .collect();
        for track in self.tracks.iter() {
            if missing.is_empty() {
                break;
            }
            if let Some(url) = track["url"].as_str() {
                missing.remove(url_key(url).as_str());
            }
        }
        missing
    }

    // Positions from the import are hints. A drag, shuffle or removal may
    // move the track while it waits for a lookup or a batch to complete.
    pub fn pending_index(&self, index: usize, url: &str) -> Option<usize> {
        let pending =
            |t: &Value| t["url"] == url && t["duration"].as_f64().unwrap_or_default() <= 0.;
        if self.tracks.get(index).is_some_and(pending) {
            Some(index)
        } else {
            self.tracks.iter().position(pending)
        }
    }
}

#[derive(Clone, Default)]
pub struct Library {
    pub active: String,
    pub liked: String,
    pub lists: Vec<Playlist>,
    pub rev: u64,
    path: Option<PathBuf>,
    save_error: Option<String>,
    dirty: bool,
    files: HashMap<String, playlists::Saved>,
    changed: HashSet<String>,
}

impl Library {
    pub fn load(dir: &Path) -> Self {
        let path = dir.join("playlists.json");
        let mut lib = match playlists::load(&path) {
            Ok(data) => Self {
                path: Some(path),
                ..data
            },
            Err(err) => {
                crate::log(format!("playlists.json: {err}"));
                Self {
                    save_error: Some(crate::tr!(
                        "Не удалось прочитать playlists.json. Запись отключена для защиты данных. Проверьте доступ и перезапустите плеер. {err}",
                        "Could not read playlists.json. Saving is disabled to protect your data. Check file permissions and restart Luma. {err}"
                    )),
                    ..Self::default()
                }
            }
        };
        lib.rev = 1;
        if lib.lists.is_empty() {
            lib.create(crate::i18n::text("Фон", "Background"), true, "");
        } else if lib.get(&lib.active).is_none() {
            lib.active.clone_from(&lib.lists[0].id);
        }
        if lib.files.is_empty() && lib.save_error.is_none() {
            lib.persist();
        }
        lib
    }

    fn save(&mut self) {
        self.rev += 1;
        self.persist();
    }

    fn save_later(&mut self) {
        self.rev += 1;
        self.dirty = true;
    }

    fn persist(&mut self) {
        // Never overwrite a library that was inaccessible at startup.
        if let Some(path) = &self.path {
            let prepared = playlists::prepare(self, path);
            self.publish(prepared);
        }
    }

    fn publish(&mut self, prepared: Result<playlists::Pending>) {
        let result = prepared.and_then(|batch| {
            if !batch.commit(self)? {
                let retry = playlists::prepare(self, self.path.as_ref().unwrap())?;
                anyhow::ensure!(
                    retry.commit(self)?,
                    "Playlist files changed during publication"
                );
            }
            Ok(())
        });
        if result.is_ok() {
            self.changed.clear();
        }
        self.record_write(result);
    }

    fn record_write(&mut self, result: Result<()>) {
        self.dirty = false;
        self.save_error = result.err().map(|err| {
            crate::log(format!("playlists.json: {err}"));
            crate::tr!("Изменения плейлистов остались в памяти. Проверьте доступ к playlists.json и папке Playlists. Повторите сохранение до выхода. {err}",
                "Playlist changes are in memory only. Check access to playlists.json and the Playlists folder. Retry saving before you exit. {err}")
        });
    }

    // Snapshot only the playlist headers and shared track arrays. Build the
    // file off the playback path. Only publish if no later edit has won.
    pub async fn flush_pending(inner: &crate::Shared) {
        let snapshot = {
            let engine = inner.lock();
            let lib = &engine.lib;
            if !lib.dirty || lib.path.is_none() || lib.save_error.is_some() {
                return;
            }
            lib.clone()
        };
        let rev = snapshot.rev;
        let temp = tokio::task::spawn_blocking(move || {
            playlists::prepare(&snapshot, snapshot.path.as_ref().unwrap())
        })
        .await
        .map_err(anyhow::Error::from)
        .and_then(|r| r);
        inner.lock().lib.commit_pending(rev, temp);
    }

    fn commit_pending(&mut self, rev: u64, temp: Result<playlists::Pending>) {
        if self.dirty && self.rev == rev && self.path.is_some() {
            self.publish(temp);
        }
    }

    pub fn flush_on_exit(&mut self) -> Result<()> {
        if self.dirty || self.can_retry() {
            self.persist();
        }
        // A protected library is deliberately read-only after a failed load.
        anyhow::ensure!(
            !self.can_retry(),
            crate::i18n::text(
                "Не удалось сохранить плейлисты при выходе. Проверьте доступ к playlists.json и папке Playlists.",
                "Could not save playlists on exit. Check access to playlists.json and the Playlists folder."
            )
        );
        Ok(())
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    pub(crate) fn write_pending(&self) -> bool {
        self.dirty && self.path.is_some() && self.save_error.is_none()
    }

    pub fn can_retry(&self) -> bool {
        self.save_error.is_some() && self.path.is_some()
    }

    pub fn retry_save(&mut self) {
        if self.can_retry() {
            self.persist();
        }
    }

    pub fn get(&self, pid: &str) -> Option<&Playlist> {
        self.lists.iter().find(|p| p.id == pid)
    }

    fn get_mut(&mut self, pid: &str) -> Option<&mut Playlist> {
        self.lists.iter_mut().find(|p| p.id == pid)
    }

    fn allocate_id(&self) -> String {
        // Roulette settings can outlive a deleted playlist, even across restarts.
        // Keep existing IDs and leave the old numeric namespace unused.
        loop {
            let id = format!("p{:032x}", rand::random::<u128>());
            if self.get(&id).is_none() {
                return id;
            }
        }
    }

    pub fn create(&mut self, name: &str, select: bool, source: &str) -> String {
        let id = self.insert_playlist(name, source);
        if select {
            self.active.clone_from(&id);
        }
        self.save();
        id
    }

    fn insert_playlist(&mut self, name: &str, source: &str) -> String {
        let id = self.allocate_id();
        let name = name.trim();
        self.lists.push(Playlist {
            id: id.clone(),
            name: if name.is_empty() {
                crate::i18n::text("Плейлист", "Playlist").into()
            } else {
                name.chars().take(60).collect()
            },
            pos: 0,
            source: source.into(),
            tracks: Arc::default(),
            import: None,
            original_order: None,
            mix_version: 0,
            mix_pending: false,
        });
        id
    }

    pub(crate) fn update_measurements(&mut self, pid: &str, tracks: Vec<Value>) {
        let Some(p) = self.get_mut(pid) else { return };
        debug_assert_eq!(tracks.len(), p.tracks.len());
        if *p.tracks != tracks {
            p.tracks = Arc::new(tracks);
            self.changed.insert(pid.to_owned());
            self.save_later();
        }
    }

    pub(crate) fn update_measured_rows(
        &mut self,
        pid: &str,
        rows: impl Iterator<Item = (usize, Value)>,
    ) {
        let Some(p) = self.get_mut(pid) else { return };
        let tracks = Arc::make_mut(&mut p.tracks);
        for (index, row) in rows {
            tracks[index] = row;
        }
        self.changed.insert(pid.to_owned());
        self.save_later();
    }

    pub(crate) fn apply_mix(
        &mut self,
        pid: &str,
        tracks: Vec<Value>,
        mut order: Vec<usize>,
        focus: Option<MixFocus>,
        scan_pending: bool,
    ) {
        let Some(p) = self.get_mut(pid) else { return };
        debug_assert_eq!(order.len(), p.tracks.len());
        p.pos = p.mix_position(focus, |slot| order.iter().position(|&old| old == slot));
        p.tracks = Arc::new(tracks);
        // A refresh permutes playing slots. Compose with the first
        // permutation so turning the mix off still restores the user's list.
        if let Some(original) = &p.original_order {
            for slot in &mut order {
                *slot = original[*slot];
            }
        } else {
            p.mix_pending = scan_pending;
        }
        p.original_order = Some(Arc::new(order));
        p.mix_version = Playlist::MIX_VERSION;
        self.changed.insert(pid.to_owned());
        self.save_later();
    }

    pub(crate) fn restore_order(&mut self, pid: &str, focus: Option<MixFocus>) {
        let Some(p) = self.get_mut(pid) else { return };
        let Some(order) = p.original_order.take() else {
            return;
        };
        p.mix_pending = false;
        p.pos = p.mix_position(focus, |slot| order.get(slot).copied());
        // Resolve permutation cycles in place. Edits to metadata survive.
        let mut order = Arc::unwrap_or_clone(order);
        let rows = Arc::make_mut(&mut p.tracks);
        for i in 0..order.len() {
            while order[i] != i {
                let j = order[i];
                order.swap(i, j);
                rows.swap(i, j);
            }
        }
        self.changed.insert(pid.to_owned());
        self.save_later();
    }

    // The same broadcast always addresses the same personal playlist, even
    // after a restart. Create it fully populated in one durable library edit.
    pub(crate) fn save_broadcast(&mut self, id: &str, name: &str, tracks: Vec<Value>) -> usize {
        if self.get(id).is_some() {
            return self.add(id, tracks);
        }
        let count = tracks.len();
        self.lists.push(Playlist {
            id: id.into(),
            name: name.chars().take(60).collect(),
            pos: 0,
            source: String::new(),
            tracks: Arc::new(tracks),
            import: None,
            original_order: None,
            mix_version: 0,
            mix_pending: false,
        });
        self.save();
        count
    }

    pub fn collection(
        &mut self,
        pid: Option<&str>,
        name: &str,
        source: &str,
        tracks: Vec<Value>,
    ) -> Option<(String, usize)> {
        let keys = track_keys(&tracks);
        if keys.iter().all(String::is_empty) {
            return pid.map(|id| (id.to_owned(), 0));
        }
        // None means an explicitly new collection, even when the active
        // playlist is empty. Publish the name and first tracks in one save.
        let id = if let Some(pid) = pid {
            let p = self.get_mut(pid)?;
            if p.tracks.is_empty() {
                p.source = source.into();
                if !name.trim().is_empty() {
                    p.name = name.trim().chars().take(60).collect();
                }
                pid.to_owned()
            } else {
                self.insert_playlist(name, source)
            }
        } else {
            self.insert_playlist(name, source)
        };
        let added = self.add_with_keys(&id, tracks, &keys);
        Some((id, added))
    }

    pub fn rename(&mut self, pid: &str, name: &str) {
        if let Some(p) = self.get_mut(pid).filter(|_| !name.trim().is_empty()) {
            p.name = name.trim().chars().take(60).collect();
            self.changed.insert(pid.to_owned());
            self.save();
        }
    }

    pub fn delete(&mut self, pid: &str) {
        if self.lists.len() > 1 && self.get(pid).is_some() {
            self.lists.retain(|p| p.id != pid);
            if self.active == pid {
                self.active.clone_from(&self.lists[0].id);
            }
            self.save();
        }
    }

    pub fn select(&mut self, pid: &str) {
        if self.active != pid && self.get(pid).is_some() {
            self.active = pid.to_owned();
            self.save();
        }
    }

    pub(crate) fn find_row(&self, pid: &str, url: &str, row: &Value) -> Option<usize> {
        self.get(pid)?
            .tracks
            .iter()
            .position(|t| t["url"] == url && &t["row_id"] == row)
    }

    pub(crate) fn requested_row(&self, pid: &str, url: &str, row: Option<&Value>) -> Option<usize> {
        // Explicit null identifies the original, untagged occurrence. Only
        // older docks that omit the field can fall back to another copy.
        if let Some(row) = row {
            return self.find_row(pid, url, row);
        }
        self.find_row(pid, url, &Value::Null)
            .or_else(|| self.find(pid, url))
    }

    pub fn find(&self, pid: &str, url: &str) -> Option<usize> {
        let tracks = &self.get(pid)?.tracks;
        // Most playback requests use the exact saved URL. Avoid reparsing the
        // entire playlist on every panel and widget poll.
        tracks.iter().position(|t| t["url"] == url).or_else(|| {
            let key = url_key(url);
            tracks
                .iter()
                .position(|t| t["url"].as_str().is_some_and(|u| url_key(u) == key))
        })
    }

    pub fn add(&mut self, pid: &str, tracks: Vec<Value>) -> usize {
        let keys = track_keys(&tracks);
        self.add_with_keys(pid, tracks, &keys)
    }

    fn add_with_keys(&mut self, pid: &str, tracks: Vec<Value>, keys: &[String]) -> usize {
        let Some(p) = self.get_mut(pid) else { return 0 };
        let mut missing = p.missing_keys(keys);
        let added = missing.len();
        if added > 0 {
            // Delay copy-on-write until we know the import changes the list.
            let saved = Arc::make_mut(&mut p.tracks);
            if let Some(order) = &mut p.original_order {
                p.mix_pending = true;
                Arc::make_mut(order).extend(saved.len()..saved.len() + added);
            }
            saved.reserve(added);
            for (track, key) in tracks.into_iter().zip(keys) {
                if missing.remove(key.as_str()) {
                    saved.push(track);
                }
            }
            self.changed.insert(pid.to_owned());
            self.save();
        }
        added
    }

    pub fn update_tracks(&mut self, pid: &str, found: Vec<(usize, String, Value)>) {
        let Some(p) = self.get_mut(pid) else { return };
        let mut changed = false;
        for (index, url, mut meta) in found {
            let Some(i) = p.pending_index(index, &url) else {
                continue;
            };
            for k in ["title", "artist", "thumbnail", "duration"] {
                if meta[k] != p.tracks[i][k]
                    && (meta[k].as_str().is_some_and(|x| !x.is_empty())
                        || meta[k].as_f64().is_some_and(|x| x > 0.))
                {
                    let row = &mut Arc::make_mut(&mut p.tracks)[i];
                    row[k] = meta[k].take();
                    if k == "duration" {
                        check_mix_duration(row);
                        if p.original_order.is_some() {
                            p.mix_pending = true;
                        }
                    }
                    changed = true;
                }
            }
        }
        if changed {
            self.changed.insert(pid.to_owned());
            self.save_later();
        }
    }

    #[cfg(test)]
    pub fn remove(&mut self, pid: &str, url: &str) {
        if let Some(i) = self.find(pid, url) {
            self.remove_slot(pid, i);
        }
    }

    pub(crate) fn remove_row(&mut self, pid: &str, url: &str, row: &Value) {
        // Repeating a removal must never fall back to another occurrence.
        if let Some(i) = self.find_row(pid, url, row) {
            self.remove_slot(pid, i);
        }
    }

    fn remove_slot(&mut self, pid: &str, i: usize) {
        let p = self.get_mut(pid).unwrap();
        Arc::make_mut(&mut p.tracks).remove(i);
        if p.tracks.len() < 2 {
            p.original_order = None;
        } else if let Some(order) = &mut p.original_order {
            p.mix_pending = true;
            let order = Arc::make_mut(order);
            let removed = order.remove(i);
            for index in order {
                if *index > removed {
                    *index -= 1;
                }
            }
        }
        if i < p.pos {
            p.pos -= 1;
        }
        self.changed.insert(pid.to_owned());
        self.save();
    }

    pub fn move_track(&mut self, pid: &str, from: usize, to: usize, playing_key: &str) {
        let Some(p) = self.get_mut(pid) else { return };
        let n = p.tracks.len();
        if from == to || from >= n || to >= n {
            return;
        }
        let next = row_key(&p.tracks[p.pos % n]).to_owned();
        let tracks = Arc::make_mut(&mut p.tracks);
        let item = tracks.remove(from);
        tracks.insert(to, item);
        // Follow the playing track in the new order, otherwise preserve the previous next item.
        p.pos = p
            .playing_slot(playing_key)
            .map(|i| i + 1)
            .or_else(|| p.tracks.iter().position(|t| row_key(t) == next))
            .unwrap_or(0);
        self.changed.insert(pid.to_owned());
        self.save();
    }

    pub fn upcoming(&self) -> impl Iterator<Item = &Value> {
        self.peek().into_iter().flat_map(|(p, first)| {
            (0..p.tracks.len().min(4))
                .map(move |offset| &p.tracks[(first + offset) % p.tracks.len()])
        })
    }

    // The preview starts at the same slot after a drag. Only adjacent
    // tracks in the visible window move, even across the end of the list.
    pub fn move_upcoming(&mut self, pid: &str, mut from: usize, to: usize) {
        let Some(p) = self.get_mut(pid) else { return };
        let n = p.tracks.len();
        if from == to || from.max(to) >= n.min(4) {
            return;
        }
        let first = p.pos % n;
        let tracks = Arc::make_mut(&mut p.tracks);
        while from != to {
            let next = if from < to { from + 1 } else { from - 1 };
            tracks.swap((first + from) % n, (first + next) % n);
            from = next;
        }
        self.changed.insert(pid.to_owned());
        self.save();
    }

    pub(crate) fn shuffle(&mut self, pid: &str, previous: Option<&Value>) {
        if let Some(p) = self.get_mut(pid) {
            shuffle::apply(Arc::make_mut(&mut p.tracks), previous, &mut rand::rng());
            p.pos = 0;
            self.changed.insert(pid.to_owned());
            self.save();
        }
    }

    pub fn peek(&self) -> Option<(&Playlist, usize)> {
        let p = self.get(&self.active)?;
        Some((p, p.pos.checked_rem(p.tracks.len())?))
    }

    pub fn set_pos(&mut self, pid: &str, pos: usize) {
        if let Some(p) = self.get_mut(pid).filter(|p| p.pos != pos) {
            p.pos = pos;
            self.save_later();
        }
    }

    pub fn like_target(&self) -> Option<&Playlist> {
        self.lists
            .iter()
            .filter(|p| p.source.is_empty())
            .min_by_key(|p| (p.id != self.active, p.id != self.liked))
    }

    fn like_slot(&self, p: &Playlist, track: &Value, origin: Option<&str>) -> Option<usize> {
        if origin == Some(&p.id) {
            p.playing_slot(row_key(track))
        } else {
            self.find(&p.id, track["url"].as_str()?)
        }
    }

    pub fn liked(&self, track: &Value, origin: Option<&str>) -> bool {
        self.like_target()
            .and_then(|p| self.like_slot(p, track, origin))
            .is_some()
    }

    pub fn keep(&mut self, track: &Value, name: &str, origin: Option<&str>) -> Value {
        let Some(url) = track["url"].as_str().filter(|u| !u.is_empty()) else {
            return json!({});
        };
        let pid = if let Some(p) = self.like_target() {
            let pid = p.id.clone();
            if let Some(i) = self.like_slot(p, track, origin) {
                let result = json!({"removed": p.name});
                self.remove_slot(&pid, i);
                return result;
            }
            if origin == Some(&pid) {
                // Toggle this occurrence even when the playlist still contains
                // the same recording. Restoring it keeps its own ID and cues.
                let result = json!({"added": p.name});
                let p = self.get_mut(&pid).unwrap();
                // Restoring the playing last row must still wrap to the
                // first song. A late new import at this cursor is different.
                let at_end = p.pos == p.tracks.len();
                p.insert_import(p.tracks.len(), track.clone());
                if at_end {
                    p.pos = p.tracks.len();
                }
                self.liked.clone_from(&pid);
                self.changed.insert(pid);
                self.save();
                return result;
            }
            pid
        } else if name.trim().is_empty() {
            return json!({"need_playlist":true});
        } else {
            self.create(name, false, "")
        };
        self.liked.clone_from(&pid);
        let mut item = json!({"url":url,"duration":track["duration"].as_f64().unwrap_or_default()});
        for k in ["title", "artist", "thumbnail"] {
            item[k] = json!(track[k].as_str().unwrap_or_default());
        }
        self.add(&pid, vec![item]);
        json!({"added":self.get(&pid).unwrap().name})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn normalize_youtube_and_check_whole_words_in_russian() {
        for u in [
            "https://youtu.be/dQw4w9WgXcQ?t=5",
            "https://music.youtube.com/watch?v=dQw4w9WgXcQ&list=MIX",
            "youtube.com/watch?feature=b&v=dQw4w9WgXcQ",
            "https://www.youtube.com/shorts/dQw4w9WgXcQ",
        ] {
            assert_eq!(url_key(u), "yt:dQw4w9WgXcQ");
        }
        assert_eq!(
            url_key("https://rutube.ru/video/abc/"),
            url_key("rutube.ru/video/abc")
        );
        let s = json!({"blacklist":["мат*","ёж","https://youtu.be/dQw4w9WgXcQ"]});
        assert!(banned(&s, &json!({"title":"Про МАТЕРИАЛЬНОЕ"})).is_some());
        assert!(banned(&s, &json!({"artist":"Еж и молния"})).is_some());
        assert!(banned(&s, &json!({"artist":"ежи"})).is_none());
        assert!(
            banned(
                &s,
                &json!({"url":"https://youtube.com/watch?v=dQw4w9WgXcQ"})
            )
            .is_some()
        );
    }

    #[test]
    fn blacklist_keeps_artist_slashes_and_recognizes_short_links() {
        let short = "youtu.be/dQw4w9WgXcQ";
        let long = "https://youtube.com/watch?v=dQw4w9WgXcQ";
        let mut s = json!({"blacklist":["AC/DC", short]});
        assert!(banned(&s, &json!({"artist":"ac/dc"})).is_some());
        assert!(banned(&s, &json!({"artist":"AC"})).is_none());
        assert!(banned(&s, &json!({"url":long})).is_some());
        assert!(!set_blacklist_title(&mut s, "AC/DC", Some("Title")));
        assert!(add_blacklist_entry(&mut s, long, Some("Title")));
        assert_eq!(s["blacklist"], json!(["AC/DC", short]));
        assert_eq!(s["blacklist_titles"][short], "Title");
        assert!(!add_blacklist_entry(&mut s, long, Some("Title")));
    }

    #[test]
    fn blacklist_edits_reuse_patterns_and_keep_the_new_match_order() {
        let song = json!({"title":"Весна и ёжик", "url":"https://example.test/song"});
        let old = Blacklist::compile(&json!(["Весна", "ёж*"]), None);
        let new = Blacklist::compile(&json!(["ЕЖ*", "зима", "весна"]), Some(&old));
        assert!(Arc::ptr_eq(&old.words[0], &new.words[2]));
        assert!(Arc::ptr_eq(&old.words[1], &new.words[0]));
        assert_eq!(old.reason(&song).unwrap(), "«весна» в чёрном списке");
        assert_eq!(new.reason(&song).unwrap(), "«ежик» в чёрном списке");

        let mut settings = json!({"blacklist":["https://example.test/song"]});
        let snapshot = Blacklist::new(&settings);
        settings["blacklist"] = json!(["лето"]);
        assert!(banned(&settings, &song).is_none());
        assert!(snapshot.reason(&song).is_some());
        settings["blacklist"] = json!(["весна"]);
        assert!(banned(&settings, &song).is_some());
        settings["blacklist"] = json!([]);
        assert!(banned(&settings, &song).is_none());
    }

    #[test]
    fn query_and_port_identify_tracks_but_known_site_referrals_do_not() {
        let a = "https://rutube.ru:8080/music?track=101&album=A%26B";
        let referral = "rutube.ru:8080/music/?utm_source=app&album=A%26B&ref=x&track=101&fbclid=z";
        let b = "https://rutube.ru:8080/music?track=202&album=A%26B";
        let another_port = "https://rutube.ru:8000/music?track=101&album=A%26B";
        let another_host = "https://other.test:8080/music?track=101&album=A%26B";
        assert_eq!(url_key(a), url_key(referral));
        assert_ne!(
            url_key("x/music?part=1&part=2"),
            url_key("x/music?part=2&part=1")
        );
        assert_ne!(url_key("x/music?track=a%26b"), url_key("x/music?track=a&b"));
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let tracks = [a, referral, b, another_port, another_host]
            .into_iter()
            .map(|url| json!({"url":url}))
            .collect();
        assert_eq!(lib.add(&pid, tracks), 4);
        assert_eq!(lib.find(&pid, referral), Some(0));
        assert_eq!(lib.find(&pid, b), Some(1));
        let bl = Blacklist::new(&json!({"blacklist":[a]}));
        assert!(bl.reason(&json!({"url":referral})).is_some());
        for url in [b, another_port, another_host] {
            assert!(bl.reason(&json!({"url":url})).is_none());
        }
    }

    #[test]
    fn unrelated_urls_do_not_share_a_cache_key_or_library_row() {
        let urls = [
            "http://example.test/song",
            "https://example.test/song",
            "https://example.test/song/",
            "https://example.test/song#track",
            "https://example.test/song?ref=x",
            "https://example.test/song?b=1&a=2",
            "https://example.test/song?a=2&b=1",
            "https://example.test/song?a=2&b=%31",
            "https://www.example.test/song",
            "https://arbitrary.youtube.com/watch?v=dQw4w9WgXcQ",
            "https://youtu.be/dQw4w9WgXcQ",
        ];
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let rows = urls.map(|url| json!({"url":url})).to_vec();
        assert_eq!(lib.add(&pid, rows), urls.len());
        for (i, url) in urls.into_iter().enumerate() {
            assert_eq!(lib.find(&pid, url), Some(i));
        }
    }

    #[cfg(windows)]
    #[test]
    fn locked_settings_do_not_create_a_writable_default_session() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        let saved = json!({"client_id":"test","rewards":["one"],"blacklist":["word"]});
        write_json(&path, &saved).unwrap();
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        assert!(crate::App::try_new(dir.path()).is_err());
        drop(lock);
        assert_eq!(read_json(&path, Value::Null), saved);
        assert_eq!(
            crate::App::try_new(dir.path()).unwrap().0.inner.lock().s["client_id"],
            "test"
        );
    }

    #[test]
    fn reading_the_port_does_not_create_or_replace_settings() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        let (defaults, missing) = read_settings(dir.path()).unwrap();
        assert!(missing);
        assert!(!path.exists());
        let other = json!({"port": 8736, "client_id": "test"});
        write_json(&path, &other).unwrap();
        assert!(ensure_settings(dir.path(), &defaults).is_err());
        assert_eq!(read_json(&path, Value::Null), other);
        let (saved, missing) = read_settings(dir.path()).unwrap();
        assert!(!missing);
        assert_eq!(saved["port"], 8736);
    }

    #[test]
    fn invalid_settings_remain_intact_until_repaired() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        fs::write(&path, b"{").unwrap();
        assert!(crate::App::try_new(dir.path()).is_err());
        assert_eq!(fs::read(path).unwrap(), b"{");
    }

    #[tokio::test]
    async fn position_save_coalesces_seeks_and_cannot_overwrite_a_newer_edit() {
        let dir = tempdir().unwrap();
        let (app, _) = crate::App::new(dir.path());
        let pid = app.inner.lock().lib.active.clone();
        let saved = || Library::load(dir.path()).lists[0].pos;
        let stale = {
            let mut engine = app.inner.lock();
            let lib = &mut engine.lib;
            lib.add(
                &pid,
                (0..5)
                    .map(|i| json!({"url":format!("https://test/{i}")}))
                    .collect(),
            );
            lib.set_pos(&pid, 1);
            lib.set_pos(&pid, 2);
            assert_eq!(saved(), 0);
            lib.clone()
        };
        Library::flush_pending(&app.inner).await;
        assert_eq!(saved(), 2);
        let temp = playlists::prepare(&stale, stale.path.as_ref().unwrap());
        let mut engine = app.inner.lock();
        let lib = &mut engine.lib;
        lib.rename(&pid, "Other");
        lib.set_pos(&pid, 3);
        lib.commit_pending(stale.rev, temp);
        assert_eq!(Library::load(dir.path()).lists[0].name, "Other");
        assert_eq!(saved(), 2);
        lib.flush_on_exit().unwrap();
        assert_eq!(saved(), 3);
    }

    #[test]
    fn switching_languages_preserves_the_saved_donation_command() {
        let dir = tempdir().unwrap();
        crate::i18n::activate(&json!({"language":"en"}));
        let first = settings(dir.path());
        assert_eq!(first["donation_rules"]["command"], "!song");
        crate::i18n::activate(&json!({"language":"ru"}));
        assert_eq!(settings(dir.path())["donation_rules"]["command"], "!song");
    }

    #[test]
    fn old_or_invalid_language_defaults_to_auto_without_overwriting_other_settings() {
        let dir = tempdir().unwrap();
        for entry in [
            json!({"port":9182}),
            json!({"port":9182,"language":"xx"}),
            json!({"port":9182,"language":5}),
        ] {
            write_json(&dir.path().join("player.json"), &entry).unwrap();
            let loaded = settings(dir.path());
            assert_eq!(loaded["port"], 9182);
            assert_eq!(loaded["language"], "auto");
        }
    }

    #[test]
    fn immediate_requests_default_to_on_but_preserve_a_saved_opt_out() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        assert_eq!(settings(dir.path())["orders_first"], true);
        write_json(&path, &json!({"volume_self":0.2})).unwrap();
        assert_eq!(settings(dir.path())["orders_first"], true);
        write_json(&path, &json!({"orders_first":false})).unwrap();
        assert_eq!(settings(dir.path())["orders_first"], false);
    }

    #[test]
    fn every_player_preference_survives_a_restart() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        let defaults = settings(dir.path());
        let mut changed = json!({
            "port": 80, "language":"en", "client_id":"test-app",
            "music_min_views":2_000_000_000,"music_min_likes":1,"music_max_minutes":0,
            "music_proxy":"http://127.0.0.1:1234","music_sites":[],
            "device_self":"Monitor","device_stream":"Stream","volume_self":0.0,"volume_stream":1.0,
            "switch_fade_ms":0,"switch_fade_manual":false,
            "crossfade_gapless":false,"crossfade_seconds":12,"crossfade_curve":"linear",
            "crossfade_bass":false,"crossfade_beat":false
        });
        let more = json!({
            "ducking":true,"ducking_device":"Test mic","ducking_threshold":-60,
            "ducking_reduction":30,"ducking_monitor":true,"ducking_hold_ms":4000,"ducking_release_ms":100,
            "widget_mode":"clip","widget_theme":"deck","widget_expand":0,"normalize":false,
            "orders_first":false,"obs_bridge":true,"obs_canvas":true,"obs_port":65535,
            "cover_transition":false,"music_glow":true,"prefetch_count":3,
            "blacklist":["https://youtu.be/123456789ab"],"blacklist_titles":{"https://youtu.be/123456789ab":"Song"},
            "rewards":["one","two"]
        });
        changed
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        changed["switch_fade_manual_ms"] = json!(3000);
        changed["donation_rules"] = json!({"enabled":true,"priority":false,"donatex_tests":true,
            "mode":"command","command":"!request","ranges":[{"currency":"EUR","min":"2","max":"5.25"}]});
        for (key, value) in defaults.as_object().unwrap() {
            assert!(
                changed.get(key).is_some(),
                "Add a round-trip case for {key}"
            );
            assert_ne!(changed[key], *value, "{key}");
        }
        changed["interaction"] = json!({"enabled":false,"commands":[], "roulette":{
            "points":false,"donations":false,"trigger":"!pick","avoid":5,"reward":"","playlist":""}});
        changed["request_bans"] = json!([{"key":"1","name":"viewer","source":"*","until":0}]);
        write_json(&path, &changed).unwrap();
        assert_eq!(settings(dir.path()), changed);
    }

    #[test]
    fn settings_repair_invalid_fields_without_losing_valid_or_unknown_ones() {
        let dir = tempdir().unwrap();
        let defaults = settings(dir.path());
        let path = dir.path().join("player.json");
        write_json(
            &path,
            &json!({
                "client_id":"test", "volume_self":0.2,"volume_stream":8, "port":70000,
                "music_sites":null, "blacklist":null, "rewards":["one", 4, "two"],
                "orders_first":1, "normalize":false, "device_stream":{}, "music_proxy":[],
                "widget_expand":-1, "music_max_minutes":"12", "other":{"key":2}
            }),
        )
        .unwrap();
        let s = settings(dir.path());
        for key in [
            "volume_stream",
            "port",
            "music_sites",
            "blacklist",
            "orders_first",
            "device_stream",
            "music_proxy",
            "widget_expand",
            "music_max_minutes",
        ] {
            assert_eq!(s[key], defaults[key], "{key}");
        }
        assert_eq!(s["client_id"], "test");
        assert_eq!(s["volume_self"], 0.2);
        assert_eq!(s["normalize"], false);
        assert_eq!(s["rewards"], json!(["one", "two"]));
        assert_eq!(s["other"]["key"], 2);
        write_json(&path, &json!({"blacklist":["ok",null,1], "music_sites":[]})).unwrap();
        let s = settings(dir.path());
        assert_eq!(s["blacklist"], json!(["ok"]));
        assert_eq!(s["music_sites"], json!([]));
    }

    #[test]
    fn only_selected_music_services_survive_legacy_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("player.json");
        assert_eq!(settings(dir.path())["music_sites"], json!(MUSIC_SITES));
        for (old, expected) in [
            (
                json!([
                    "youtu.be",
                    "rutube.ru",
                    "vk.com",
                    "youtube.com",
                    "soundcloud.com"
                ]),
                json!(MUSIC_SITES),
            ),
            (
                json!([" WWW.YouTube.com ", "evil.youtube.com.fake"]),
                json!(["youtube.com", "youtu.be"]),
            ),
            (
                json!(["on.soundcloud.com", null, "vkvideo.ru"]),
                json!(["soundcloud.com"]),
            ),
            (
                json!(["127.0.0.1", "example.com", "youtube.com.evil"]),
                json!([]),
            ),
        ] {
            write_json(&path, &json!({"music_sites":old})).unwrap();
            assert_eq!(settings(dir.path())["music_sites"], expected);
        }
    }

    #[test]
    fn retired_widgets_migrate_without_changing_the_playback_mode() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        write_json(&path, &json!({"widget_theme":"spectrum"})).unwrap();
        assert_eq!(settings(dir.path())["widget_theme"], "ticket");
        assert!(!widget_theme(&json!("spectrum")));
        write_json(&path, &json!({"widget_theme":"vinyl","widget_mode":"mini"})).unwrap();
        let upgraded = settings(dir.path());
        assert_eq!(upgraded["widget_theme"], "panorama");
        assert_eq!(upgraded["widget_mode"], "mini");
        assert!(!widget_theme(&json!("vinyl")));
        write_json(
            &path,
            &json!({"widget_theme":"poster","widget_mode":"clip"}),
        )
        .unwrap();
        let upgraded = settings(dir.path());
        assert_eq!(upgraded["widget_theme"], "deck");
        assert_eq!(upgraded["widget_mode"], "clip");
        assert!(!widget_theme(&json!("poster")));
        for name in [
            "panorama",
            "mist",
            "xp",
            "deck",
            "snapshot",
            "turntable",
            "garden",
            "jelly",
            "cat",
            "pulse",
            "pulse_mist",
            "pulse_glass",
            "thorns",
            "thorns_ink",
            "shards",
            "zine",
        ] {
            assert!(widget_theme(&json!(name)));
            write_json(&path, &json!({"widget_theme":name})).unwrap();
            assert_eq!(settings(dir.path())["widget_theme"], name);
        }
    }

    #[test]
    fn settings_preserve_existing_fields_and_upgrade_title_mode() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("player.json");
        assert_eq!(settings(dir.path())["widget_mode"], "cover");
        assert_eq!(settings(dir.path())["widget_theme"], "island");
        assert!(path.exists());
        write_json(
            &path,
            &json!({"client_id":"  app  ","widget_mode":"title","custom":17,"widget_theme":"bad"}),
        )
        .unwrap();
        let s = settings(dir.path());
        assert_eq!(s["client_id"], "app");
        assert_eq!(s["custom"], 17);
        assert_eq!(s["widget_mode"], "cover");
        assert_eq!(s["widget_theme"], "island");
        assert_eq!(s["music_max_minutes"], 10);
        let long = format!("  {}  ", "ф".repeat(120));
        assert_eq!(normalize_client_id(&long), "ф".repeat(100));
    }

    #[test]
    fn invalid_playlist_is_backed_up_before_initializing_defaults() {
        let dir = tempdir().unwrap();
        let broken = br#"{"lists":[{"id":"42","tracks": ["#;
        fs::write(dir.path().join("playlists.json"), broken).unwrap();
        let lib = Library::load(dir.path());
        assert!(lib.peek().is_none());
        let backup = fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .find(|path| path.extension().is_some_and(|ext| ext == "bak"))
            .unwrap();
        assert_eq!(fs::read(backup).unwrap(), broken);
    }

    #[test]
    fn library_tracks_the_next_item_through_edits_and_restarts() {
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let mut tracks: Vec<_> = (0..5)
            .map(|i| json!({"url":format!("https://x/{i}")}))
            .collect();
        tracks.push(json!({"url":"https://x/1"}));
        assert_eq!(lib.add(&pid, tracks), 5);
        lib.set_pos(&pid, 2);
        lib.move_track(&pid, 4, 2, "https://x/1");
        assert_eq!(lib.peek().unwrap().1, 2);
        lib.move_track(&pid, 0, 4, "");
        lib.remove(&pid, "https://x/1");
        let mut lib = Library::load(dir.path());
        let (p, i) = lib.peek().unwrap();
        assert_eq!(p.tracks[i]["url"], "https://x/4");
        assert_eq!(p.tracks.len(), 4);
        lib.set_pos(&pid, 4);
        assert_eq!(lib.peek().unwrap().1, 0);
        lib.delete(&pid);
        assert_eq!(lib.lists.len(), 1);
    }

    #[test]
    fn late_metadata_follows_exact_urls_and_skips_deleted_or_complete_tracks() {
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let urls = ["https://x/removed", "https://x/moved", "https://x/known"];
        lib.add(&pid, urls.iter().map(|url| json!({"url":url})).collect());
        lib.remove(&pid, urls[0]);
        lib.remove(&pid, urls[2]);
        lib.add(&pid, vec![json!({"url":urls[2],"duration":100})]);
        assert_eq!(lib.get(&pid).unwrap().pending_index(1, urls[1]), Some(0));
        let rows = urls
            .iter()
            .enumerate()
            .map(|(i, url)| (i, url.to_string(), json!({"duration":i+1})))
            .collect();
        lib.update_tracks(&pid, rows);
        lib.flush_on_exit().unwrap();
        let saved = Library::load(dir.path());
        let tracks = &saved.get(&pid).unwrap().tracks;
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[0]["url"], urls[1]);
        assert_eq!(tracks[0]["duration"], 2);
        assert_eq!(tracks[1]["duration"], 100);
    }

    #[test]
    fn duplicate_import_keeps_the_shared_snapshot_and_first_metadata() {
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let song = json!({"url":"https://youtu.be/dQw4w9WgXcQ","title":"First"});
        let alias = json!({"url":"https://youtube.com/watch?v=dQw4w9WgXcQ","title":"Second"});
        let other = json!({"url":"https://example.test/other"});
        assert_eq!(
            lib.add(&pid, vec![song.clone(), alias.clone(), other.clone()]),
            2
        );
        let shared = lib.get(&pid).unwrap().tracks.clone();
        let rev = lib.rev;
        assert_eq!(lib.add(&pid, vec![alias, json!({}), json!({"url":""})]), 0);
        assert!(Arc::ptr_eq(&shared, &lib.get(&pid).unwrap().tracks));
        assert_eq!(lib.rev, rev);
        assert_eq!(shared.as_slice(), [song, other]);
        let file = fs::read(dir.path().join("playlists.json")).unwrap();
        assert!(!String::from_utf8(file).unwrap().contains("https://"));
        assert_eq!(Library::load(dir.path()).get(&pid).unwrap().tracks, shared);
    }

    #[test]
    fn unchanged_metadata_neither_copies_the_tracks_nor_schedules_a_save() {
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let pid = lib.active.clone();
        let url = "https://x/song";
        lib.add(&pid, vec![json!({"url":url,"title":"Title","artist":"A"})]);
        let before = lib.clone();
        let meta = json!({"title":"Title","artist":"","duration":0});
        lib.update_tracks(&pid, vec![(0, url.into(), meta)]);
        assert_eq!(lib.rev, before.rev);
        assert!(!lib.dirty);
        assert!(Arc::ptr_eq(
            &before.get(&pid).unwrap().tracks,
            &lib.get(&pid).unwrap().tracks
        ));
    }

    #[test]
    fn collection_and_background_metadata_do_not_replace_personal_playlist() {
        let dir = tempdir().unwrap();
        let mut lib = Library::load(dir.path());
        let own = lib.active.clone();
        let t = json!({"url":"https://x/song","title":"song","artist":"A"});
        lib.add(&own, vec![t.clone()]);
        let (mix, added) = lib
            .collection(Some(&own), "Микс", "https://x/list", vec![t.clone()])
            .unwrap();
        assert_eq!(added, 1);
        assert_ne!(own, mix);
        assert_eq!(lib.active, own);
        lib.update_tracks(
            &mix,
            vec![(
                0,
                "https://x/song".to_string(),
                json!({"title":"Песня","artist":"","duration":4.}),
            )],
        );
        lib.select(&mix);
        let (p, i) = lib.peek().unwrap();
        assert_eq!(p.tracks[i]["title"], "Песня");
        assert_eq!(p.tracks[i]["artist"], "A");
        assert!(lib.liked(&t, Some(&mix)));
        lib.delete(&own);
        assert_eq!(lib.keep(&t, "", None)["need_playlist"], true);
        assert_eq!(lib.keep(&t, "Мой", None)["added"], "Мой");
        assert_eq!(lib.active, mix);
        assert_eq!(lib.keep(&t, "", None)["removed"], "Мой");
    }
}
