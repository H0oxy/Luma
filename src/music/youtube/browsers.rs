//! Windows browser identifiers and standard locations. Discovery reads directories only.
use super::{PathBuf, text, tool};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, Copy)]
enum Base {
    Local,
    Roaming,
}
use Base::{Local, Roaming};

struct Browser {
    id: &'static str,
    label: &'static str,
    backend: &'static str,
    base: Base,
    directory: &'static str,
}

const fn browser(
    id: &'static str,
    label: &'static str,
    backend: &'static str,
    base: Base,
    directory: &'static str,
) -> Browser {
    Browser {
        id,
        label,
        backend,
        base,
        directory,
    }
}

// Only yt-dlp's native Windows backends reach the helper. A compatible
// browser always uses its own location, never another browser's default.
#[rustfmt::skip]
const BROWSERS: &[Browser] = &[
    browser("chrome", "Google Chrome", "chrome", Local, "Google/Chrome/User Data"),
    browser("edge", "Microsoft Edge", "edge", Local, "Microsoft/Edge/User Data"),
    browser("firefox", "Firefox", "firefox", Roaming, "Mozilla/Firefox/Profiles"),
    browser("helium", "Helium", "chromium", Local, "imput/Helium/User Data/Default"),
    browser("yandex", "Яндекс Браузер", "chromium", Local, "Yandex/YandexBrowser/User Data/Default"),
    browser("brave", "Brave", "brave", Local, "BraveSoftware/Brave-Browser/User Data"),
    browser("chromium", "Chromium", "chromium", Local, "Chromium/User Data"),
    browser("opera", "Opera", "opera", Roaming, "Opera Software/Opera Stable"),
    browser("opera_gx", "Opera GX", "opera", Roaming, "Opera Software/Opera GX Stable"),
    browser("vivaldi", "Vivaldi", "vivaldi", Local, "Vivaldi/User Data"),
    browser("whale", "Naver Whale", "whale", Local, "Naver/Naver Whale/User Data"),
    browser("librewolf", "LibreWolf", "firefox", Roaming, "LibreWolf/Profiles"),
    browser("zen", "Zen Browser", "firefox", Roaming, "zen/Profiles"),
];

struct Roots {
    local: Option<PathBuf>,
    roaming: Option<PathBuf>,
}

fn installed() -> Roots {
    Roots {
        local: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        roaming: std::env::var_os("APPDATA").map(PathBuf::from),
    }
}

fn directory(path: &Path) -> bool {
    let Ok(data) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Exclude junctions and links from compatibility locations.
        if data.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    data.is_dir()
}

impl Browser {
    fn argument(&self, roots: &Roots) -> Option<String> {
        let mut path = match self.base {
            Local => roots.local.clone()?,
            Roaming => roots.roaming.clone()?,
        };
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return None;
        }
        #[cfg(windows)]
        if !matches!(path.components().next(), Some(std::path::Component::Prefix(p)) if matches!(p.kind(), std::path::Prefix::Disk(_)))
        {
            return None;
        }
        if !directory(&path) {
            return None;
        }
        for component in self.directory.split('/') {
            path.push(component);
            if !directory(&path) {
                return None;
            }
        }
        if self.backend == self.id {
            return Some(self.id.into());
        }
        if self.backend == "firefox" {
            // Derivatives have no native profile selector. Never guess which account to use.
            let mut profiles = std::fs::read_dir(&path)
                .ok()?
                .filter_map(|entry| match entry {
                    Ok(p) if p.file_type().is_ok_and(|t| t.is_file()) => None,
                    other => Some(other),
                });
            path = profiles.next()?.ok()?.path();
            if profiles.next().is_some() || !directory(&path) {
                return None;
            }
        }
        let profile = path.to_str()?;
        if profile.contains("::") || profile.contains(['\r', '\n', '%', '$']) {
            return None;
        }
        Some(format!("{}:{profile}", self.backend))
    }
}

fn choices(roots: &Roots) -> Vec<Value> {
    BROWSERS.iter().filter(|b| b.argument(roots).is_some()).map(|b| {
        json!({"id":b.id, "label":b.label, "compatible":b.backend != b.id, "chromium":b.backend!="firefox"})
    }).collect()
}

