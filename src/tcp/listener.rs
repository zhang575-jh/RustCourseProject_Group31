use std::sync::Arc;

use tokio::net::TcpListener as TokioListener;
use tracing::{error, info, warn};

use crate::common::DEFAULT_PORT;
use crate::script::TriggerEngine;
use crate::storage::KvStore;
use crate::tcp::connection::Connection;
use crate::tcp::handler::handle_connection;
use crate::tcp::manager::ConnectionManager;
use crate::tcp::pubsub::PubSub;

pub struct Server {
    addr: String,
    store: Arc<dyn KvStore>,
    pubsub: Arc<PubSub>,
    manager: Arc<ConnectionManager>,
    trigger_engine: Option<Arc<TriggerEngine>>,
    // 慢查询记录器
    slow_query_callback: Option<Arc<dyn Fn(String, u64, String) + Send + Sync>>,
}

impl Server {
    pub fn new(store: Arc<dyn KvStore>) -> Self {
        Self {
            addr: format!("0.0.0.0:{}", DEFAULT_PORT),
            store,
            pubsub: Arc::new(PubSub::new()),
            manager: Arc::new(ConnectionManager::default()),
            trigger_engine: None,
            slow_query_callback: None,
        }
    }

    #[allow(dead_code)]
    pub fn with_addr(mut self, addr: impl Into<String>) -> Self {
        self.addr = addr.into();
        self
    }

    pub fn with_pubsub(mut self, pubsub: Arc<PubSub>) -> Self {
        self.pubsub = pubsub;
        self
    }

    pub fn with_manager(mut self, manager: Arc<ConnectionManager>) -> Self {
        self.manager = manager;
        self
    }

    pub fn with_trigger(mut self, trigger_engine: Arc<TriggerEngine>) -> Self {
        self.trigger_engine = Some(trigger_engine);
        self
    }
    
    pub fn with_slow_query_callback(mut self, callback: Arc<dyn Fn(String, u64, String) + Send + Sync>) -> Self {
        self.slow_query_callback = Some(callback);
        self
    }

    pub async fn run(self) -> std::io::Result<()> {
        let listener = TokioListener::bind(&self.addr).await?;
        info!(addr = %self.addr, "KV 服务已启动，等待连接…");

        let shutdown = tokio::signal::ctrl_c();
        tokio::pin!(shutdown);

        loop {
            tokio::select! {
                accept_result = listener.accept() => {
                    match accept_result {
                        Ok((stream, peer_addr)) => {
                            info!(peer = %peer_addr, "新连接建立");
                            let conn = Connection::new(stream, peer_addr);
                            let store = Arc::clone(&self.store);
                            let pubsub = Arc::clone(&self.pubsub);
                            let manager = Arc::clone(&self.manager);
                            let trigger = self.trigger_engine.clone();
                            let slow_query_cb = self.slow_query_callback.clone();
                            tokio::spawn(async move {
                                handle_connection(conn, store, pubsub, manager, trigger, slow_query_cb).await
                            });
                        }
                        Err(e) => {
                            error!(error = %e, "accept 失败");
                        }
                    }
                }
                _ = &mut shutdown => {
                    info!("收到关闭信号，正在优雅退出…");
                    let active = self.manager.connection_count();
                    if active > 0 {
                        warn!(active = active, "仍有活跃连接，等待最多 5 秒…");
                        tokio::time::sleep(tokio::time::Duration::from_secs(2)).await;
                    }
                    info!("服务已关闭");
                    break;
                }
            }
        }

        Ok(())
    }
}