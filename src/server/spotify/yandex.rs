//! Yandex Music catalogue metadata only. Never follow URLs supplied by a playlist.
use super::api::{Playlist, Song};
use crate::{i18n::text, vault};
use reqwest::{Client, StatusCode, header};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    time::Duration,
};

#[cfg(test)]
mod tests;

const ROOT: &str = "https://api.music.yandex.net";
const LIMIT: usize = 16 * 1024 * 1024;
const ACCOUNT: &str = "yandex-music-account";

fn number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit())
}

fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with('.')
        && !s.contains("..")
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
}

fn id(v: &Value) -> Option<String> {
    v.as_u64()
        .map(|n| n.to_string())
        .or_else(|| v.as_str().filter(|s| number(s)).map(str::to_owned))
}

#[derive(Debug, PartialEq)]
pub(super) enum Source {
    Shared(String),
    User(String, String),
    Likes,
}

impl Source {
    pub fn parse(input: &str) -> Option<Self> {
        let url = url::Url::parse(input.trim()).ok()?;
        if url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !matches!(
                url.host_str()?,
                "music.yandex.ru"
                    | "music.yandex.com"
                    | "music.yandex.kz"
                    | "music.yandex.by"
                    | "music.yandex.uz"
                    | "music.yandex.com.tr"
            )
        {
            return None;
        }
        let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
        match parts.as_slice() {
            ["users", owner, "playlists", kind] if identifier(owner) && number(kind) => {
                Some(Self::User(owner.to_string(), kind.to_string()))
            }
            ["playlists", uuid] if identifier(uuid) => Some(Self::Shared(uuid.to_string())),
            ["collection", "tracks"] => Some(Self::Likes),
            _ => None,
        }
    }

    pub fn link(&self) -> String {
        let path = match self {
            Self::Shared(uuid) => format!("playlists/{uuid}"),
            Self::User(owner, kind) => format!("users/{owner}/playlists/{kind}"),
            Self::Likes => "collection/tracks".into(),
        };
        format!("https://music.yandex.ru/{path}")
    }
}

fn storage() -> String {
    text(
        "Не удалось открыть хранилище Windows для Яндекс Музыки.",
        "Could not access Windows Credential Manager for Yandex Music.",
    )
    .into()
}
fn failed(status: StatusCode) -> String {
    match status {
        StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => text("Яндекс Музыка недоступна в вашем регионе.", "Yandex Music is unavailable in your region."),
        StatusCode::UNAUTHORIZED => text("Подключите Яндекс Музыку заново. Нужен действующий токен.", "Reconnect Yandex Music with a valid token."),
        StatusCode::NOT_FOUND | StatusCode::FORBIDDEN => text("Плейлист Яндекс Музыки недоступен. Проверьте ссылку или подключите аккаунт с доступом.", "Yandex Music playlist unavailable. Check the link or connect an account with access."),
        StatusCode::TOO_MANY_REQUESTS => text("Лимит Яндекс Музыки. Повторите позже.", "Yandex Music rate limit reached. Try again later."),
        _ => text("Нет ответа от Яндекс Музыки. Проверьте соединение.", "Yandex Music did not respond. Check your connection."),
    }.into()
}
fn invalid() -> String {
    text(
        "Яндекс Музыка вернула неполный ответ. Попробуйте ещё раз.",
        "Incomplete response from Yandex Music. Try again.",
    )
    .into()
}

pub(super) fn saved(dir: &Path) -> bool {
    vault::read(&dir.join(ACCOUNT))
        .ok()
        .flatten()
        .is_some_and(|v| v["token"].is_string() && id(&v["uid"]).is_some())
}

#[derive(Clone)]
pub(super) struct Api {
    client: Client,
    root: String,
    uid: Option<String>,
}