pub(crate) async fn sources() -> Result<Value, &'static str> {
    tokio::task::spawn_blocking(|| {
        let bundled = tool("yt-dlp").is_absolute();
        let list = if bundled {
            choices(&installed())
        } else {
            Vec::new()
        };
        json!({"browsers":list, "bundled":bundled})
    })
    .await
    .map_err(|_| text("Не удалось проверить браузеры", "Could not check browsers"))
}

fn lookup(name: &str) -> Option<&'static Browser> {
    BROWSERS.iter().find(|item| item.id == name)
}

pub(super) async fn select(name: &str) -> Result<String, &'static str> {
    let browser = lookup(name)
        .ok_or_else(|| text("Выберите браузер из списка", "Choose a listed browser"))?;
    tokio::task::spawn_blocking(move || browser.argument(&installed()))
        .await.ok().flatten().ok_or_else(||text(
            "Стандартный профиль недоступен. Обновите список или выберите файл сеанса YouTube.",
            "The standard profile is unavailable. Refresh the list or select a YouTube session file.",
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::create_dir_all;

    fn fixture() -> (tempfile::TempDir, Roots) {
        let home = tempfile::tempdir().unwrap();
        let dirs = Roots {
            local: Some(home.path().join("Local test Я")),
            roaming: Some(home.path().join("Roaming test Я")),
        };
        (home, dirs)
    }

    #[test]
    fn youtube_signin_lists_only_present_browser_ids_on_empty_synthetic_profiles() {
        let (_home, dirs) = fixture();
        assert!(choices(&dirs).is_empty());
        for b in BROWSERS {
            let base = match b.base {
                Local => dirs.local.as_ref(),
                Roaming => dirs.roaming.as_ref(),
            }
            .unwrap();
            let folder = base.join(b.directory);
            create_dir_all(&folder).unwrap();
            if b.id == "zen" || b.id == "librewolf" {
                create_dir_all(folder.join("test.default")).unwrap();
            }
        }
        let known = choices(&dirs);
        assert_eq!(known.len(), 13);
        assert!(known.iter().all(|v| v.as_object().unwrap().len() == 4));
        for id in [
            "edge", "chrome", "opera", "chromium", "whale", "brave", "firefox", "vivaldi",
        ] {
            assert_eq!(lookup(id).unwrap().argument(&dirs).unwrap(), id);
        }
        for (id, driver, expected) in [
            ("helium", "chromium", "imput/Helium/User Data/Default"),
            (
                "yandex",
                "chromium",
                "Yandex/YandexBrowser/User Data/Default",
            ),
            ("opera_gx", "opera", "Opera Software/Opera GX Stable"),
            ("zen", "firefox", "zen/Profiles/test.default"),
            ("librewolf", "firefox", "LibreWolf/Profiles/test.default"),
        ] {
            let arg = lookup(id).unwrap().argument(&dirs).unwrap();
            let (kind, profile) = arg.split_once(':').unwrap();
            assert_eq!(kind, driver);
            assert!(Path::new(profile).is_absolute());
            assert!(Path::new(profile).ends_with(expected));
            assert!(
                known
                    .iter()
                    .any(|entry| entry["id"] == id && entry["compatible"] == true)
            );
        }
        let output = json!(known).to_string();
        for secret in [
            "Profiles",
            "Local test",
            "Roaming test",
            "test.default",
            "User Data",
            "/",
            "\\",
        ] {
            assert!(!output.contains(secret));
        }
    }

    #[test]
    fn youtube_signin_never_guesses_an_alias_or_selects_an_ambiguous_derivative() {
        let (_home, roots) = fixture();
        let local = roots.local.as_ref().unwrap();
        create_dir_all(local.join("Chromium/User Data")).unwrap();
        assert!(lookup("helium").unwrap().argument(&roots).is_none());
        assert!(lookup("yandex").unwrap().argument(&roots).is_none());
        let zen = roots.roaming.as_ref().unwrap().join("zen/Profiles");
        create_dir_all(&zen).unwrap();
        let arg = || lookup("zen").unwrap().argument(&roots);
        assert!(arg().is_none());
        create_dir_all(zen.join("profile.default")).unwrap();
        assert!(arg().is_some());
        create_dir_all(zen.join("other.profile")).unwrap();
        assert!(arg().is_none());
        for key in [
            "safari",
            "firefox:Other",
            "helium:Default",
            "Yandex",
            "file",
            "chrome --version",
            r"\\example\profile",
            "user/path",
            "--cookies",
            "",
        ] {
            assert!(lookup(key).is_none());
        }
    }
}
