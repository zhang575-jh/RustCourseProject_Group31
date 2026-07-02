use std::fs::{self, File};
use std::io::{BufWriter, Write, BufReader, Read};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serde::{Serialize, Deserialize};
use tracing::{info, warn, debug};

use crate::storage::KvStore;

/// 快照数据格式
#[derive(Debug, Serialize, Deserialize)]
struct SnapshotEntry {
    key: String,
    value: Vec<u8>,
    ttl_remaining_secs: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
struct SnapshotData {
    version: u32,
    timestamp: u64,
    entries: Vec<SnapshotEntry>,
}

/// 快照管理器
#[allow(dead_code)]
pub struct SnapshotManager {
    snapshot_dir: PathBuf,
    last_snapshot: Arc<Mutex<Option<std::time::Instant>>>,
}

impl SnapshotManager {
    pub fn new(dir: &str) -> Result<Self, std::io::Error> {
        let snapshot_dir = PathBuf::from(dir);
        fs::create_dir_all(&snapshot_dir)?;

        Ok(Self {
            snapshot_dir,
            last_snapshot: Arc::new(Mutex::new(None)),
        })
    }

    pub fn save_snapshot(&self, store: &dyn KvStore) -> Result<PathBuf, std::io::Error> {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let filename = format!("snapshot_{}.json", timestamp);
        let filepath = self.snapshot_dir.join(&filename);

        let file = File::create(&filepath)?;
        let mut writer = BufWriter::new(file);

        // 获取所有键
        let keys = store.list_keys();
        let mut entries = Vec::new();

        for key in &keys {
            if let Ok(Some(value)) = store.get(key) {
                let ttl = store.ttl(key).unwrap_or(-2);
                let ttl_remaining = if ttl > 0 { Some(ttl) } else { None };
            
                entries.push(SnapshotEntry {
                    key: key.clone(),
                    value,
                    ttl_remaining_secs: ttl_remaining,
                });
            }
        }

        let snapshot = SnapshotData {
            version: 1,
            timestamp,
            entries,
        };

        let json = serde_json::to_string(&snapshot)?;
        writer.write_all(json.as_bytes())?;
        writer.flush()?;

        *self.last_snapshot.lock() = Some(std::time::Instant::now());

        info!(path = %filepath.display(), keys = keys.len(), "快照已保存");
        Ok(filepath)
    }

    pub fn load_latest_snapshot(&self, store: &dyn KvStore) -> Result<u64, std::io::Error> {
        let snapshot_files = self.list_snapshots();
        if snapshot_files.is_empty() {
            info!("没有快照文件，跳过恢复");
            return Ok(0);
        }

        let latest = &snapshot_files[snapshot_files.len() - 1];
        let file = File::open(latest)?;
        let mut reader = BufReader::new(file);
        let mut json = String::new();
        reader.read_to_string(&mut json)?;

        let snapshot: SnapshotData = serde_json::from_str(&json)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let mut recovered = 0u64;

        for entry in &snapshot.entries {
            let ttl = entry.ttl_remaining_secs.and_then(|s| {
                if s >= 0 {
                    Some(Duration::from_secs(s as u64))
                } else {
                    None
                }
            });
            if store.set(&entry.key, entry.value.clone(), ttl).is_ok() {
                recovered += 1;
            }
        }

        info!(count = recovered, "快照恢复完成");
        Ok(recovered)
    }

    fn list_snapshots(&self) -> Vec<PathBuf> {
        let mut files: Vec<_> = fs::read_dir(&self.snapshot_dir)
            .map(|entries| {
                entries
                    .filter_map(|e| e.ok())
                    .filter(|e| {
                        e.file_name()
                            .to_string_lossy()
                            .starts_with("snapshot_")
                    })
                    .map(|e| e.path())
                    .collect()
            })
            .unwrap_or_default();

        files.sort();
        files
    }

    pub fn clean_old_snapshots(&self, keep: usize) {
        let mut files = self.list_snapshots();
        if files.len() <= keep {
            return;
        }

        while files.len() > keep {
            if let Some(file) = files.first() {
                if let Err(e) = fs::remove_file(file) {
                    warn!(path = %file.display(), error = %e, "删除旧快照失败");
                } else {
                    debug!(path = %file.display(), "已删除旧快照");
                }
                files.remove(0);
            }
        }
    }

    #[allow(dead_code)]
    pub fn dir_size(&self) -> u64 {
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(&self.snapshot_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    total += meta.len();
                }
            }
        }
        total
    }
}