impl Api {
    fn new(token: Option<&str>, uid: Option<String>) -> Result<Self, String> {
        let mut headers = header::HeaderMap::new();
        if let Some(token) = token {
            if !(16..=2048).contains(&token.len())
                || !token
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_.~+=".contains(&c))
            {
                return Err(text(
                    "Вставьте только токен Яндекс Музыки.",
                    "Paste only the Yandex Music token.",
                )
                .into());
            }
            let mut auth =
                header::HeaderValue::from_str(&format!("OAuth {token}")).map_err(|_| invalid())?;
            auth.set_sensitive(true);
            headers.insert(header::AUTHORIZATION, auth);
        }
        let client = Client::builder()
            .default_headers(headers)
            .timeout(Duration::from_secs(20))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| failed(StatusCode::BAD_GATEWAY))?;
        Ok(Self {
            client,
            root: ROOT.into(),
            uid,
        })
    }

    pub fn load(dir: &Path) -> Result<Self, String> {
        let Some(value) = vault::read(&dir.join(ACCOUNT)).map_err(|_| storage())? else {
            return Self::new(None, None);
        };
        let token = value["token"].as_str().ok_or_else(storage)?;
        Self::new(Some(token), Some(id(&value["uid"]).ok_or_else(storage)?))
    }

    pub fn connected(&self) -> bool {
        self.uid.is_some()
    }

    pub(super) fn library_owner(&self) -> Result<[u8; 32], String> {
        let uid = self.uid.as_ref().ok_or_else(|| {
            text(
                "Подключите Яндекс Музыку для импорта «Мне нравится».",
                "Connect Yandex Music to import Liked Songs.",
            )
            .to_owned()
        })?;
        let hash = ring::digest::digest(&ring::digest::SHA256, uid.as_bytes());
        Ok(hash.as_ref().try_into().unwrap())
    }

    pub async fn login(dir: &Path, token: &str) -> Result<(), String> {
        let api = Self::new(Some(token), None)?;
        api.save(dir, token).await
    }

    async fn save(&self, dir: &Path, token: &str) -> Result<(), String> {
        let result = self.get("account/status").await?;
        let uid = id(&result["account"]["uid"])
            .filter(|s| s != "0")
            .ok_or_else(|| failed(StatusCode::UNAUTHORIZED))?;
        vault::write(&dir.join(ACCOUNT), &json!({"uid":uid,"token":token})).map_err(|_| storage())
    }

    pub fn logout(dir: &Path) -> Result<(), String> {
        vault::delete(&dir.join(ACCOUNT)).map_err(|_| storage())
    }

    async fn get(&self, path: &str) -> Result<Value, String> {
        Self::send(self.client.get(format!("{}/{path}", self.root))).await
    }

    async fn send(req: reqwest::RequestBuilder) -> Result<Value, String> {
        let offline = |_| failed(StatusCode::BAD_GATEWAY);
        let mut response = req.send().await.map_err(offline)?;
        if !response.status().is_success() {
            return Err(failed(response.status()));
        }
        if response
            .content_length()
            .is_some_and(|size| size > LIMIT as u64)
        {
            return Err(invalid());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(offline)? {
            if bytes.len() + chunk.len() > LIMIT {
                return Err(invalid());
            }
            bytes.extend_from_slice(&chunk);
        }
        let mut body: Value = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
        if body["result"].is_null() {
            return Err(invalid());
        }
        Ok(body["result"].take())
    }

    async fn likes(&self, uid: &str) -> Result<Value, String> {
        let mut result = self.get(&format!("users/{uid}/likes/tracks")).await?;
        let library = result.get_mut("library").ok_or_else(invalid)?.take();
        if id(&library["uid"]).is_some_and(|owner| owner != uid) || !library["tracks"].is_array() {
            return Err(invalid());
        }
        Ok(library)
    }

    pub async fn library(&self) -> Result<Value, String> {
        let uid = self
            .uid
            .as_deref()
            .ok_or_else(|| failed(StatusCode::UNAUTHORIZED))?;
        let own = self.get(&format!("users/{uid}/playlists/list")).await?;
        let saved = self.get(&format!("users/{uid}/likes/playlists")).await;
        let saved = saved.as_ref().ok().and_then(Value::as_array);
        let mut seen = HashSet::new();
        let mut lists = Vec::new();
        let mut liked_count = None;
        for row in own
            .as_array()
            .ok_or_else(invalid)?
            .iter()
            .chain(saved.into_iter().flatten())
        {
            let item = row.get("playlist").unwrap_or(row);
            let Some(title) = label(&item["title"]) else {
                continue;
            };
            let Some(owner) = id(&item["owner"]["uid"]).or_else(|| id(&item["uid"])) else {
                continue;
            };
            let Some(kind) = id(&item["kind"]) else {
                continue;
            };
            let count = item["trackCount"].as_u64().or_else(|| {
                item["tracks"]
                    .as_array()
                    .filter(|v| !v.is_empty())
                    .map(|v| v.len() as u64)
            });
            if owner == uid && kind == "3" {
                liked_count = count;
                continue;
            }
            // Empty playlists cannot contribute any tracks to an import.
            if count == Some(0) || !seen.insert((owner.clone(), kind.clone())) {
                continue;
            }
            let url = Source::User(owner, kind).link();
            lists.push(json!({"url":url,"title":title,"count":count}));
        }
        // The special playlist may not appear in the ordinary list at all.
        // Count its short IDs without resolving the recordings.
        if let Ok(library) = self.likes(uid).await {
            liked_count = library["tracks"]
                .as_array()
                .map(|tracks| tracks.len() as u64);
        }
        Ok(json!({
            "service":"yandex","lists":lists,"liked_count":liked_count,
            "partial":saved.is_none() || liked_count.is_none(),
        }))
    }

    pub async fn read(&self, source: &Source) -> Result<Playlist, String> {
        let (data, likes) = match source {
            Source::Likes => {
                let uid = self
                    .uid
                    .as_deref()
                    .ok_or_else(|| failed(StatusCode::UNAUTHORIZED))?;
                (self.likes(uid).await?, true)
            }
            Source::Shared(uuid) => {
                let data = self.get(&format!("playlist/{uuid}")).await?;
                if let Some(other) = data["playlistUuid"].as_str()
                    && other != uuid
                {
                    return Err(invalid());
                }
                (data, false)
            }
            Source::User(owner, kind) => {
                let data = self.get(&format!("users/{owner}/playlists/{kind}")).await?;
                if id(&data["kind"]).as_ref() != Some(kind)
                    || (number(owner) && id(&data["owner"]["uid"]).is_some_and(|s| s != *owner))
                    || (!number(owner)
                        && data["owner"]["login"]
                            .as_str()
                            .is_some_and(|s| !s.eq_ignore_ascii_case(owner)))
                {
                    return Err(invalid());
                }
                (data, false)
            }
        };
        let title = if likes {
            text("Мне нравится", "Liked Songs")
        } else {
            label(&data["title"]).ok_or_else(invalid)?
        };
        let rows = data["tracks"].as_array().ok_or_else(invalid)?;
        let total = rows
            .len()
            .max(data["trackCount"].as_u64().unwrap_or_default() as usize);
        if rows.len() < total {
            return Err(invalid());
        }
        // Short playlist rows and likes carry IDs only. Batch lookups need not
        // preserve order, so join them back onto the original slots by ID.
        let mut order = Vec::new();
        let mut tracks = HashMap::new();
        for row in rows {
            let track = row.get("track").unwrap_or(row);
            let Some(key) = id(&row["id"]).or_else(|| id(&track["id"])) else {
                continue;
            };
            if let Some(song) = song(track)
                && song.id == key
            {
                tracks.insert(key.clone(), song);
            }
            order.push(key);
        }
        let mut seen = std::collections::HashSet::new();
        let pending: Vec<_> = order
            .iter()
            .filter(|k| !tracks.contains_key(*k) && seen.insert(*k))
            .cloned()
            .collect();
        for batch in pending.chunks(100) {
            let request = self
                .client
                .post(format!("{}/tracks", self.root))
                .form(&[("track-ids", batch.join(","))]);
            let found = Self::send(request).await?;
            for track in found.as_array().ok_or_else(invalid)? {
                if let Some(song) = song(track)
                    && batch.contains(&song.id)
                {
                    tracks.insert(song.id.clone(), song);
                }
            }
        }
        let songs: Vec<_> = order
            .into_iter()
            .filter_map(|k| tracks.get(&k).cloned())
            .collect();
        Ok(Playlist {
            title: title.into(),
            skipped: total - songs.len(),
            songs,
        })
    }
}

fn label(v: &Value) -> Option<&str> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
}

fn song(row: &Value) -> Option<Song> {
    let ms = row["durationMs"].as_u64()?;
    let artists: Vec<_> = row["artists"]
        .as_array()?
        .iter()
        .filter_map(|a| label(&a["name"]).map(str::to_owned))
        .collect();
    if ms == 0
        || artists.is_empty()
        || row["type"]
            .as_str()
            .is_some_and(|t| t != "music" && t != "track")
    {
        return None;
    }
    let mut title = label(&row["title"])?.to_owned();
    if let Some(version) = label(&row["version"]) {
        title.push_str(&format!(" ({version})"));
    }
    Some(Song {
        id: id(&row["id"])?,
        title,
        artists,
        seconds: ms as f64 / 1000.,
    })
}
