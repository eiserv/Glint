//! Files below `%APPDATA%\Glint`: the configuration and imported cursor packs.

use glint_core::config::{Config, Profile, MAX_CONFIG_BYTES};
use glint_core::pack::{self, CursorFile, Pack};
use glint_core::CursorRole;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const UPDATE_CHECK: &str = "update-check";

#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
}

/// What is known about a pack without reading its cursors.
#[derive(Clone, Debug, PartialEq)]
pub struct PackInfo {
    pub id: String,
    pub name: String,
    pub files: BTreeMap<CursorRole, PathBuf>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    name: String,
    files: BTreeMap<CursorRole, String>,
}

impl Default for Store {
    /// `GLINT_HOME` redirects all data, which keeps tests away from a real profile.
    fn default() -> Self {
        let root = std::env::var_os("GLINT_HOME").map(PathBuf::from).unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("APPDATA").unwrap_or_else(|| ".".into())).join("Glint")
        });
        Self::new(root)
    }
}

impl Store {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn config_path(&self) -> PathBuf {
        self.root.join("config.json")
    }

    /// Loads the configuration. A damaged file is kept aside and replaced by the defaults.
    pub fn load(&self) -> Config {
        let path = self.config_path();
        let text = match read_limited(&path, MAX_CONFIG_BYTES) {
            Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
            Err(_) => return Config::default(),
        };
        Config::parse(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, self.root.join("config.damaged.json"));
            Config::default()
        })
    }

    pub fn save(&self, config: &Config) -> io::Result<()> {
        std::fs::create_dir_all(&self.root)?;
        write_atomic(&self.config_path(), config.to_json().as_bytes())
    }

    /// When the last search for an update started. An unreadable date counts as long ago.
    pub fn last_update_check(&self) -> SystemTime {
        let seconds =
            std::fs::read_to_string(self.root.join(UPDATE_CHECK)).ok().and_then(|t| t.trim().parse().ok());
        UNIX_EPOCH + Duration::from_secs(seconds.unwrap_or(0).min(u32::MAX as u64))
    }

    pub fn set_last_update_check(&self, time: SystemTime) {
        let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let _ = std::fs::write(self.root.join(UPDATE_CHECK), seconds.to_string());
    }

    fn pack_dir(&self, id: &str) -> Option<PathBuf> {
        // Ids come from configuration files, so they must not be able to leave the folder.
        let valid =
            !id.is_empty() && id.len() <= 64 && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        valid.then(|| self.root.join("packs").join(id))
    }

    pub fn pack(&self, id: &str) -> Option<PackInfo> {
        let dir = self.pack_dir(id)?;
        let manifest: Manifest =
            serde_json::from_slice(&read_limited(&dir.join("pack.json"), 64 * 1024).ok()?).ok()?;
        let files = manifest
            .files
            .into_iter()
            .filter(|(_, file)| !file.contains(['/', '\\', ':']) && !file.starts_with('.'))
            .map(|(role, file)| (role, dir.join(file)))
            .collect();
        Some(PackInfo { id: id.into(), name: manifest.name, files })
    }

    pub fn packs(&self) -> Vec<PackInfo> {
        let Ok(entries) = std::fs::read_dir(self.root.join("packs")) else { return Vec::new() };
        let ids = entries.flatten().filter_map(|e| e.file_name().into_string().ok());
        let mut packs: Vec<_> = ids.filter_map(|id| self.pack(&id)).collect();
        packs.sort_by_key(|p| p.name.to_lowercase());
        packs
    }

    /// Stores a pack and returns its id.
    pub fn add_pack(&self, pack: &Pack) -> io::Result<String> {
        let slug: String =
            pack.name.to_lowercase().chars().filter(char::is_ascii_alphanumeric).take(32).collect();
        let slug = if slug.is_empty() { "pack".into() } else { slug };
        let root = self.root.join("packs");
        std::fs::create_dir_all(&root)?;
        let (id, dir) = (1..)
            .map(|i| if i == 1 { slug.clone() } else { format!("{slug}-{i}") })
            .map(|id| (id.clone(), root.join(id)))
            .find(|(_, dir)| !dir.exists())
            .expect("an unused id exists");
        std::fs::create_dir(&dir)?;
        let mut files = BTreeMap::new();
        for (role, cursor) in &pack.files {
            let name = format!("{}.{}", role.registry_name().to_lowercase(), cursor.kind.extension());
            std::fs::write(dir.join(&name), &cursor.bytes)?;
            files.insert(*role, name);
        }
        // Written last, so an interrupted import never shows up as a pack.
        let manifest = Manifest { name: pack.name.clone(), files };
        write_atomic(&dir.join("pack.json"), &serde_json::to_vec_pretty(&manifest)?)?;
        Ok(id)
    }

    pub fn remove_pack(&self, id: &str) {
        if let Some(info) = self.pack(id) {
            // Only files Glint created are removed.
            info.files.values().for_each(|f| drop(std::fs::remove_file(f)));
            if let Some(dir) = self.pack_dir(id) {
                let _ = std::fs::remove_file(dir.join("pack.json"));
                let _ = std::fs::remove_dir(dir);
            }
        }
    }

    /// Removes everything Glint stored. Files of unknown origin stay untouched.
    pub fn remove_all(&self) {
        for pack in self.packs() {
            self.remove_pack(&pack.id);
        }
        let _ = std::fs::remove_dir(self.root.join("packs"));
        for file in ["config.json", "config.damaged.json", "config.tmp", "glint.log", UPDATE_CHECK] {
            let _ = std::fs::remove_file(self.root.join(file));
        }
        let _ = std::fs::remove_dir(&self.root);
    }

    /// Reads a cursor pack from an `.inf` or `.zip` file, or from a folder.
    pub fn read_pack(path: &Path) -> Result<Pack, String> {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let extension = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if extension == "zip" {
            let bytes = read_limited(path, pack::MAX_ARCHIVE_BYTES).map_err(|e| e.to_string())?;
            return Pack::from_files(&pack::read_zip(&bytes)?, &name);
        }
        let folder =
            if path.is_dir() { path } else { path.parent().ok_or("The folder is not accessible")? };
        let mut files = Vec::new();
        collect(folder, 2, &mut files);
        let fallback = folder.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or(name);
        Pack::from_files(&files, &fallback)
    }

    /// Imports a single cursor file for one role.
    pub fn read_cursor(path: &Path, role: CursorRole) -> Result<Pack, String> {
        let bytes = read_limited(path, glint_core::curfile::MAX_CURSOR_BYTES).map_err(|e| e.to_string())?;
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Pack {
            name: glint_core::config::clean_name(&name),
            files: BTreeMap::from([(role, CursorFile::new(bytes)?)]),
        })
    }

    pub fn export_profile(&self, profile: &Profile, path: &Path) -> Result<(), String> {
        let mut packs = BTreeMap::new();
        for id in profile.pack_ids() {
            let Some(info) = self.pack(&id) else { continue };
            let mut files = BTreeMap::new();
            for (role, file) in info.files {
                let bytes =
                    read_limited(&file, glint_core::curfile::MAX_CURSOR_BYTES).map_err(|e| e.to_string())?;
                files.insert(role, CursorFile::new(bytes)?);
            }
            packs.insert(id, Pack { name: info.name, files });
        }
        write_atomic(path, pack::write_bundle(profile, &packs).as_bytes()).map_err(|e| e.to_string())
    }

    pub fn import_profile(&self, path: &Path) -> Result<Profile, String> {
        let bytes = read_limited(path, MAX_CONFIG_BYTES).map_err(|e| e.to_string())?;
        let (mut profile, packs) = pack::read_bundle(&String::from_utf8_lossy(&bytes))?;
        let mut ids = BTreeMap::new();
        for (old, pack) in packs {
            ids.insert(old, self.add_pack(&pack).map_err(|e| e.to_string())?);
        }
        pack::remap_packs(&mut profile, &ids);
        Ok(profile)
    }
}

