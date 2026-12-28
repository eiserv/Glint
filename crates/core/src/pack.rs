//! Cursor packs and profile bundles.
//!
//! A pack is a set of native cursor files with a role each. It can come from a folder, a zip
//! archive or the `.inf` file most cursor themes ship with.

use crate::config::{Profile, MAX_CONFIG_BYTES};
use crate::curfile::{self, Kind, MAX_CURSOR_BYTES};
use crate::role::CursorRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const MAX_ARCHIVE_BYTES: usize = 64 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;
const MAX_UNPACKED: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct CursorFile {
    pub kind: Kind,
    pub bytes: Vec<u8>,
}

impl CursorFile {
    pub fn new(bytes: Vec<u8>) -> Result<Self, &'static str> {
        Ok(Self { kind: curfile::inspect(&bytes)?.kind, bytes })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pack {
    pub name: String,
    pub files: BTreeMap<CursorRole, CursorFile>,
}

impl Pack {
    /// Builds a pack from loose files. `fallback` names it when no `.inf` file does.
    pub fn from_files(files: &[(String, Vec<u8>)], fallback: &str) -> Result<Self, String> {
        let base = |path: &str| path.rsplit(['/', '\\']).next().unwrap_or(path).to_lowercase();
        let scheme = files
            .iter()
            .filter(|(path, _)| base(path).ends_with(".inf"))
            .find_map(|(_, bytes)| parse_inf(&decode_text(bytes)));
        let mut pack = Pack { name: fallback.into(), files: BTreeMap::new() };
        if let Some((name, roles)) = scheme {
            if !name.is_empty() {
                pack.name = name;
            }
            for (role, file) in roles {
                if let Some((_, bytes)) = files.iter().find(|(path, _)| base(path) == base(&file)) {
                    if let Ok(cursor) = CursorFile::new(bytes.clone()) {
                        pack.files.insert(role, cursor);
                    }
                }
            }
        }
        if pack.files.is_empty() {
            for (path, bytes) in files {
                let name = base(path);
                if !(name.ends_with(".cur") || name.ends_with(".ani")) {
                    continue;
                }
                if let (Some(role), Ok(cursor)) =
                    (CursorRole::from_file_name(&name), CursorFile::new(bytes.clone()))
                {
                    pack.files.entry(role).or_insert(cursor);
                }
            }
        }
        if pack.files.is_empty() {
            return Err("No usable .cur or .ani files were found".into());
        }
        pack.name = crate::config::clean_name(&pack.name);
        Ok(pack)
    }
}

fn decode_text(bytes: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| f([c[0], c[1]])).collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => String::from_utf8_lossy(bytes).trim_start_matches('\u{feff}').into(),
    }
}

/// Splits a scheme string as stored in the registry into its roles.
pub fn parse_scheme(value: &str) -> Vec<(CursorRole, String)> {
    CursorRole::ALL
        .into_iter()
        .zip(value.split(','))
        .map(|(role, path)| (role, path.trim().trim_matches('"').to_owned()))
        .filter(|(_, path)| !path.is_empty())
        .collect()
}

