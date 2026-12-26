use super::*;

pub(super) struct Prepared {
    id: String,
    page: String,
    created: Instant,
    route: Value,
    output: music::Export,
    track: music::Track,
}

fn normalize(input: &str) -> String {
    input
        .to_lowercase()
        .replace(['—', '–', '‑', '‐', '−', '‒'], "-")
        .split('-')
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect::<Vec<_>>()
        .join("-")
}

fn matches_title(query: &str, song: &Value) -> bool {
    let title = normalize(text(&song["title"]));
    let artist = normalize(text(&song["artist"]));
    let wanted = normalize(query);
    if title.is_empty() {
        return false;
    }
    // Extractors sometimes supply a short track tag that omits "live",
    // "cover" or a remix name from the actual upload title.
    let original = normalize(text(&song["original_title"]));
    if !original.is_empty()
        && original != title
        && original != format!("{artist}-{title}")
        && original != format!("{title}-{artist}")
        && original != format!("{artist} {title}")
    {
        return false;
    }
    if wanted == title {
        return true;
    }
    if artist.is_empty() {
        return false;
    }
    let bare = title
        .strip_prefix(&format!("{artist}-"))
        .or_else(|| title.strip_suffix(&format!("-{artist}")))
        .unwrap_or(&title);
    !bare.is_empty()
        && (wanted == format!("{artist}-{bare}")
            || wanted == format!("{bare}-{artist}")
            || wanted == format!("{artist} {bare}"))
}

fn matches(query: &str, hits: Vec<Value>, route: &Value) -> Result<Vec<String>> {
    let mut found = vec![];
    for song in hits {
        if !matches_title(query, &song) {
            continue;
        }
        if let Some(page) = music::fallback::public_page(text(&song["url"]))
            && music::allow(&page, route).is_ok()
            && !found.contains(&page)
        {
            found.push(page);
        }
    }
    ensure!(
        !found.is_empty(),
        i18n::text(
            "Нет точного совпадения. Проверьте название или укажите ссылку.",
            "No exact match. Check the title or enter a link.",
        )
    );
    Ok(found)
}

