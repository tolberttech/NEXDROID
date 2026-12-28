//! Inspects an APK before installation. APKs are untrusted input: every read is
//! bounds-checked and malformed files produce an error, never a panic.
use crate::error::{Error, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeSet,
    io::Read,
    path::Path,
};

#[derive(Debug, Clone, Serialize, Default)]
pub struct ApkInfo {
    pub package: String,
    pub version_name: String,
    pub version_code: u32,
    pub min_sdk: u32,
    pub target_sdk: u32,
    pub debuggable: bool,
    pub permissions: Vec<String>,
    /// Permissions that expose personal data or enable abuse.
    pub sensitive: Vec<String>,
    /// Empty when the app has no native code.
    pub abis: Vec<String>,
    pub size: u64,
    pub sha256: String,
}

const SENSITIVE: [&str; 20] = [
    "READ_SMS", "SEND_SMS", "RECEIVE_SMS", "READ_CONTACTS", "WRITE_CONTACTS", "READ_CALL_LOG", "CALL_PHONE",
    "RECORD_AUDIO", "CAMERA", "ACCESS_FINE_LOCATION", "ACCESS_BACKGROUND_LOCATION", "READ_PHONE_STATE",
    "SYSTEM_ALERT_WINDOW", "REQUEST_INSTALL_PACKAGES", "MANAGE_EXTERNAL_STORAGE", "BIND_ACCESSIBILITY_SERVICE",
    "BIND_DEVICE_ADMIN", "PACKAGE_USAGE_STATS", "QUERY_ALL_PACKAGES", "GET_ACCOUNTS",
];

pub fn inspect(path: &Path) -> Result<ApkInfo> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let size = std::io::copy(&mut f, &mut h)?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(std::fs::File::open(path)?))
        .map_err(|_| Error::invalid("This file is not an APK (not a ZIP archive)"))?;
    let abis: BTreeSet<String> = z
        .file_names()
        .filter_map(|n| n.strip_prefix("lib/")?.split_once('/').filter(|(_, f)| f.ends_with(".so")).map(|(a, _)| a.to_string()))
        .collect();
    let mut xml = Vec::new();
    z.by_name("AndroidManifest.xml")
        .map_err(|_| Error::invalid("This file is not an APK (no AndroidManifest.xml)"))?
        .take(16 << 20)
        .read_to_end(&mut xml)?;
    let mut info = parse_manifest(&xml).ok_or_else(|| Error::invalid("The APK's manifest is malformed"))?;
    crate::adb::check_package(&info.package)?;
    info.sensitive = info
        .permissions
        .iter()
        .filter(|p| p.rsplit('.').next().is_some_and(|n| SENSITIVE.contains(&n)))
        .cloned()
        .collect();
    info.abis = abis.into_iter().collect();
    info.size = size;
    info.sha256 = hex::encode(h.finalize());
    Ok(info)
}

impl ApkInfo {
    /// Reasons Android would certainly refuse this APK on such a device.
    /// `abis` is what the running device reports, including translated ones.
    pub fn blockers(&self, sdk: u32, abis: &[String]) -> Vec<String> {
        let mut v = Vec::new();
        if self.min_sdk > sdk {
            v.push(format!("needs Android API {} but the device has API {sdk}", self.min_sdk));
        }
        if !self.abis.is_empty() && !self.abis.iter().any(|a| abis.contains(a)) {
            v.push(format!("contains native code for {} but the device supports {}", self.abis.join(", "), abis.join(", ")));
        }
        v
    }
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(o..o.checked_add(2)?)?.try_into().ok()?))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(o..o.checked_add(4)?)?.try_into().ok()?))
}