/// Reads the scheme name and its files from a cursor theme `.inf`.
fn parse_inf(text: &str) -> Option<(String, Vec<(CursorRole, String)>)> {
    let mut strings = BTreeMap::new();
    let mut section = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line.trim_matches(['[', ']']).to_lowercase();
        } else if section == "strings" {
            if let Some((key, value)) = line.split_once('=') {
                let value = value.split(';').next().unwrap_or("").trim().trim_matches('"');
                strings.insert(key.trim().to_lowercase(), value.to_owned());
            }
        }
    }
    let expand = |text: &str| {
        let mut out = String::new();
        for (i, part) in text.split('%').enumerate() {
            match strings.get(&part.to_lowercase()) {
                Some(value) if i % 2 == 1 => out.push_str(value),
                // Directory ids such as %10% carry no information once the files are at hand.
                _ if i % 2 == 1 => {}
                _ => out.push_str(part),
            }
        }
        out
    };
    let mut single = Vec::new();
    for line in text.lines() {
        let lower = line.to_lowercase();
        if lower.contains("control panel\\cursors\\schemes") {
            // HKCU,"Control Panel\Cursors\Schemes","Name",flags,"file,file,..."
            let fields = split_quoted(line);
            if let (Some(name), Some(value)) = (fields.get(2), fields.get(4..)) {
                let roles = parse_scheme(&expand(&value.join(",")));
                if !roles.is_empty() {
                    return Some((expand(name), roles));
                }
            }
        } else if lower.contains("control panel\\cursors") {
            let fields = split_quoted(line);
            if let (Some(name), Some(value)) = (fields.get(2), fields.get(4)) {
                let role = CursorRole::ALL.into_iter().find(|r| r.registry_name().eq_ignore_ascii_case(name));
                if let Some(role) = role {
                    single.push((role, expand(value)));
                }
            }
        }
    }
    (!single.is_empty()).then(|| (strings.get("scheme_name").cloned().unwrap_or_default(), single))
}

fn split_quoted(line: &str) -> Vec<String> {
    let mut fields = vec![String::new()];
    let mut quoted = false;
    for c in line.trim().chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(String::new()),
            _ => fields.last_mut().expect("never empty").push(c),
        }
    }
    fields.iter().map(|f| f.trim().to_owned()).collect()
}

/// Extracts the cursor related files of a zip archive into memory. Entry names are only used for
/// matching and never become paths, so an archive cannot place files anywhere.
pub fn read_zip(bytes: &[u8]) -> Result<Vec<(String, Vec<u8>)>, String> {
    const BAD: &str = "The archive is damaged or uses an unsupported format";
    let u16_at = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize);
    let u32_at =
        |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    if bytes.len() > MAX_ARCHIVE_BYTES {
        return Err("The archive is too large".into());
    }
    let tail = bytes.len().saturating_sub(65_557);
    let end = (tail..bytes.len().saturating_sub(21))
        .rev()
        .find(|&i| bytes[i..].starts_with(b"PK\x05\x06"))
        .ok_or(BAD)?;
    let count = u16_at(end + 10).ok_or(BAD)?.min(MAX_ENTRIES);
    let mut at = u32_at(end + 16).ok_or(BAD)?;
    let (mut files, mut total) = (Vec::new(), 0);
    for _ in 0..count {
        if !bytes.get(at..).is_some_and(|b| b.starts_with(b"PK\x01\x02")) {
            return Err(BAD.into());
        }
        let field = |offset: usize| u16_at(at + offset).ok_or(BAD);
        let (flags, method) = (field(8)?, field(10)?);
        let packed = u32_at(at + 20).ok_or(BAD)?;
        let unpacked = u32_at(at + 24).ok_or(BAD)?;
        let (name_len, extra, comment) = (field(28)?, field(30)?, field(32)?);
        let local = u32_at(at + 42).ok_or(BAD)?;
        let name = String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name_len).ok_or(BAD)?).into_owned();
        at += 46 + name_len + extra + comment;

        let lower = name.to_lowercase();
        if ![".cur", ".ani", ".inf"].iter().any(|e| lower.ends_with(e)) {
            continue;
        }
        total += unpacked;
        if unpacked > MAX_CURSOR_BYTES || total > MAX_UNPACKED {
            return Err("The archive contains files that are too large".into());
        }
        if flags & 1 != 0 {
            return Err("Encrypted archives are not supported".into());
        }
        let start = local
            + 30
            + u16_at(local.saturating_add(26)).ok_or(BAD)?
            + u16_at(local.saturating_add(28)).ok_or(BAD)?;
        let data = bytes.get(start..start.saturating_add(packed)).ok_or(BAD)?;
        let content = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, unpacked).map_err(|_| BAD)?,
            _ => return Err(BAD.into()),
        };
        files.push((name, content));
    }
    Ok(files)
}

