use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::sync::atomic::{AtomicUsize, Ordering};

use parking_lot::RwLock;
use tracing::{debug, info};
use rand::seq::SliceRandom;

use crate::common::StorageError;
use crate::script::{Trigger, TriggerLog};

// 触发器存储键
const TRIGGERS_STORAGE_KEY: &str = "__internal_triggers__";
const TRIGGER_LOGS_STORAGE_KEY: &str = "__internal_trigger_logs__";

#[derive(Debug)]
struct Entry {
    value: Vec<u8>,
    expire_at: Option<Instant>,
    access_count: AtomicUsize,
}

impl Entry {
    fn new(value: Vec<u8>, ttl: Option<Duration>) -> Self {
        let expire_at = ttl.map(|t| Instant::now() + t);
        Self {
            value,
            expire_at,
            access_count: AtomicUsize::new(0),
        }
    }

    fn is_expired(&self) -> bool {
        if let Some(expire) = self.expire_at {
            Instant::now() >= expire
        } else {
            false
        }
    }
    
    fn record_access(&self) -> usize {
        self.access_count.fetch_add(1, Ordering::Relaxed);
        self.access_count.load(Ordering::Relaxed)
    }
}

pub struct MockStore {
    data: Arc<RwLock<HashMap<String, Entry>>>,
}

impl MockStore {
    pub fn new() -> Self {
        let store = Self {
            data: Arc::new(RwLock::new(HashMap::new())),
        };

        let data = Arc::clone(&store.data);
        tokio::spawn(async move {
            Self::eviction_loop(data).await;
        });

        store
    }

    fn check_expired(&self, key: &str, entry: &Entry) -> bool {
        if entry.is_expired() {
            debug!(key = key, "惰性删除过期键");
            let mut data = self.data.write();
            if let Some(current) = data.get(key) {
                if current.is_expired() {
                    data.remove(key);
                    return true;
                }
            }
        }
        false
    }

    async fn eviction_loop(data: Arc<RwLock<HashMap<String, Entry>>>) {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        loop {
            interval.tick().await;
            Self::evict_expired_keys(&data);
        }
    }

    fn evict_expired_keys(data: &Arc<RwLock<HashMap<String, Entry>>>) {
        let mut data = data.write();

        let sample_size = 20;
        let threshold = 0.25;
        let max_iterations = 16;
        let mut iteration = 0;

        loop {
            let mut expired_count = 0;

            let keys: Vec<String> = data.keys().cloned().collect();
            if keys.is_empty() {
                break;
            }

            let sample_keys: Vec<&String> = if keys.len() <= sample_size {
                keys.iter().collect()
            } else {
                let mut rng = rand::thread_rng();
                keys.choose_multiple(&mut rng, sample_size).collect()
            };

            let sample_count = sample_keys.len();
            for key in sample_keys {
                if let Some(entry) = data.get(key) {
                    if entry.is_expired() {
                        data.remove(key);
                        expired_count += 1;
                    }
                }
            }

            iteration += 1;

            if sample_count == 0
                || (expired_count as f64 / sample_count as f64) < threshold
                || iteration >= max_iterations
            {
                break;
            }
        }
    }

    // ── 触发器持久化实现 ──

    pub fn save_triggers_impl(&self, triggers: &[Trigger]) -> Result<(), StorageError> {
        let data = serde_json::to_vec(triggers)
            .map_err(|e| StorageError::Internal(format!("序列化触发器失败: {}", e)))?;
        
        let entry = Entry::new(data, None);
        let mut store = self.data.write();
        store.insert(TRIGGERS_STORAGE_KEY.to_string(), entry);
        debug!("已保存 {} 个触发器", triggers.len());
        Ok(())
    }

    pub fn load_triggers_impl(&self) -> Result<Vec<Trigger>, StorageError> {
        let store = self.data.read();
        if let Some(entry) = store.get(TRIGGERS_STORAGE_KEY) {
            if entry.is_expired() {
                return Ok(Vec::new());
            }
            let triggers: Vec<Trigger> = serde_json::from_slice(&entry.value)
                .map_err(|e| StorageError::Internal(format!("反序列化触发器失败: {}", e)))?;
            debug!("已加载 {} 个触发器", triggers.len());
            Ok(triggers)
        } else {
            Ok(Vec::new())
        }
    }

    pub fn save_trigger_logs_impl(&self, logs: &[TriggerLog]) -> Result<(), StorageError> {
        let data = serde_json::to_vec(logs)
            .map_err(|e| StorageError::Internal(format!("序列化触发器日志失败: {}", e)))?;
        
        let entry = Entry::new(data, None);
        let mut store = self.data.write();
        store.insert(TRIGGER_LOGS_STORAGE_KEY.to_string(), entry);
        debug!("已保存 {} 条触发器日志", logs.len());
        Ok(())
    }

