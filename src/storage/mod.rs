pub mod mock_store;
pub mod wal;
pub mod snapshot;

pub use mock_store::MockStore;

use std::time::Duration;
use crate::common::StorageError;
use crate::script::{Trigger, TriggerLog};

/// 存储层核心接口
pub trait KvStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, StorageError>;
    fn set(&self, key: &str, val: Vec<u8>, ttl: Option<Duration>) -> Result<(), StorageError>;
    fn del(&self, key: &str) -> Result<u64, StorageError>;
    fn exists(&self, key: &str) -> Result<bool, StorageError>;
    fn expire(&self, key: &str, ttl: Duration) -> Result<bool, StorageError>;
    fn ttl(&self, key: &str) -> Result<i64, StorageError>;
    fn incr(&self, key: &str) -> Result<i64, StorageError>;
    fn incrby(&self, key: &str, delta: i64) -> Result<i64, StorageError>;
    fn db_size(&self) -> usize;
    fn flush_all(&self) -> Result<(), StorageError>;
    fn memory_usage(&self) -> usize;
    fn list_keys(&self) -> Vec<String>;

    // ── 触发器持久化接口 ──
    fn save_triggers(&self, triggers: &[Trigger]) -> Result<(), StorageError>;
    fn load_triggers(&self) -> Result<Vec<Trigger>, StorageError>;
    fn save_trigger_logs(&self, logs: &[TriggerLog]) -> Result<(), StorageError>;
    fn load_trigger_logs(&self) -> Result<Vec<TriggerLog>, StorageError>;
}