fn string_pool(c: &[u8]) -> Option<Vec<String>> {
    let count = u32_at(c, 8)? as usize;
    let utf8 = u32_at(c, 16)? & 0x100 != 0;
    let start = u32_at(c, 20)? as usize;
    if count > c.len() / 4 {
        return None;
    }
    (0..count)
        .map(|i| {
            let mut o = start.checked_add(u32_at(c, 28 + i * 4)? as usize)?;
            if utf8 {
                // Two lengths (UTF-16 then UTF-8), each one or two bytes.
                o += if c.get(o)? & 0x80 != 0 { 2 } else { 1 };
                let mut n = *c.get(o)? as usize;
                o += 1;
                if n & 0x80 != 0 {
                    n = (n & 0x7f) << 8 | *c.get(o)? as usize;
                    o += 1;
                }
                Some(String::from_utf8_lossy(c.get(o..o.checked_add(n)?)?).into_owned())
            } else {
                let mut n = u16_at(c, o)? as usize;
                o += 2;
                if n & 0x8000 != 0 {
                    n = (n & 0x7fff) << 16 | u16_at(c, o)? as usize;
                    o += 2;
                }
                let raw = c.get(o..o.checked_add(n.checked_mul(2)?)?)?;
                let w: Vec<u16> = raw.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect();
                Some(String::from_utf16_lossy(&w))
            }
        })
        .collect()
}

/// Android binary XML, reduced to the few attributes we need. Attributes are
/// matched by resource id because names may be stripped by obfuscators.
fn parse_manifest(b: &[u8]) -> Option<ApkInfo> {
    if u16_at(b, 0)? != 0x0003 {
        return None;
    }
    let mut info = ApkInfo { min_sdk: 1, ..Default::default() };
    let (mut strings, mut ids) = (Vec::new(), Vec::new());
    let mut perms = BTreeSet::new();
    let mut o = u16_at(b, 2)? as usize;
    while o + 8 <= b.len() {
        let (ty, size) = (u16_at(b, o)?, u32_at(b, o + 4)? as usize);
        if size < 8 {
            return None;
        }
        let c = b.get(o..o.checked_add(size)?)?;
        o += size;
        match ty {
            0x0001 => strings = string_pool(c)?,
            0x0180 => ids = c[8..].chunks_exact(4).map(|x| u32::from_le_bytes(x.try_into().unwrap())).collect(),
            0x0102 => {
                let tag = strings.get(u32_at(c, 20)? as usize)?;
                let (first, step, n) = (u16_at(c, 24)? as usize, u16_at(c, 26)? as usize, u16_at(c, 28)? as usize);
                if step < 20 {
                    return None;
                }
                for i in 0..n {
                    let a = 16 + first + i * step;
                    let name = u32_at(c, a + 4)? as usize;
                    let (raw, kind, data) = (u32_at(c, a + 8)?, *c.get(a + 15)?, u32_at(c, a + 16)?);
                    let text = || strings.get(if kind == 3 { data } else { raw } as usize).cloned().unwrap_or_default();
                    match (tag.as_str(), ids.get(name).copied().unwrap_or(0)) {
                        ("manifest", 0) if strings.get(name).is_some_and(|s| s == "package") => info.package = text(),
                        ("manifest", 0x0101_021b) => info.version_code = data,
                        ("manifest", 0x0101_021c) => info.version_name = text(),
                        ("uses-sdk", 0x0101_020c) if kind != 3 => info.min_sdk = data,
                        ("uses-sdk", 0x0101_0270) if kind != 3 => info.target_sdk = data,
                        ("application", 0x0101_000f) => info.debuggable = data != 0,
                        ("uses-permission" | "uses-permission-sdk-23", 0x0101_0003) => {
                            perms.insert(text());
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    info.permissions = perms.into_iter().collect();
    (!info.package.is_empty()).then_some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_manifests_never_panic() {
        let mut seed = 0x1234_5678u32;
        let mut b = vec![3, 0, 8, 0, 0, 4, 0, 0, 1, 0, 28, 0, 0, 1, 0, 0];
        b.resize(1024, 0);
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let i = 8 + (seed as usize >> 8) % 1016;
            b[i] = seed as u8;
            let _ = parse_manifest(&b);
        }
        assert!(parse_manifest(b"").is_none());
    }

    #[test]
    fn blockers_cover_api_and_abi() {
        let a = ApkInfo { min_sdk: 31, abis: vec!["arm64-v8a".into()], ..Default::default() };
        assert_eq!(a.blockers(30, &["x86_64".into()]).len(), 2);
        assert!(a.blockers(34, &["x86_64".into(), "arm64-v8a".into()]).is_empty());
    }
}