async fn find(query: &str, route: &Value, output: music::Export) -> Result<Vec<String>> {
    if let Some(page) = music::fallback::public_page(query) {
        music::allow(&page, route)?;
        return Ok(vec![page]);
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
    matches(query, hits, route)
}

// A platform video ID identifies an upload, not a recording. Require a
// common ISRC or the same verified publisher and measured duration.
fn preferred(items: &[&Value]) -> Option<usize> {
    let first = items.first()?;
    let artist = normalize(text(&first["artist"]));
    let title = normalize(text(&first["title"]));
    let isrc = text(&first["isrc"]);
    let publisher = text(&first["publisher"]);
    let duration = first["duration"].as_f64().unwrap_or_default();
    if items.len() < 2
        || artist.is_empty()
        || title.is_empty()
        || !items.iter().all(|m| {
            let same_code = !isrc.is_empty() && m["isrc"] == isrc;
            let same_publisher = isrc.is_empty()
                && text(&m["isrc"]).is_empty()
                && duration > 0.
                && !publisher.is_empty()
                && m["publisher"] == publisher
                && m["official"] == true;
            (same_code || same_publisher)
                && normalize(text(&m["artist"])) == artist
                && normalize(text(&m["title"])) == title
                && normalize(text(&m["original_title"]))
                    == normalize(text(&first["original_title"]))
                && m["duration"].as_f64().unwrap_or_default() == duration
        })
    {
        return None;
    }
    let rank = |m: &Value| {
        (
            m["official"] == true,
            m["view_count"].as_u64().unwrap_or_default(),
        )
    };
    let best = items.iter().map(|m| rank(m)).max()?;
    let mut winners = items.iter().enumerate().filter(|(_, m)| rank(m) == best);
    let index = winners.next()?.0;
    winners.next().is_none().then_some(index)
}

pub(super) async fn check(
    slot: &Slot,
    d: &Value,
    route: Value,
    output: music::Export,
) -> Result<Value> {
    let query = text(&d["query"]).trim();
    let direct = music::fallback::public_page(query);
    let pages = if let Some(selected) = d["selected"].as_str() {
        let page = music::fallback::public_page(selected).context("Invalid source")?;
        ensure!(
            direct.as_ref().is_none_or(|url| url == &page),
            "Source changed"
        );
        music::allow(&page, &route)?;
        vec![page]
    } else {
        match find(query, &route, output).await {
            Ok(pages) => pages,
            Err(err) => {
                let mut data = failure(err);
                data["skipped"] = json!(data["retryable"] != true && data["rateLimited"] != true);
                data["suggestLink"] = json!(data["restricted"] != true);
                return Ok(data);
            }
        }
    };
    let multiple = pages.len() > 1;
    let mut choices = vec![];
    let mut verified = vec![];
    for page in pages {
        let track = match music::download_track(&page, text(&route["music_proxy"]), output).await {
            Ok(track) => track,
            Err(err) if multiple && err.is::<music::Unavailable>() => continue,
            Err(err) => {
                let skipped = err.is::<music::Unavailable>();
                let mut data = failure(err);
                data["skipped"] = json!(skipped);
                data["suggestLink"] = json!(!skipped && data["restricted"] != true);
                return Ok(data);
            }
        };
        // Recheck the full recording even for a previously selected public link.
        if direct.is_none() && !matches_title(query, &track.meta) {
            continue;
        }
        if !multiple {
            return Ok(prepare(slot, text(&d["job"]), route, output, &page, track));
        }
        choices.push(json!({"url":page,"artist":track.meta["artist"],"title":track.meta["title"],
            "height":track.meta["height"],"views":track.meta["view_count"],"official":track.meta["official"]}));
        verified.push((page, track));
    }
    if let Some(index) = preferred(
        &verified
            .iter()
            .map(|(_, track)| &track.meta)
            .collect::<Vec<_>>(),
    ) {
        let (page, track) = verified.swap_remove(index);
        return Ok(prepare(slot, text(&d["job"]), route, output, &page, track));
    }
    let reason = if choices.is_empty() {
        i18n::text(
            "Нет подтверждённого совпадения. Проверьте ссылку.",
            "No verified match. Check the link.",
        )
    } else {
        i18n::text(
            "Выберите запись для скачивания",
            "Choose a recording to download",
        )
    };
    Ok(json!({"skipped":true,"choices":choices,"reason":reason}))
}

fn prepare(
    slot: &Slot,
    job: &str,
    route: Value,
    output: music::Export,
    page: &str,
    track: music::Track,
) -> Value {
    let id = rand::random::<u128>().to_string();
    let reply = json!({"ticket":id,"url":page,"title":track.meta["title"],"artist":track.meta["artist"],
        "height":track.meta["height"]});
    let mut ready = slot.ready.lock();
    ready.retain(|_, p| p.created.elapsed() < Duration::from_secs(60));
    if ready.len() >= 16
        && let Some(key) = ready
            .iter()
            .min_by_key(|(_, p)| p.created)
            .map(|(key, _)| key.clone())
    {
        ready.remove(&key);
    }
    ready.insert(
        job.to_owned(),
        Prepared {
            page: page.to_owned(),
            id,
            created: Instant::now(),
            route,
            output,
            track,
        },
    );
    reply
}

pub(super) fn take(
    slot: &Slot,
    d: &Value,
    route: &Value,
    output: music::Export,
) -> Result<(String, music::Track)> {
    let job = text(&d["job"]);
    let mut ready = slot.ready.lock();
    ensure!(
        ready.get(job).is_some_and(|p| d["ticket"] == p.id
            && p.output == output
            && &p.route == route
            && p.created.elapsed() < Duration::from_secs(60)),
        i18n::text("Проверка устарела. Повторите.", "Check expired. Retry.")
    );
    let p = ready.remove(job).unwrap();
    Ok((p.page, p.track))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popularity_only_breaks_ties_between_equivalent_recordings() {
        let a = json!({"artist":"North","title":"Echo","duration":180,"isrc":"ZZABC2600001","view_count":2});
        let mut b = a.clone();
        b["view_count"] = json!(1000);
        assert_eq!(preferred(&[&a, &b]), Some(1));
        assert_eq!(preferred(&[&b, &a]), Some(0));
        let mut official = a.clone();
        official["official"] = json!(true);
        assert_eq!(preferred(&[&b, &official]), Some(1));
        assert_eq!(preferred(&[&a, &a]), None);
        for (k, v) in [
            ("artist", json!("Somebody")),
            ("title", json!("Echo live")),
            ("duration", json!(181)),
            ("isrc", Value::Null),
            ("original_title", json!("Echo remix")),
        ] {
            let mut other = b.clone();
            other[k] = v;
            assert_eq!(preferred(&[&a, &other]), None);
        }
        b["isrc"] = Value::Null;
        official["isrc"] = Value::Null;
        assert_eq!(preferred(&[&b, &official]), None);
    }

    #[test]
    fn hyphenated_artist_and_unresolved_title_have_unambiguous_results() {
        let route = json!({"music_sites":["youtube.com"]});
        let song =
            json!({"artist":"North-East","title":"Echo","url":"https://youtu.be/abcdefghijk"});
        for query in ["North-East — Echo", "Echo - NORTH-EAST"] {
            assert_eq!(matches(query, vec![song.clone()], &route).unwrap().len(), 1);
        }
        let err = matches("Missing — North-East", vec![song], &route).unwrap_err();
        assert_eq!(
            err.to_string(),
            i18n::text(
                "Нет точного совпадения. Проверьте название или укажите ссылку.",
                "No exact match. Check the title or enter a link."
            )
        );
    }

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
            matches(query, vec![song.clone(), alias.clone()], &route).unwrap()[0],
            alias["url"]
        );
        assert_eq!(matches(query, vec![alias, other], &route).unwrap().len(), 2);
        assert!(matches(query, vec![], &route).is_err());
        for q in [
            "ONE,  Two‐Three– group",
            " One, Two-Three  — GROUP ",
            "group - One, Two-Three",
            "Group One, Two-Three",
        ] {
            assert!(matches_title(q, &song), "{q}");
        }
        assert!(!matches_title("One, Two-Three — Other", &song));
        assert!(!matches_title(
            "Echo — North",
            &json!({"artist":"North","title":"Echo","original_title":"North - Echo (cover)"})
        ));
        assert!(matches_title(
            "One, Two-Three — Group",
            &json!({"artist":"Group","title":"Group - One, Two-Three"})
        ));
        for title in [
            "One, Two-Three (Remix)",
            "One, Two-Three live",
            "One, Two-Three cover",
        ] {
            let mut version = song.clone();
            version["title"] = json!(title);
            assert!(!matches_title("One, Two-Three — Group", &version));
            assert!(matches(query, vec![version], &route).is_err());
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
            "batch",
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
        assert!(
            take(
                slot,
                &json!({"job":"other","ticket":reply["ticket"]}),
                &route,
                output
            )
            .is_err()
        );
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
        assert!(server.download.active.lock().is_empty());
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
