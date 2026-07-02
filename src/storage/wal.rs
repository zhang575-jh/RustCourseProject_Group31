use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write, BufReader, BufRead};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tracing::info;

/// WAL 日志条目
#[derive(Debug, Clone)]
pub enum WalEntry {
    Set {
        key: String,
        value: Vec<u8>,
        ttl_secs: Option<u64>,
    },
    Del {
        key: String,
    },
    Expire {
        key: String,
        ttl_secs: u64,
    },
    FlushAll,
}

impl WalEntry {
    #[allow(dead_code)]
    fn serialize(&self) -> String {
        match self {
            WalEntry::Set { key, value, ttl_secs } => {
                let value_str = hex::encode(value);
                match ttl_secs {
                    Some(ttl) => format!("SET|{}|{}|EX|{}\n", key, value_str, ttl),
                    None => format!("SET|{}|{}\n", key, value_str),
                }
            }
            WalEntry::Del { key } => format!("DEL|{}\n", key),
            WalEntry::Expire { key, ttl_secs } => format!("EXPIRE|{}|{}\n", key, ttl_secs),
            WalEntry::FlushAll => "FLUSHALL\n".to_string(),
        }
    }

    #[allow(dead_code)]
    fn deserialize(line: &str) -> Option<Self> {
        let line = line.trim();
        if line.is_empty() {
            return None;
        }

        let parts: Vec<&str> = line.split('|').collect();
        if parts.is_empty() {
            return None;
        }

        match parts[0] {
            "SET" => {
                if parts.len() >= 3 {
                    let key = parts[1].to_string();
                    let value = hex::decode(parts[2]).unwrap_or_default();
                    let ttl = if parts.len() >= 5 && parts[3] == "EX" {
                        parts[4].parse::<u64>().ok()
                    } else {
                        None
                    };
                    Some(WalEntry::Set { key, value, ttl_secs: ttl })
                } else {
                    None
                }
            }
            "DEL" => {
                if parts.len() >= 2 {
                    Some(WalEntry::Del { key: parts[1].to_string() })
                } else {
                    None
                }
            }
            "EXPIRE" => {
                if parts.len() >= 3 {
                    let ttl = parts[2].parse::<u64>().ok()?;
                    Some(WalEntry::Expire { key: parts[1].to_string(), ttl_secs: ttl })
                } else {
                    None
                }
            }
            "FLUSHALL" => Some(WalEntry::FlushAll),
            _ => None,
        }
    }
}

/// WAL 管理器
#[allow(dead_code)]
pub struct Wal {
    #[allow(dead_code)]
    writer: Arc<Mutex<Option<BufWriter<File>>>>,
    wal_path: PathBuf,
}

impl Wal {
    pub fn new(path: &str) -> Result<Self, std::io::Error> {
        let wal_path = PathBuf::from(path);

        if let Some(parent) = wal_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&wal_path)?;

        let writer = BufWriter::new(file);

        info!(path = path, "WAL 日志文件已打开");

        Ok(Self {
            writer: Arc::new(Mutex::new(Some(writer))),
            wal_path,
        })
    }

    #[allow(dead_code)]
    pub fn append(&self, entry: WalEntry) -> Result<(), std::io::Error> {
        let line = entry.serialize();
        let mut writer = self.writer.lock();
        if let Some(ref mut w) = *writer {
            w.write_all(line.as_bytes())?;
            w.flush()?;
        }
        Ok(())
    }

    pub fn recover(&self, store: &dyn crate::storage::KvStore) -> Result<u64, std::io::Error> {
        let file = match File::open(&self.wal_path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                info!("WAL 文件不存在，跳过恢复");
                return Ok(0);
            }
            Err(e) => return Err(e),
        };

        let reader = BufReader::new(file);
        let mut recovered = 0u64;

        for line in reader.lines() {
            if let Ok(line) = line {
                if let Some(entry) = WalEntry::deserialize(&line) {
                    match entry {
                        WalEntry::Set { key, value, ttl_secs } => {
                            let ttl = ttl_secs.map(Duration::from_secs);
                            let _ = store.set(&key, value, ttl);
                            recovered += 1;
                        }
                        WalEntry::Del { key } => {
                            let _ = store.del(&key);
                            recovered += 1;
                        }
                        WalEntry::Expire { key, ttl_secs } => {
                            let _ = store.expire(&key, Duration::from_secs(ttl_secs));
                            recovered += 1;
                        }
                        WalEntry::FlushAll => {
                            let _ = store.flush_all();
                            recovered += 1;
                        }
                    }
                }
            }
        }

        info!(count = recovered, "WAL 恢复完成");
        Ok(recovered)
    }

    #[allow(dead_code)]
    pub fn size(&self) -> u64 {
        std::fs::metadata(&self.wal_path)
            .map(|m| m.len())
            .unwrap_or(0)
    }
}