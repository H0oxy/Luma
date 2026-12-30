use super::*;
use std::future::ready;

fn synthetic(override_fields: Value) -> Value {
    let mut row = json!({
        "title":"Paper Sky", "track":"Paper Sky", "artist":"North Hill", "duration":180.0,
        "webpage_url":"https://soundcloud.com/test-catalog/paper-sky",
        "url":"https://example.invalid/fixture", "acodec":"mp3", "vcodec":"none",
        "uploader":"Test Records"
    });
    row.as_object_mut()
        .unwrap()
        .extend(override_fields.as_object().unwrap().clone());
    row.as_object_mut().unwrap().retain(|_, v| !v.is_null());
    row
}

#[test]
fn soundcloud_metadata_matrix() {
    let s = json!({"music_sites":["soundcloud.com"]});
    let song = Recording::catalog("North Hill", "Paper Sky", 180.).unwrap();
    let correct = [
        json!({}),
        json!({"title":"NORTH HILL  —  Paper Sky   [Official Audio]"}),
        json!({"title":"Paper   Sky (Lyrics)", "duration":189.0}),
        json!({"artist":null,"artists":["North Hill"]}),
        json!({"artist":null,"artists":[" North  Hill "],"channel":"Other Label","title":"North Hill – Paper Sky"}),
        json!({"artist":"North Hill","artists":["North Hill"]}),
        json!({"title":"Paper Sky [Официальное аудио]"}),
        json!({"title":"Paper Sky (Official Visualiser)"}),
        json!({"artist":null,"uploader":"North Hill","title":"North Hill - Paper Sky"}),
    ];
    let wrong = [
        json!({"title":"North Hill - Paper Sky (Remix)"}),
        json!({"track":"Paper Sky [Cover]"}),
        json!({"title":"Paper Sky (Live) [Official Audio]"}),
        json!({"track":"Paper Sky – sped-up"}),
        json!({"title":"Paper Sky (Slowed + Reverb)"}),
        json!({"track":"Paper Sky (Radio Edit)"}),
        json!({"title":"Paper Sky (Instrumental)"}),
        json!({"artist":"North","track":"Hill Paper Sky","title":"North Hill Paper Sky"}),
        json!({"artist":"Other Singer","uploader":"North Hill"}),
        json!({"artist":null,"artists":["Other Singer"],"uploader":"North Hill"}),
        json!({"artist":null,"artists":["North Hill","Second Singer"],"uploader":"North Hill"}),
        json!({"artist":"North Hill","artists":["Other Singer"]}),
        json!({"artist":null,"uploader":"North Hill"}),
        json!({"duration":189.1}),
        json!({"duration":0.0}),
        json!({"format_id":"http_preview"}),
        json!({"has_drm":true}),
        json!({"is_live":true}),
        json!({"availability":"private"}),
        json!({"webpage_url":"https://soundcloud.com/test-catalog/paper-sky?secret_token=unused"}),
        json!({"requested_formats":[{"format_note":"preview","url":"https://example.invalid/preview","acodec":"mp3"}]}),
    ];
    let accepts = |row: &Value| playable(&synthetic(row.clone()), &song, &s, false).is_ok();
    for row in &correct {
        assert!(accepts(row), "{row}");
    }
    for row in &wrong {
        assert!(!accepts(row), "{row}");
    }
}

#[test]
fn soundcloud_credits_stay_complete_and_do_not_erase_a_blocked_channel() {
    let s = json!({"music_sites":["soundcloud.com"]});
    let song = Recording::catalog("North Hill, River Light", "Paper Sky", 180.).unwrap();
    let flat = synthetic(json!({"artist":null,"artists":["North Hill","River Light"]}));
    assert_eq!(metadata(&flat)["artist"], "North Hill, River Light");
    let (track, _) = playable(&flat, &song, &s, false).unwrap();
    assert_eq!(track.meta["artist"], "North Hill, River Light");
    for blocked in ["River Light", "Test Records"] {
        let mut denied = s.clone();
        denied["blacklist"] = json!([blocked]);
        assert_eq!(
            playable(&flat, &song, &denied, false).err(),
            Some(Miss::Policy)
        );
    }
    let original =
        Recording::from_entry(&json!({"artist":"North Hill","title":"Paper Sky","duration":180.}));
    let shifted =
        synthetic(json!({"artist":"North","title":"Hill Paper Sky","track":"Hill Paper Sky"}));
    assert!(evidence(&original, &shifted).is_none());
    let byline = Recording::from_entry(
        &json!({"artist":"Test Records","title":"North  Hill  —   Paper Sky [Official Audio]","duration":180.}),
    );
    assert_eq!(byline.query, original.query);
    assert!(evidence(&byline, &shifted).is_none());
}

