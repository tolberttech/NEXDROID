//! Android component management. NEXDROID redistributes nothing: components are
//! fetched from Google's repository after the user accepts Google's licence.
use crate::{
    device::min_ram_mb,
    error::{Error, Result},
    events::{Bus, Event},
    host,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::{
    collections::HashMap,
    path::{Component as PathPart, Path, PathBuf},
};
use tokio::io::AsyncWriteExt;

const BASE: &str = "https://dl.google.com/android/repository/";
/// Play Store images are deliberately not listed: they carry Google Mobile
/// Services, whose terms NEXDROID has no agreement for.
const MANIFESTS: [(&str, &str); 3] = [
    ("", "repository2-3.xml"),
    ("sys-img/android/", "sys-img2-3.xml"),
    ("sys-img/google_apis/", "sys-img2-3.xml"),
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Emulator,
    PlatformTools,
    SystemImage,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Component {
    /// SDK path, e.g. `system-images;android-35;default;x86_64`.
    pub path: String,
    pub kind: ComponentKind,
    pub name: String,
    pub revision: String,
    pub license: String,
    pub size: u64,
    pub sha1: String,
    pub url: String,
    pub image: Option<ImageInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageInfo {
    pub api: String,
    pub android: String,
    pub abi: String,
    /// `default` is plain AOSP; `google_apis` adds Google APIs without the Play Store.
    pub tag: String,
    pub min_ram_mb: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct License {
    pub id: String,
    pub text: String,
    pub accepted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogEntry {
    #[serde(flatten)]
    pub component: Component,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Catalog {
    pub components: Vec<CatalogEntry>,
    pub licenses: Vec<License>,
}

#[derive(Clone)]
pub struct Sdk {
    pub root: PathBuf,
    downloads: PathBuf,
    http: reqwest::Client,
    bus: Bus,
}

fn exe(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

/// Marketing version for an API level such as `35` or `37.0`.
pub fn android_version(api: &str) -> String {
    let major: u32 = api.split(['.', '-']).next().and_then(|s| s.parse().ok()).unwrap_or(0);
    match major {
        21 => "5.0".into(),
        22 => "5.1".into(),
        23 => "6.0".into(),
        24 => "7.0".into(),
        25 => "7.1".into(),
        26 => "8.0".into(),
        27 => "8.1".into(),
        28 => "9".into(),
        29 => "10".into(),
        30 => "11".into(),
        31 => "12".into(),
        32 => "12L".into(),
        33..=99 => (major - 20).to_string(),
        _ => format!("API {api}"),
    }
}

impl Sdk {
    pub fn new(root: PathBuf, downloads: PathBuf, bus: Bus) -> Self {
        let http = reqwest::Client::builder()
            .https_only(true)
            .user_agent("nexdroid")
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("static HTTP client configuration");
        Sdk { root, downloads, http, bus }
    }

    pub fn emulator(&self) -> PathBuf {
        self.root.join("emulator").join(exe("emulator"))
    }
    pub fn adb(&self) -> PathBuf {
        self.root.join("platform-tools").join(exe("adb"))
    }
    pub fn component_dir(&self, path: &str) -> PathBuf {
        path.split(';').fold(self.root.clone(), |p, s| p.join(s))
    }

    pub fn is_installed(&self, path: &str) -> bool {
        match path {
            "emulator" => self.emulator().exists(),
            "platform-tools" => self.adb().exists(),
            p => valid_path(p) && self.component_dir(p).join("system.img").exists(),
        }
    }

    /// Installed images, found on disk, so existing Android Studio SDKs work.
    pub fn installed_images(&self) -> Vec<(String, ImageInfo)> {
        let mut out = Vec::new();
        let dirs = |p: PathBuf| {
            std::fs::read_dir(p)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        };
        let base = self.root.join("system-images");
        for api in dirs(base.clone()) {
            for tag in dirs(base.join(&api)) {
                for abi in dirs(base.join(&api).join(&tag)) {
                    let path = format!("system-images;{api};{tag};{abi}");
                    if self.is_installed(&path) {
                        let level = api.trim_start_matches("android-").to_string();
                        out.push((path, ImageInfo { android: android_version(&level), min_ram_mb: min_ram_mb(&level), api: level, abi, tag: tag.clone() }));
                    }
                }
            }
        }
        out.sort_by(|a, b| natural(&b.1.api).partial_cmp(&natural(&a.1.api)).unwrap());
        out
    }

    pub async fn catalog(&self) -> Result<Catalog> {
        let fetch = MANIFESTS.map(|(dir, file)| async move {
            let r = self.http.get(format!("{BASE}{dir}{file}")).send().await?.error_for_status()?;
            Ok::<_, Error>((dir, r.text().await?))
        });
        let mut components = Vec::new();
        let mut licenses = HashMap::new();
        for r in futures_util::future::try_join_all(fetch).await? {
            let (c, l) = parse_manifest(r.0, &r.1, std::env::consts::OS, std::env::consts::ARCH)?;
            components.extend(c);
            licenses.extend(l);
        }
        let used: Vec<String> = components.iter().map(|c| c.license.clone()).collect();
        let mut licenses: Vec<License> = licenses
            .into_iter()
            .filter(|(id, _)| used.contains(id))
            .map(|(id, text)| License { accepted: self.accepted(&id, &text), id, text })
            .collect();
        licenses.sort_by(|a, b| a.id.cmp(&b.id));
        let components = components
            .into_iter()
            .map(|c| CatalogEntry { installed: self.is_installed(&c.path), component: c })
            .collect();
        Ok(Catalog { components, licenses })
    }

    /// Uses the same `licenses/<id>` record as Google's sdkmanager, so consent
    /// given in Android Studio is honoured and vice versa.
    fn accepted(&self, id: &str, text: &str) -> bool {
        std::fs::read_to_string(self.root.join("licenses").join(id))
            .is_ok_and(|s| s.lines().any(|l| l.trim() == license_hash(text)))
    }

    pub async fn accept_license(&self, id: &str) -> Result<()> {
        let cat = self.catalog().await?;
        let l = cat.licenses.iter().find(|l| l.id == id).ok_or_else(|| Error::NotFound(format!("Unknown licence {id}")))?;
        if l.accepted {
            return Ok(());
        }
        let dir = self.root.join("licenses");
        std::fs::create_dir_all(&dir)?;
        let mut s = std::fs::read_to_string(dir.join(id)).unwrap_or_default();
        s.push('\n');
        s.push_str(&license_hash(&l.text));
        std::fs::write(dir.join(id), s)?;
        Ok(())
    }

    pub async fn install(&self, path: &str) -> Result<()> {
        let r = self.install_inner(path).await;
        self.bus.emit(Event::InstallDone { component: path.into(), error: r.as_ref().err().map(|e| e.to_string()) });
        r
    }

    async fn install_inner(&self, path: &str) -> Result<()> {
        let cat = self.catalog().await?;
        let c = cat
            .components
            .into_iter()
            .find(|c| c.component.path == path)
            .ok_or_else(|| Error::NotFound(format!("{path} is not offered for this computer")))?
            .component;
        if !cat.licenses.iter().any(|l| l.id == c.license && l.accepted) {
            return Err(Error::LicenseRequired { id: c.license });
        }
        // Extracted images are roughly 3–4 times their download size.
        let need = (c.size * 5) >> 20;
        if let Some(free) = host::disk_free_mb(&self.root).filter(|f| *f < need) {
            return Err(Error::Host {
                message: format!("Not enough disk space for {}: about {need} MB needed, {free} MB free", c.name),
                hint: "Free up space, then try again.".into(),
            });
        }
        let zip = self.download(&c).await?;
        self.bus.emit(Event::Install { component: c.path.clone(), stage: "extract", done: c.size, total: c.size });
        let dest = self.component_dir(&c.path);
        let tmp = self.root.join(format!(".tmp-{}", c.path.replace(';', "_")));
        let z = zip.clone();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let _ = std::fs::remove_dir_all(&tmp);
            extract(&z, &tmp)?;
            if dest.exists() {
                std::fs::remove_dir_all(&dest)?;
            }
            std::fs::create_dir_all(dest.parent().unwrap())?;
            std::fs::rename(&tmp, &dest)?;
            Ok(())
        })
        .await
        .map_err(|e| Error::invalid(e.to_string()))??;
        let _ = std::fs::remove_file(zip);
        Ok(())
    }

    /// Resumable download, verified against the manifest checksum.
    async fn download(&self, c: &Component) -> Result<PathBuf> {
        std::fs::create_dir_all(&self.downloads)?;
        let file = self.downloads.join(format!("{}.zip", c.sha1));
        let part = self.downloads.join(format!("{}.part", c.sha1));
        if !file.exists() {
            let have = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
            if have < c.size {
                let mut rq = self.http.get(&c.url);
                if have > 0 {
                    rq = rq.header("Range", format!("bytes={have}-"));
                }
                let r = rq.send().await?.error_for_status()?;
                let resumed = r.status() == reqwest::StatusCode::PARTIAL_CONTENT;
                let mut done = if resumed { have } else { 0 };
                let mut f = tokio::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .append(resumed)
                    .truncate(!resumed)
                    .open(&part)
                    .await?;
                let mut last = std::time::Instant::now();
                let mut body = r.bytes_stream();
                while let Some(chunk) = body.next().await {
                    let chunk = chunk?;
                    done += chunk.len() as u64;
                    if done > c.size {
                        break; // the checksum below will reject it
                    }
                    f.write_all(&chunk).await?;
                    if last.elapsed().as_millis() > 200 {
                        last = std::time::Instant::now();
                        self.bus.emit(Event::Install { component: c.path.clone(), stage: "download", done, total: c.size });
                    }
                }
                f.flush().await?;
            }
            tokio::fs::rename(&part, &file).await?;
        }
        self.bus.emit(Event::Install { component: c.path.clone(), stage: "verify", done: c.size, total: c.size });
        let f = file.clone();
        let actual = tokio::task::spawn_blocking(move || sha1_file(&f)).await.map_err(|e| Error::invalid(e.to_string()))??;
        if !actual.eq_ignore_ascii_case(&c.sha1) {
            let _ = std::fs::remove_file(&file);
            return Err(Error::Integrity { what: c.name.clone(), expected: c.sha1.clone(), actual });
        }
        Ok(file)
    }

    pub fn uninstall(&self, path: &str) -> Result<()> {
        if !path.starts_with("system-images;") || !self.is_installed(path) {
            return Err(Error::NotFound(format!("{path} is not an installed system image")));
        }
        Ok(std::fs::remove_dir_all(self.component_dir(path))?)
    }
}

fn natural(api: &str) -> f64 {
    api.split('-').next().unwrap_or("").parse().unwrap_or(0.0)
}

fn valid_path(p: &str) -> bool {
    let parts: Vec<_> = p.split(';').collect();
    parts.len() == 4
        && parts[0] == "system-images"
        && parts.iter().all(|s| {
            !s.is_empty() && !s.starts_with('.') && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
        })
}

pub fn license_hash(text: &str) -> String {
    // Same normalisation as sdkmanager: strip line indentation, join wrapped
    // lines, collapse spaces; blank lines between paragraphs are kept.
    let lines: Vec<&str> = text.trim().lines().map(|l| l.trim_start_matches([' ', '\t'])).collect();
    let mut out = String::new();
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            let wrapped = !l.is_empty() && !lines[i - 1].is_empty();
            out.push(if wrapped { ' ' } else { '\n' });
        }
        out.push_str(l);
    }
    while out.contains("  ") {
        out = out.replace("  ", " ");
    }
    hex::encode(Sha1::digest(out.as_bytes()))
}

fn sha1_file(p: &Path) -> Result<String> {
    let mut h = Sha1::new();
    std::io::copy(&mut std::fs::File::open(p)?, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

type Manifest = (Vec<Component>, HashMap<String, String>);

fn parse_manifest(dir: &str, xml: &str, os: &str, arch: &str) -> Result<Manifest> {
    let doc = roxmltree::Document::parse(xml).map_err(|e| Error::invalid(format!("Unreadable SDK manifest: {e}")))?;
    let text = |n: roxmltree::Node, tag: &str| {
        n.descendants().find(|d| d.has_tag_name(tag)).and_then(|d| d.text()).map(|t| t.trim().to_string())
    };
    let host_os = if os == "macos" { "macosx" } else { os };
    let host_arch = if arch == "x86_64" { "x64" } else { arch };
    let abi = if arch == "aarch64" { "arm64-v8a" } else { "x86_64" };
    let licenses = doc
        .descendants()
        .filter(|n| n.has_tag_name("license"))
        .filter_map(|n| Some((n.attribute("id")?.to_string(), n.text()?.to_string())))
        .collect();
    let mut out = Vec::new();
    for p in doc.descendants().filter(|n| n.has_tag_name("remotePackage")) {
        let path = p.attribute("path").unwrap_or_default();
        // channel-0 is the stable channel.
        let stable = p.children().find(|c| c.has_tag_name("channelRef")).and_then(|c| c.attribute("ref")) == Some("channel-0");
        if !stable || p.attribute("obsolete") == Some("true") {
            continue;
        }
        let (kind, image) = match path {
            "emulator" => (ComponentKind::Emulator, None),
            "platform-tools" => (ComponentKind::PlatformTools, None),
            _ if valid_path(path) => {
                let s: Vec<_> = path.split(';').collect();
                let api = s[1].trim_start_matches("android-");
                // Skip pre-release, extension-only and foreign-architecture images.
                if s[3] != abi || !api.chars().all(|c| c.is_ascii_digit() || c == '.') || s[2] == "google_apis_ps16k" {
                    continue;
                }
                let i = ImageInfo { api: api.into(), android: android_version(api), abi: s[3].into(), tag: s[2].into(), min_ram_mb: min_ram_mb(api) };
                (ComponentKind::SystemImage, Some(i))
            }
            _ => continue,
        };
        let archive = p.descendants().filter(|n| n.has_tag_name("archive")).find(|a| {
            text(*a, "host-os").is_none_or(|o| o == host_os) && text(*a, "host-arch").is_none_or(|x| x == host_arch)
        });
        let Some(full) = archive.and_then(|a| a.children().find(|c| c.has_tag_name("complete"))) else { continue };
        let revision = p
            .children()
            .find(|c| c.has_tag_name("revision"))
            .map(|r| r.children().filter_map(|c| c.text()).map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("."))
            .unwrap_or_default();
        let url = text(full, "url").unwrap_or_default();
        let sha1 = text(full, "checksum").unwrap_or_default();
        if sha1.len() != 40 || !sha1.chars().all(|c| c.is_ascii_hexdigit()) || url.contains("..") || url.contains("://") {
            continue;
        }
        out.push(Component {
            name: match &image {
                Some(i) => format!("Android {} · API {} ({})", i.android, i.api, if i.tag == "default" { "AOSP" } else { "Google APIs" }),
                None => text(p, "display-name").unwrap_or_else(|| path.into()),
            },
            path: path.into(),
            kind,
            revision,
            license: p
                .children()
                .find(|c| c.has_tag_name("uses-license"))
                .and_then(|c| c.attribute("ref"))
                .unwrap_or_default()
                .into(),
            size: text(full, "size").and_then(|s| s.parse().ok()).unwrap_or(0),
            sha1,
            url: format!("{BASE}{dir}{url}"),
            image,
        });
    }
    out.sort_by(|a, b| {
        let k = |c: &Component| c.image.as_ref().map_or(f64::MAX, |i| natural(&i.api));
        k(b).partial_cmp(&k(a)).unwrap()
    });
    Ok((out, licenses))
}

/// Extracts below `dest`, dropping the archive's single top-level folder.
/// Entries that would escape `dest` abort the extraction.
fn extract(zip: &Path, dest: &Path) -> Result<()> {
    let mut a = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(zip)?))?;
    for i in 0..a.len() {
        let mut e = a.by_index(i)?;
        let name = e.enclosed_name().ok_or_else(|| Error::invalid(format!("Unsafe path in archive: {:?}", e.name())))?;
        let rel: PathBuf = name.components().skip(1).collect();
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(&rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out)?;
            continue;
        }
        std::fs::create_dir_all(out.parent().unwrap())?;
        if e.is_symlink() {
            let mut target = String::new();
            std::io::Read::read_to_string(&mut e, &mut target)?;
            if !link_stays_inside(&rel, Path::new(&target)) {
                return Err(Error::invalid(format!("Unsafe link in archive: {} -> {target}", rel.display())));
            }
            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &out)?;
            continue;
        }
        let mut f = std::fs::File::create(&out)?;
        std::io::copy(&mut e, &mut f)?;
        #[cfg(unix)]
        if let Some(mode) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(mode & 0o755))?;
        }
    }
    Ok(())
}

