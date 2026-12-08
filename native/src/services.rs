//! The same source plumbing the web build has, minus the UI toolkit: turns an installed-source row
//! into something that can search, list episodes, find streams and fetch pages.
use koma_core::*;
use koma_engine::engine::{AniyomiSource, ApkSource, Engine};
use koma_engine::stremio::StremioSource;
use koma_engine::torrent::Torrents;
use koma_ext::{mangayomi::MangayomiSource, net::NetPolicy, sora::SoraSource};
use koma_store::{InstalledRow, Store};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct Services {
    pub db: Store,
    pub engine: Arc<Engine>,
    pub torrents: Arc<Torrents>,
    cache: Mutex<HashMap<String, Arc<dyn Source>>>,
}

impl Services {
    pub fn new(db: Store, data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            db,
            engine: Engine::new(data_dir.join("engine")),
            torrents: Arc::new(Torrents::default()),
            cache: Mutex::default(),
        })
    }

    pub fn installed(&self, kind: &str) -> Vec<InstalledRow> {
        self.db.installed().unwrap_or_default().into_iter().filter(|r| r.kind == kind).collect()
    }

    fn prefs_of(&self, id: &str) -> HashMap<String, String> {
        let prefix = format!("pref:{id}:");
        self.db
            .settings_with_prefix(&prefix)
            .unwrap_or_default()
            .into_iter()
            .map(|(k, v)| (k[prefix.len()..].to_owned(), v))
            .collect()
    }

    pub async fn source(&self, id: &str) -> Result<Arc<dyn Source>, String> {
        if let Some(s) = self.cache.lock().unwrap().get(id) {
            return Ok(s.clone());
        }
        let (format, code, manifest) =
            self.db.extension_code(id).map_err(|e| e.to_string())?.ok_or("that source isn't installed")?;
        let row = self
            .db
            .installed()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|r| r.id == id)
            .ok_or("that source isn't installed")?;
        let info = |kind| SourceInfo {
            id: id.to_owned(),
            name: row.name.clone(),
            lang: row.lang.clone(),
            kind,
            nsfw: row.nsfw,
            version: row.version.clone(),
            icon: row.icon.clone(),
        };
        let man: serde_json::Value = serde_json::from_str(&manifest.clone().unwrap_or_default()).unwrap_or_default();
        let s: Arc<dyn Source> = match format.as_str() {
            "stremio" => {
                let streams = self
                    .db
                    .installed()
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .filter(|r| r.format == "stremio" && r.id != id)
                    .filter_map(|r| self.db.extension_code(&r.id).ok().flatten())
                    .filter(|(_, _, m)| m.as_deref().is_some_and(|m| m.contains("\"stream\"")))
                    .map(|(_, code, _)| code)
                    .collect();
                Arc::new(StremioSource::new(info(MediaKind::Anime), code, man, streams))
            }
            "aniyomi" => {
                let sid = man["sid"].as_str().ok_or("source record is damaged; reinstall it")?.to_owned();
                let pkg = man["pkg"].as_str().ok_or("source record is damaged; reinstall it")?.to_owned();
                Arc::new(AniyomiSource::new(self.engine.clone(), info(MediaKind::Anime), pkg, sid))
            }
            "apk" => {
                let sid = man["sid"].as_str().ok_or("source record is damaged; reinstall it")?.to_owned();
                Arc::new(ApkSource::new(self.engine.clone(), info(MediaKind::Manga), sid))
            }
            "sora" => Arc::new(SoraSource::new(&man, &code, NetPolicy::app(), self.prefs_of(id))?),
            _ => {
                let list = MangayomiSource::load(&code, NetPolicy::app(), self.prefs_of(id)).await?;
                Arc::new(list.into_iter().find(|s| s.info().id == id).ok_or("source no longer in its script")?)
            }
        };
        self.cache.lock().unwrap().insert(id.to_owned(), s.clone());
        Ok(s)
    }

    /// mpv: the saved path, next to the app, then PATH.
    pub fn find_mpv(&self) -> Option<PathBuf> {
        if let Ok(Some(p)) = self.db.get("mpv_path") {
            let p = PathBuf::from(p);
            if p.is_file() {
                return Some(p);
            }
        }
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|d| d.join("mpv.exe")).find(|c| c.is_file())
    }

    /// Plays a stream in mpv (torrents go through Koma's own streaming server first).
    pub async fn play(&self, mut v: Video, title: &str) -> Result<(), String> {
        let mpv = self.find_mpv().ok_or("mpv wasn't found. Install it (scoop install mpv)")?;
        if v.url.starts_with("magnet:") {
            v.url = self.torrents.open(&v.url).await?;
        }
        let mut c = std::process::Command::new(mpv);
        c.arg(format!("--force-media-title={title}")).arg("--force-window=yes");
        if !v.headers.is_empty() {
            let h: Vec<String> = v.headers.iter().map(|(k, val)| format!("{k}: {val}").replace(',', "\\,")).collect();
            c.arg(format!("--http-header-fields={}", h.join(",")));
        }
        for s in &v.subtitles {
            c.arg(format!("--sub-file={}", s.url));
        }
        c.arg("--").arg(&v.url);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(0x08000000);
        }
        c.spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
}
