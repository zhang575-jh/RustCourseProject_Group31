use std::sync::Arc;
use std::time::Instant;

use dashmap::DashMap;
use tracing::{debug, info, warn};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::common::{ConnectionError, MAX_CONNECTIONS};

/// 单个连接的注册信息（轻量副本，不持有 TcpStream）
#[derive(Debug, Clone)]
pub struct ConnRecord {
    pub id: String,
    pub peer_addr: String,
    pub registered_at: Instant,
    pub cmd_count: u64,           // ✅ 新增：命令计数
    pub last_cmd: Option<String>, // ✅ 新增：最后命令
}

/// 并发安全的连接管理器（使用 DashMap 避免全局锁竞争）
#[derive(Clone)]
pub struct ConnectionManager {
    conns: Arc<DashMap<String, ConnRecord>>,
    max_connections: Arc<AtomicUsize>,
}

impl ConnectionManager {
    pub fn new(max_connections: usize) -> Self {
        Self {
            conns: Arc::new(DashMap::new()),
            max_connections: Arc::new(AtomicUsize::new(max_connections)),
        }
    }

    /// 更新最大连接数（动态生效）
    pub fn update_max_connections(&self, new_max: usize) {
        let old = self.max_connections.swap(new_max, Ordering::SeqCst);
        info!(
            old = old,
            new = new_max,
            "最大连接数已更新"
        );
        // 如果新值小于当前连接数，不强制断开，但拒绝新连接
        let current = self.conns.len();
        if current > new_max {
            warn!(
                current = current,
                new_max = new_max,
                "当前连接数已超过新限制，建议清理闲置连接"
            );
        }
    }

    /// 注册新连接。超过最大连接数时返回错误。
    pub fn register(&self, id: &str, peer_addr: &str) -> Result<(), ConnectionError> {
        let max = self.max_connections.load(Ordering::SeqCst);
        if self.conns.len() >= max {
            warn!(
                current = self.conns.len(),
                max = max,
                "已达最大连接数，拒绝新连接"
            );
            return Err(ConnectionError::MaxConnectionsReached(max));
        }
        self.conns.insert(
            id.to_string(),
            ConnRecord {
                id: id.to_string(),
                peer_addr: peer_addr.to_string(),
                registered_at: Instant::now(),
                cmd_count: 0,           // ✅ 初始化
                last_cmd: None,         // ✅ 初始化
            },
        );
        debug!(conn_id = id, peer = peer_addr, "连接已注册");
        info!(total = self.conns.len(), "当前活跃连接数");
        Ok(())
    }

    /// 更新连接统计信息（命令数、最后命令）
    pub fn update_stats(&self, id: &str, cmd_name: &str) {
        if let Some(mut record) = self.conns.get_mut(id) {
            record.cmd_count += 1;
            record.last_cmd = Some(cmd_name.to_string());
            debug!(
                conn_id = id,
                cmd = cmd_name,
                total = record.cmd_count,
                "连接统计已更新"
            );
        } else {
            debug!(conn_id = id, "连接不存在，无法更新统计");
        }
    }

    /// 注销连接，释放连接槽位。
    pub fn deregister(&self, id: &str) {
        if self.conns.remove(id).is_some() {
            debug!(conn_id = id, "连接已注销");
            info!(total = self.conns.len(), "当前活跃连接数");
        }
    }

    /// 获取当前活跃连接数。
    pub fn connection_count(&self) -> usize {
        self.conns.len()
    }

    /// 列出所有注册连接的记录（用于可观测接口）。
    pub fn list_connections(&self) -> Vec<ConnRecord> {
        self.conns.iter().map(|r| r.value().clone()).collect()
    }
}

impl Default for ConnectionManager {
    fn default() -> Self {
        Self::new(MAX_CONNECTIONS)
    }
}