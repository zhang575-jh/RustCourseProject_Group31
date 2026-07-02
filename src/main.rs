mod common;
mod protocol;
mod script;
mod storage;
mod tcp;
mod web;

use std::sync::Arc;

use script::TriggerEngine;
use storage::MockStore;
use storage::wal::Wal;
use storage::snapshot::SnapshotManager;
use tcp::Server;
use web::WebServer;
use tracing::info;
use tracing_subscriber;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    // 初始化日志
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    info!("正在初始化存储引擎…");

    // 创建存储引擎
    let store: Arc<dyn storage::KvStore> = Arc::new(MockStore::new());

    // 初始化快照管理器
    let snapshot_manager = SnapshotManager::new("data/snapshots")
        .expect("创建快照目录失败");

    // 初始化 WAL
    let wal = Wal::new("data/wal.log")
        .expect("创建 WAL 文件失败");

    // 1. 先从快照恢复数据
    match snapshot_manager.load_latest_snapshot(store.as_ref()) {
        Ok(count) => {
            if count > 0 {
                info!(count = count, "从快照恢复数据成功");
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "快照恢复失败，继续启动");
        }
    }

    // 2. 从 WAL 恢复快照之后的操作
    match wal.recover(store.as_ref()) {
        Ok(count) => {
            if count > 0 {
                info!(count = count, "从 WAL 恢复操作成功");
            }
        }
        Err(e) => {
            tracing::warn!(error = %e, "WAL 恢复失败，继续启动");
        }
    }

    info!("存储引擎就绪");

    // 公共组件
    let pubsub = Arc::new(tcp::pubsub::PubSub::new());
    let manager = Arc::new(tcp::manager::ConnectionManager::default());
    let trigger_engine = Arc::new(TriggerEngine::new());

    // 3. 从存储恢复触发器和日志
    trigger_engine.restore(store.as_ref());

    info!("脚本触发引擎已就绪，共 {} 个触发器", trigger_engine.trigger_count());

    // 创建 AppState 用于 Web 服务器
    let web_store = Arc::clone(&store);
    let web_pubsub = Arc::clone(&pubsub);
    let web_manager = Arc::clone(&manager);
    let web_trigger = Arc::clone(&trigger_engine);
    
    // 创建 Web 服务器
    let web_server = WebServer::new(8080, web_store, web_pubsub, web_manager, web_trigger);
    
    // 获取 AppState 的引用用于慢查询回调
    let app_state = web_server.get_app_state();
    
    // 创建慢查询回调函数
    let slow_query_callback = {
        let state = Arc::clone(&app_state);
        Arc::new(move |cmd: String, duration_ms: u64, client: String| {
            state.record_slow_query(cmd, duration_ms, client);
        })
    };

    // 后台任务：定期保存快照
    let snapshot_store = Arc::clone(&store);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(60));
        loop {
            interval.tick().await;
            match snapshot_manager.save_snapshot(snapshot_store.as_ref()) {
                Ok(path) => info!(path = %path.display(), "自动快照已保存"),
                Err(e) => tracing::error!(error = %e, "自动快照保存失败"),
            }
            snapshot_manager.clean_old_snapshots(5);
        }
    });

    // 后台任务：定期持久化触发器（每30秒）
    let trigger_store = Arc::clone(&store);
    let trigger_engine_clone = Arc::clone(&trigger_engine);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tokio::time::Duration::from_secs(30));
        loop {
            interval.tick().await;
            trigger_engine_clone.persist(trigger_store.as_ref());
        }
    });

    // TCP 服务
    let tcp_store = Arc::clone(&store);
    let tcp_pubsub = Arc::clone(&pubsub);
    let tcp_manager = Arc::clone(&manager);
    let tcp_trigger = Arc::clone(&trigger_engine);

    let tcp_server = Server::new(tcp_store)
        .with_pubsub(tcp_pubsub)
        .with_manager(tcp_manager)
        .with_trigger(tcp_trigger)
        .with_slow_query_callback(slow_query_callback);

    info!("TCP 服务启动在 6379 端口");
    info!("Web 管理后台启动在 8080 端口");

    // 并行运行
    tokio::select! {
        result = tcp_server.run() => {
            // 服务退出前持久化触发器
            trigger_engine.persist(store.as_ref());
            info!("已保存触发器数据");
            if let Err(e) = result {
                tracing::error!(error = %e, "TCP 服务异常退出");
            }
        }
        result = web_server.run() => {
            // 服务退出前持久化触发器
            trigger_engine.persist(store.as_ref());
            info!("已保存触发器数据");
            if let Err(e) = result {
                tracing::error!(error = %e, "Web 服务异常退出");
            }
        }
    }

    Ok(())
}