    pub fn load_trigger_logs_impl(&self) -> Result<Vec<TriggerLog>, StorageError> {
        let store = self.data.read();
        if let Some(entry) = store.get(TRIGGER_LOGS_STORAGE_KEY) {
            if entry.is_expired() {
                return Ok(Vec::new());
            }
            let logs: Vec<TriggerLog> = serde_json::from_slice(&entry.value)
                .map_err(|e| StorageError::Internal(format!("反序列化触发器日志失败: {}", e)))?;
            debug!("已加载 {} 条触发器日志", logs.len());
            Ok(logs)
        } else {
            Ok(Vec::new())
        }
    }
}

impl crate::storage::KvStore for MockStore {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError> {
        let data = self.data.read();
        if let Some(entry) = data.get(key) {
            if self.check_expired(key, entry) {
                return Ok(None);
            }
            entry.record_access();
            Ok(Some(entry.value.clone()))
        } else {
            Ok(None)
        }
    }

    fn set(&self, key: &str, val: Vec<u8>, ttl: Option<Duration>) -> Result<(), StorageError> {
        let entry = Entry::new(val, ttl);
        let mut data = self.data.write();
        data.insert(key.to_string(), entry);
        debug!(key = key, "SET 成功");
        Ok(())
    }

    fn del(&self, key: &str) -> Result<u64, StorageError> {
        let mut data = self.data.write();
        if data.remove(key).is_some() {
            Ok(1)
        } else {
            Ok(0)
        }
    }

    fn exists(&self, key: &str) -> Result<bool, StorageError> {
        let data = self.data.read();
        if let Some(entry) = data.get(key) {
            if self.check_expired(key, entry) {
                return Ok(false);
            }
            entry.record_access();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expire(&self, key: &str, ttl: Duration) -> Result<bool, StorageError> {
        let mut data = self.data.write();
        if let Some(entry) = data.get_mut(key) {
            if entry.is_expired() {
                data.remove(key);
                return Ok(false);
            }
            entry.expire_at = Some(Instant::now() + ttl);
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn ttl(&self, key: &str) -> Result<i64, StorageError> {
        let data = self.data.read();
        if let Some(entry) = data.get(key) {
            if entry.is_expired() {
                return Ok(-2);
            }
            entry.record_access();
            match entry.expire_at {
                None => Ok(-1),
                Some(expire) => {
                    let now = Instant::now();
                    if now >= expire {
                        return Ok(-2);
                    }
                    Ok((expire - now).as_secs() as i64)
                }
            }
        } else {
            Ok(-2)
        }
    }

    fn incr(&self, key: &str) -> Result<i64, StorageError> {
        self.incrby(key, 1)
    }

    fn incrby(&self, key: &str, delta: i64) -> Result<i64, StorageError> {
        let mut data = self.data.write();

        if let Some(entry) = data.get_mut(key) {
            if entry.is_expired() {
                entry.value = delta.to_string().into_bytes();
                entry.expire_at = None;
                entry.access_count.store(0, Ordering::Relaxed);
                return Ok(delta);
            }
            
            entry.record_access();

            let val_str = String::from_utf8(entry.value.clone())
                .map_err(|_| StorageError::WrongType {
                    expected: "整数".to_string(),
                    actual: "非UTF-8字节".to_string(),
                })?;
            let val: i64 = val_str.trim().parse().map_err(|_| StorageError::WrongType {
                expected: "整数".to_string(),
                actual: val_str,
            })?;

            let new_val = val
                .checked_add(delta)
                .ok_or(StorageError::Internal("整数溢出".to_string()))?;

            entry.value = new_val.to_string().into_bytes();
            Ok(new_val)
        } else {
            let entry = Entry::new(delta.to_string().into_bytes(), None);
            data.insert(key.to_string(), entry);
            Ok(delta)
        }
    }

    fn db_size(&self) -> usize {
        let data = self.data.read();
        data.values().filter(|e| !e.is_expired()).count()
    }

    fn flush_all(&self) -> Result<(), StorageError> {
        let mut data = self.data.write();
        data.clear();
        info!("数据库已清空");
        Ok(())
    }

    fn memory_usage(&self) -> usize {
        let data = self.data.read();
        data.iter().fold(0, |acc, (k, v)| {
            acc + k.len() + v.value.len() + std::mem::size_of::<Entry>()
        })
    }

    fn list_keys(&self) -> Vec<String> {
        let data = self.data.read();
        data.iter()
            .filter(|(_, entry)| !entry.is_expired())
            .map(|(key, _)| key.clone())
            .collect()
    }

    // ── 触发器持久化接口实现 ──

    fn save_triggers(&self, triggers: &[Trigger]) -> Result<(), StorageError> {
        self.save_triggers_impl(triggers)
    }

    fn load_triggers(&self) -> Result<Vec<Trigger>, StorageError> {
        self.load_triggers_impl()
    }

    fn save_trigger_logs(&self, logs: &[TriggerLog]) -> Result<(), StorageError> {
        self.save_trigger_logs_impl(logs)
    }

    fn load_trigger_logs(&self) -> Result<Vec<TriggerLog>, StorageError> {
        self.load_trigger_logs_impl()
    }
}

impl Default for MockStore {
    fn default() -> Self {
        Self::new()
    }
}