fn collect(folder: &Path, depth: u32, files: &mut Vec<(String, Vec<u8>)>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for path in entries.flatten().map(|e| e.path()).take(1000) {
        if path.is_dir() && depth > 0 {
            collect(&path, depth - 1, files);
        } else if path
            .extension()
            .is_some_and(|e| ["cur", "ani", "inf"].iter().any(|x| e.eq_ignore_ascii_case(x)))
            && files.len() < 500
        {
            if let Ok(bytes) = read_limited(&path, glint_core::curfile::MAX_CURSOR_BYTES) {
                files.push((path.to_string_lossy().into_owned(), bytes));
            }
        }
    }
}

fn read_limited(path: &Path, limit: usize) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)?.take(limit as u64 + 1).read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "The file is too large"));
    }
    Ok(bytes)
}

/// Replaces a file in one step, so a crash or power loss never leaves half of it behind.
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = std::fs::File::create(&temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glint_core::designs::{to_file, DESIGNS};

    fn store(name: &str) -> Store {
        let root = std::env::temp_dir().join(format!("glint-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        Store::new(root)
    }

    #[test]
    fn damaged_configuration_is_kept_aside() {
        let store = store("damaged");
        let mut config = Config::default();
        config.general.max_fps = 90;
        store.save(&config).unwrap();
        assert_eq!(store.load(), config);
        assert_eq!(store.last_update_check(), UNIX_EPOCH);
        let time = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        store.set_last_update_check(time);
        assert_eq!(store.last_update_check(), time);
        std::fs::write(store.config_path(), "{ broken").unwrap();
        assert_eq!(store.load(), Config::default());
        assert!(store.root.join("config.damaged.json").exists());
        std::fs::remove_dir_all(store.root()).unwrap();
    }

    #[test]
    fn profiles_travel_with_their_packs() {
        let (from, to) = (store("export"), store("import"));
        let source = from.root.join("source");
        std::fs::create_dir_all(&source).unwrap();
        for (file, role) in [("Normal.cur", CursorRole::Arrow), ("Busy.ani", CursorRole::Wait)] {
            std::fs::write(source.join(file), to_file(&DESIGNS[0], role, 32, [0; 3])).unwrap();
        }
        let id = from.add_pack(&Store::read_pack(&source).unwrap()).unwrap();
        let profile = Profile { design: format!("pack:{id}"), ..Default::default() };
        let bundle = from.root.join("p.glintprofile");
        from.export_profile(&profile, &bundle).unwrap();

        let imported = to.import_profile(&bundle).unwrap();
        let pack = to.pack(&imported.pack_ids()[0]).unwrap();
        assert_eq!(pack.files.len(), 2);
        to.remove_pack(&pack.id);
        assert!(to.packs().is_empty());
        assert!(to.pack("../../evil").is_none());
        to.save(&Config::default()).unwrap();
        to.remove_all();
        assert!(!to.root().exists());
        std::fs::remove_dir_all(from.root()).unwrap();
    }
}