#[tokio::test]
async fn soundcloud_search_ranks_credits_refuses_ties_and_rechecks_full_metadata() {
    let s = json!({"music_sites":["soundcloud.com"]});
    let recording =
        Recording::from_entry(&json!({"artist":"North Hill","title":"Paper Sky","duration":180.}));
    let weak = synthetic(
        json!({"artist":null,"uploader":"North Hill","title":"North Hill - Paper Sky","webpage_url":"https://soundcloud.com/other/song"}),
    );
    let flat = synthetic(
        json!({"artist":null,"artists":["North Hill"],"url":"https://api.soundcloud.com/tracks/1"}),
    );
    let duplicate = synthetic(
        json!({"webpage_url":"https://soundcloud.com/test-catalog/paper-sky?utm_source=fixture"}),
    );
    let other = synthetic(json!({"webpage_url":"https://soundcloud.com/label/song"}));
    let full = synthetic(json!({}));
    for list in [
        json!([weak, flat, duplicate]),
        json!([duplicate, flat, weak]),
    ] {
        let mut calls = Vec::new();
        let found = select(&json!({"entries":list}), &recording, &s, false, |page| {
            calls.push(page);
            ready(Ok(full.clone()))
        })
        .await
        .unwrap();
        assert_eq!(calls, [string(&full, "webpage_url")]);
        assert_eq!(found.meta["artist"], "North Hill");
    }
    let mismatch = synthetic(json!({"title":"Paper Sky (Cover)"}));
    for (results, expected) in [
        (json!({}), Miss::Failed),
        (json!({"entries":[]}), Miss::Empty),
        (json!({"entries":[flat,other]}), Miss::Ambiguous),
        (json!({"entries":[other,flat]}), Miss::Ambiguous),
        (
            json!({"entries":[mismatch,mismatch,mismatch,mismatch,mismatch,flat]}),
            Miss::Mismatch,
        ),
    ] {
        let got = select(&results, &recording, &s, false, |_| async {
            panic!("unexpected lookup")
        })
        .await;
        assert_eq!(got.err(), Some(expected));
    }
    let list = json!({"entries":[flat]});
    for (row, expected) in [
        (mismatch, Miss::Mismatch),
        (other, Miss::Failed),
        (
            synthetic(json!({"format_id":"http_preview"})),
            Miss::Restricted,
        ),
        (synthetic(json!({"duration":211.})), Miss::Mismatch),
        (
            synthetic(json!({"availability":"private"})),
            Miss::Restricted,
        ),
    ] {
        let found = select(&list, &recording, &s, false, |_| ready(Ok(row.clone()))).await;
        assert_eq!(found.err(), Some(expected));
    }
    let mut calls = 0;
    let found = select(
        &json!({"entries":[weak,flat]}),
        &recording,
        &s,
        false,
        |_| {
            calls += 1;
            ready(Ok(if calls == 1 {
                synthetic(json!({"format_note":"preview"}))
            } else {
                weak.clone()
            }))
        },
    )
    .await
    .unwrap();
    assert_eq!(calls, 2);
    assert_eq!(found.meta["url"], weak["webpage_url"]);
}

#[tokio::test]
async fn soundcloud_errors_are_distinct_and_hide_raw_details() {
    let wanted = Recording::catalog("North Hill", "Paper Sky", 180.).unwrap();
    let rows = json!({"entries":[synthetic(json!({}))]});
    let s = json!({"music_sites":["soundcloud.com"]});
    let mut messages = std::collections::HashSet::new();
    for (message, expected) in [
        ("HTTP Error 403", Miss::Restricted),
        ("Connection reset", Miss::Offline),
        ("broken JSON", Miss::Failed),
    ] {
        let result = select(&rows, &wanted, &s, false, |_| async {
            bail!("{message}: C:/private/file?token=redacted")
        })
        .await;
        assert_eq!(result.err(), Some(expected));
        assert!(!expected.message().contains("private") && !expected.message().contains("token"));
        assert!(messages.insert(expected.message()));
    }
    for kind in [
        Miss::Empty,
        Miss::Mismatch,
        Miss::Ambiguous,
        Miss::Policy,
        Miss::Timeout,
    ] {
        assert!(messages.insert(kind.message()));
    }
}