fn link_stays_inside(link: &Path, target: &Path) -> bool {
    let mut depth = link.components().count() as i32 - 1;
    for c in target.components() {
        match c {
            PathPart::Normal(_) => depth += 1,
            PathPart::ParentDir => depth -= 1,
            PathPart::CurDir => {}
            _ => return false,
        }
        if depth < 0 {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const XML: &str = r#"<r><license id="L" type="text"> hi </license>
      <remotePackage path="emulator"><revision><major>1</major><minor>2</minor></revision><display-name>Emu</display-name>
        <uses-license ref="L"/><channelRef ref="channel-0"/><archives>
        <archive><complete><size>9</size><checksum type="sha1">aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa</checksum><url>w.zip</url></complete><host-os>windows</host-os><host-arch>x64</host-arch></archive>
        <archive><complete><size>7</size><checksum type="sha1">bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb</checksum><url>m.zip</url></complete><host-os>macosx</host-os><host-arch>aarch64</host-arch></archive>
      </archives></remotePackage>
      <remotePackage path="system-images;android-35;default;arm64-v8a"><revision><major>1</major></revision><uses-license ref="L"/><channelRef ref="channel-0"/>
        <archives><archive><complete><size>7</size><checksum type="sha1">cccccccccccccccccccccccccccccccccccccccc</checksum><url>i.zip</url></complete></archive></archives></remotePackage>
      <remotePackage path="system-images;android-36;default;arm64-v8a"><channelRef ref="channel-2"/></remotePackage></r>"#;

    #[test]
    fn selects_only_what_this_host_can_run() {
        let (mac, lic) = parse_manifest("d/", XML, "macos", "aarch64").unwrap();
        assert_eq!(mac.iter().map(|c| c.url.as_str()).collect::<Vec<_>>(), [format!("{BASE}d/m.zip"), format!("{BASE}d/i.zip")]);
        assert_eq!(mac[1].image.as_ref().unwrap().android, "15");
        assert_eq!(mac[0].revision, "1.2");
        assert!(lic.contains_key("L"));
        let (win, _) = parse_manifest("", XML, "windows", "x86_64").unwrap();
        assert_eq!(win.len(), 1);
        assert!(parse_manifest("", XML, "linux", "aarch64").unwrap().0.iter().all(|c| c.path != "emulator"));
    }

    #[test]
    fn rejects_archives_that_escape() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("a.zip");
        let mut w = zip::ZipWriter::new(std::fs::File::create(&z).unwrap());
        w.start_file("../evil", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
        assert!(extract(&z, &d.path().join("out")).is_err());
        assert!(!d.path().join("evil").exists());
        assert!(link_stays_inside(Path::new("lib/a"), Path::new("../b")));
        assert!(!link_stays_inside(Path::new("a"), Path::new("../b")));
        assert!(!link_stays_inside(Path::new("a"), Path::new("/etc/passwd")));
    }

    #[test]
    fn component_paths_are_strict() {
        assert!(valid_path("system-images;android-37.0;default;x86_64"));
        assert!(!valid_path("system-images;..;default;x86_64"));
        assert!(!valid_path("system-images;a/b;default;x86_64"));
    }
}
