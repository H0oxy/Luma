use super::*;
use std::time::Instant;

pub(super) struct Prepared {
    id: String,
    created: Instant,
    route: Value,
    output: music::Export,
    track: music::Track,
}

fn normalize(input: &str) -> String {
    input
        .to_lowercase()
        .replace(['—', '–'], "-")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn matches_title(query: &str, song: &Value) -> bool {
    let title = normalize(text(&song["title"]));
    let artist = normalize(text(&song["artist"]));
    let wanted = normalize(query);
    !title.is_empty()
        && (wanted == title
            || (!artist.is_empty()
                && (wanted == format!("{artist} - {title}")
                    || wanted == format!("{artist} {title}"))))
}

fn unique(query: &str, hits: Vec<Value>, route: &Value) -> Result<Value> {
    let mut found = None;
    for song in hits {
        if !matches_title(query, &song) {
            continue;
        }
        let Some(page) = music::fallback::public_page(text(&song["url"])) else {
            continue;
        };
        if music::allow(&page, route).is_err() {
            continue;
        }
        if let Some((old, _)) = &found {
            ensure!(
                old == &page,
                i18n::text(
                    "Несколько совпадений. Укажите прямую ссылку.",
                    "Multiple matches. Enter a direct link.",
                )
            );
        } else {
            found = Some((page, song));
        }
    }
    let (page, mut song) = found.context(i18n::text(
        "Нет точного совпадения. Проверьте название или укажите ссылку.",
        "No exact match. Check the title or enter a link.",
    ))?;
    song["url"] = json!(page);
    Ok(song)
}

async fn find(query: &str, route: &Value, output: music::Export) -> Result<Value> {
    if let Some(page) = music::fallback::public_page(query) {
        music::allow(&page, route)?;
        return Ok(json!({"url":page}));
    }
    let first = query.split_whitespace().next().unwrap_or_default();
    ensure!(
        !first
            .split_once('/')
            .is_some_and(|(host, _)| host.contains('.'))
            && !query.contains("secret_token=")
            && !query.contains("://")
            && !query.starts_with("//")
            && !query.starts_with("www.")
            && !query.contains(['\\', '\0', '\n', '\r'])
            && !query.is_empty()
            && query.chars().count() <= 300,
        i18n::text(
            "Нужны название или публичная ссылка YouTube или SoundCloud",
            "Enter a title or a public YouTube or SoundCloud link"
        )
    );
    let mut hits = vec![];
    let mut enabled = false;
    for (site, prefix) in [
        ("https://youtube.com", "ytsearch5:"),
        ("https://soundcloud.com", "scsearch5:"),
    ] {
        if music::allow(site, route).is_err()
            || (prefix == "scsearch5:" && output != music::Export::Mp3)
        {
            continue;
        }
        enabled = true;
        let (_, songs, _, _) = music::listing(
            &format!("{prefix}{query}"),
            text(&route["music_proxy"]),
            false,
        )
        .await?;
        hits.extend(songs);
    }
    ensure!(
        enabled,
        i18n::text(
            "Включите источник в настройках музыки",
            "Enable a source in Music settings"
        )
    );
    unique(query, hits, route)
}

pub(super) async fn check(
    slot: &Slot,
    query: &str,
    route: Value,
    output: music::Export,
) -> Result<Value> {
    let song = match find(query, &route, output).await {
        Ok(song) => song,
        Err(err) if music::connection_lost(&err) => {
            return Ok(json!({"error":err.to_string(),"retryable":true,"suggestLink":true}));
        }
        Err(err) => return Ok(json!({"skipped":true,"reason":err.to_string()})),
    };
    let page = text(&song["url"]);
    let track = match music::download_track(page, text(&route["music_proxy"]), output).await {
        Ok(track) => track,
        Err(err) => {
            return Ok(
                json!({"url":page,"title":song["title"],"skipped":err.is::<music::Unavailable>(),
            "retryable":music::connection_lost(&err),"suggestLink":true,"reason":err.to_string()}),
            );
        }
    };
    // A flat search result can be stale. Never substitute a different version.
    if song["title"].is_string() && !matches_title(query, &track.meta) {
        return Ok(
            json!({"url":page,"title":track.meta["title"],"skipped":true,
            "reason":i18n::text("Название изменилось. Проверьте ссылку.", "Title changed. Check the link.")}),
        );
    }
    Ok(prepare(slot, route, output, page, track))
}

fn prepare(
    slot: &Slot,
    route: Value,
    output: music::Export,
    page: &str,
    track: music::Track,
) -> Value {
    let id = rand::random::<u128>().to_string();
    let reply = json!({"ticket":id,"url":page,"title":track.meta["title"],"artist":track.meta["artist"],
        "height":track.meta["height"]});
    *slot.ready.lock() = Some(Prepared {
        id,
        created: Instant::now(),
        route,
        output,
        track,
    });
    reply
}

pub(super) fn take(
    slot: &Slot,
    d: &Value,
    route: &Value,
    output: music::Export,
) -> Result<music::Track> {
    let mut ready = slot.ready.lock();
    ensure!(
        ready.as_ref().is_some_and(|p| d["ticket"] == p.id
            && p.output == output
            && &p.route == route
            && p.created.elapsed() < Duration::from_secs(60)),
        i18n::text("Проверка устарела. Повторите.", "Check expired. Retry.")
    );
    Ok(ready.take().unwrap().track)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_recordings_only_and_no_arbitrary_first_match() {
        let route = json!({"music_sites":["youtube.com","soundcloud.com"]});
        let song =
            json!({"title":"One, Two-Three","artist":"Group","url":"https://youtu.be/abcdefghijk"});
        let alias = json!({"url":"https://www.youtube.com/watch?v=abcdefghijk","title":"Group - One, Two-Three"});
        let other =
            json!({"url":"https://soundcloud.com/group/track","title":"Group - One, Two-Three"});
        let query = "group — One, Two-Three";
        assert_eq!(
            unique(query, vec![song.clone(), alias.clone()], &route).unwrap()["url"],
            alias["url"]
        );
        assert!(unique(query, vec![alias, other], &route).is_err());
        assert!(unique(query, vec![], &route).is_err());
        for title in [
            "One, Two-Three (Remix)",
            "One, Two-Three live",
            "One, Two-Three cover",
        ] {
            let mut version = song.clone();
            version["title"] = json!(title);
            assert!(unique(query, vec![version], &route).is_err());
        }
    }

    #[tokio::test]
    async fn save_ticket_is_one_use_and_bound_to_format_route_and_consent() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(crate::App::new(dir.path()).0);
        let instance = server.app.inner.lock().instance;
        let route = server.import_settings();
        let slot = &server.download;
        let track = music::Track {
            initial: None,
            checked: Instant::now(),
            meta: json!({"title":"Verified","height":720}),
            site: "localhost".into(),
            audio: music::Stream {
                url: "http://127.0.0.1/signed".into(),
                headers: String::new(),
            },
            secondary: None,
            video: None,
            proxy: String::new(),
        };
        let output = music::Export::Mp4(1080);
        let reply = prepare(
            slot,
            route.clone(),
            output,
            "https://youtu.be/abcdefghijk",
            track,
        );
        assert_eq!(reply["height"], 720);
        assert!(!reply.to_string().contains("signed"));
        let d = json!({"cmd":"download_save","job":"batch","format":"mp4","quality":1080,
            "instance":instance,"ticket":reply["ticket"]});
        assert_eq!(command(&server, &d).await.0["ok"], false);
        assert!(take(slot, &d, &route, music::Export::Mp3).is_err());
        assert!(take(slot, &d, &route, music::Export::Mp4(480)).is_err());
        assert!(take(slot, &d, &Value::Null, output).is_err());
        assert!(take(slot, &d, &route, output).is_ok());
        assert!(take(slot, &d, &route, output).is_err());
    }

    #[tokio::test]
    async fn batch_refuses_missing_consent_forged_tickets_paths_and_private_links() {
        let dir = tempfile::tempdir().unwrap();
        let server = Server::new(crate::App::new(dir.path()).0);
        let instance = server.app.inner.lock().instance;
        let mut d = json!({"cmd":"download_check","job":"batch","format":"mp3","instance":instance,
            "query":"https://soundcloud.com/artist/title/private"});
        assert_eq!(command(&server, &d).await.0["ok"], false);
        assert!(server.download.active.lock().is_none());
        d["permitted"] = json!(true);
        assert_eq!(command(&server, &d).await.0["skipped"], true);
        d["cmd"] = json!("download_save");
        d["ticket"] = json!("forged");
        assert_eq!(command(&server, &d).await.0["ok"], false);
        d["folder"] = json!("../../");
        assert_eq!(command(&server, &d).await.0["ok"], false);
        assert!(!dir.path().join("Downloads").exists());
    }
}