const BUNDLE_FORMAT: &str = "glint-profile";

/// A profile together with every imported cursor it needs.
#[derive(Serialize, Deserialize)]
struct BundleFile {
    format: String,
    version: u32,
    profile: Profile,
    #[serde(default)]
    packs: BTreeMap<String, BundlePack>,
}

#[derive(Serialize, Deserialize)]
struct BundlePack {
    name: String,
    cursors: BTreeMap<CursorRole, String>,
}

pub fn write_bundle(profile: &Profile, packs: &BTreeMap<String, Pack>) -> String {
    let encode = |pack: &Pack| BundlePack {
        name: pack.name.clone(),
        cursors: pack.files.iter().map(|(role, f)| (*role, base64_encode(&f.bytes))).collect(),
    };
    let bundle = BundleFile {
        format: BUNDLE_FORMAT.into(),
        version: 1,
        profile: profile.clone(),
        packs: packs.iter().map(|(id, pack)| (id.clone(), encode(pack))).collect(),
    };
    serde_json::to_string_pretty(&bundle).expect("bundles are always serializable")
}

/// Reads a bundle. The ids of its packs are local to the file and have to be replaced on import.
pub fn read_bundle(text: &str) -> Result<(Profile, BTreeMap<String, Pack>), String> {
    if text.len() > MAX_CONFIG_BYTES {
        return Err("The profile is too large".into());
    }
    let bundle: BundleFile =
        serde_json::from_str(text).map_err(|_| "This is not a Glint profile".to_string())?;
    if bundle.format != BUNDLE_FORMAT || bundle.version != 1 {
        return Err("This profile was made for a different version of Glint".into());
    }
    let mut profile = bundle.profile;
    profile.sanitize();
    let mut packs = BTreeMap::new();
    for (id, pack) in bundle.packs {
        let mut files = BTreeMap::new();
        for (role, data) in pack.cursors {
            let bytes = base64_decode(&data).ok_or("The profile contains damaged data")?;
            files.insert(role, CursorFile::new(bytes)?);
        }
        packs.insert(id, Pack { name: crate::config::clean_name(&pack.name), files });
    }
    Ok((profile, packs))
}

/// Points every reference to an imported pack to its new id.
pub fn remap_packs(profile: &mut Profile, ids: &BTreeMap<String, String>) {
    let update = |source: &mut String| {
        if let Some(new) = source.strip_prefix("pack:").and_then(|id| ids.get(id)) {
            *source = format!("pack:{new}");
        }
    };
    update(&mut profile.design);
    profile.roles.values_mut().filter_map(|r| r.source.as_mut()).for_each(update);
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().fold(0u32, |n, &b| n << 8 | b as u32) << (8 * (3 - chunk.len()));
        for i in 0..4 {
            let c = if i <= chunk.len() { BASE64[(n >> (18 - 6 * i) & 63) as usize] } else { b'=' };
            out.push(c as char);
        }
    }
    out
}

fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut buffer, mut bits) = (0u32, 0);
    for c in text.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        buffer = (buffer << 6 | value as u32) & 0xFF_FFFF;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::raster::{CursorImage, Image};

    fn cur() -> Vec<u8> {
        curfile::write_cur(&[CursorImage { image: Image::new(16, 16), hotspot: (0, 0) }], false)
    }

    #[test]
    fn inf_defines_name_and_roles() {
        let inf = "[Version]\r\nsignature=\"$CHICAGO$\"\r\n[Scheme.Reg]\r\n\
            HKCU,\"Control Panel\\Cursors\\Schemes\",\"%SCHEME_NAME%\",,\"%10%\\%CUR_DIR%\\%pointer%,%10%\\%CUR_DIR%\\%help%,,%10%\\%CUR_DIR%\\%busy%\"\r\n\
            [Strings]\r\nCUR_DIR = \"Cursors\\X\"\r\nSCHEME_NAME = \"Night\"\r\npointer = \"a1.cur\"\r\nhelp=\"b2.cur\"\r\nbusy=\"c3.cur\"\r\n";
        let utf16: Vec<u8> =
            [0xFF, 0xFE].into_iter().chain(inf.encode_utf16().flat_map(u16::to_le_bytes)).collect();
        for bytes in [inf.as_bytes().to_vec(), utf16] {
            let files = [
                ("x/install.inf".to_string(), bytes),
                ("x/A1.cur".into(), cur()),
                ("x/b2.cur".into(), cur()),
                ("x/c3.cur".into(), cur()),
            ];
            let pack = Pack::from_files(&files, "fallback").unwrap();
            assert_eq!(pack.name, "Night");
            let roles: Vec<_> = pack.files.keys().copied().collect();
            assert_eq!(roles, [CursorRole::Arrow, CursorRole::Help, CursorRole::Wait]);
        }
    }

    #[test]
    fn folders_without_inf_use_file_names() {
        let files = [("Link.cur".to_string(), cur()), ("broken Text.cur".into(), vec![1, 2, 3])];
        let pack = Pack::from_files(&files, "Folder").unwrap();
        assert_eq!(pack.files.keys().copied().collect::<Vec<_>>(), [CursorRole::Link]);
        assert!(Pack::from_files(&[("a.txt".into(), vec![])], "x").is_err());
    }

    /// Builds a minimal archive, compressed when `method` is 8.
    fn zip(name: &str, data: &[u8], method: u16) -> Vec<u8> {
        let body = if method == 8 { miniz_oxide::deflate::compress_to_vec(data, 6) } else { data.to_vec() };
        let mut out = b"PK\x03\x04".to_vec();
        out.extend([20, 0, 0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0; 8]);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0; 2]);
        out.extend(name.as_bytes());
        out.extend(&body);
        let directory = out.len() as u32;
        out.extend(b"PK\x01\x02");
        out.extend([20, 0, 20, 0, 0, 0]);
        out.extend(method.to_le_bytes());
        out.extend([0; 8]);
        out.extend((body.len() as u32).to_le_bytes());
        out.extend((data.len() as u32).to_le_bytes());
        out.extend((name.len() as u16).to_le_bytes());
        out.extend([0; 12]);
        out.extend([0; 4]);
        out.extend(name.as_bytes());
        out.extend(b"PK\x05\x06");
        out.extend([0; 4]);
        out.extend([1, 0, 1, 0]);
        out.extend([0; 4]);
        out.extend(directory.to_le_bytes());
        out.extend([0; 2]);
        out
    }

    #[test]
    fn reads_stored_and_deflated_archives() {
        for method in [0, 8] {
            let archive = zip("theme/Arrow.cur", &cur(), method);
            assert_eq!(read_zip(&archive).unwrap(), [("theme/Arrow.cur".to_string(), cur())]);
            for end in (0..archive.len()).step_by(11) {
                let _ = read_zip(&archive[..end]);
            }
        }
        assert!(read_zip(b"not a zip").is_err());
    }

    #[test]
    fn bundles_carry_their_cursors() {
        let mut profile = Profile { design: "pack:old".into(), ..Default::default() };
        let mut files = BTreeMap::new();
        files.insert(CursorRole::Link, CursorFile::new(cur()).unwrap());
        let packs = BTreeMap::from([("old".to_string(), Pack { name: "P".into(), files })]);
        let (read, read_packs) = read_bundle(&write_bundle(&profile, &packs)).unwrap();
        assert_eq!((read, read_packs), (profile.clone(), packs));
        remap_packs(&mut profile, &BTreeMap::from([("old".to_string(), "new".to_string())]));
        assert_eq!(profile.pack_ids(), ["new"]);
        assert!(read_bundle("{}").is_err());
    }
}
