use std::sync::Arc;

use axum::{
    Router,
    routing::{get, post, put, patch},
    middleware as axum_middleware,
};
use parking_lot::RwLock;
use tokio::net::TcpListener;
use tower_http::cors::{CorsLayer, Any};
use tower_http::services::ServeDir;
use tracing::info;

use crate::script::TriggerEngine;
use crate::storage::KvStore;
use crate::tcp::manager::ConnectionManager;
use crate::tcp::pubsub::PubSub;
use crate::web::auth::AuthState;
use crate::web::routes;
use crate::web::middleware::{
    logging_middleware,
    rate_limit_middleware,
    auth_middleware,
    slow_query_middleware,
};
use crate::common::SLOW_QUERY_THRESHOLD_MS;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DynamicConfig {
    pub max_connections: usize,
    pub rate_limit_enabled: bool,
    pub rate_limit_capacity: u64,
    pub rate_limit_refill_rate: u64,
    pub log_level: String,
    pub slow_query_threshold_ms: u64,
    pub max_key_size: usize,
    pub max_value_size: usize,
    pub enable_triggers: bool,
    pub trigger_timeout_secs: u64,
}

impl Default for DynamicConfig {
    fn default() -> Self {
        Self {
            max_connections: 1000,
            rate_limit_enabled: true,
            rate_limit_capacity: 200,
            rate_limit_refill_rate: 100,
            log_level: "info".to_string(),
            slow_query_threshold_ms: SLOW_QUERY_THRESHOLD_MS as u64,
            max_key_size: 1024,
            max_value_size: 1048576,
            enable_triggers: true,
            trigger_timeout_secs: 5,
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct SlowQueryRecord {
    pub timestamp: u64,
    pub command: String,
    pub duration_ms: u64,
    pub client: String,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AuditRecord {
    pub timestamp: u64,
    pub username: String,
    pub role: String,
    pub action: String,
    pub detail: String,
    pub ip: String,
}

pub struct WebServer {
    port: u16,
    app_state: Arc<AppState>,
}

impl WebServer {
    pub fn new(
        port: u16,
        store: Arc<dyn KvStore>,
        pubsub: Arc<PubSub>,
        manager: Arc<ConnectionManager>,
        trigger_engine: Arc<TriggerEngine>,
    ) -> Self {
        let auth_state = Arc::new(AuthState::new());
        let app_state = Arc::new(AppState {
            store,
            pubsub,
            manager,
            auth_state,
            trigger_engine,
            slow_queries: RwLock::new(Vec::new()),
            audit_logs: RwLock::new(Vec::new()),
            dynamic_config: RwLock::new(DynamicConfig::default()),
            rate_limiter: RwLock::new(crate::web::middleware::create_rate_limiter(
                200, 100
            )),
            start_time: std::time::Instant::now(),
        });

        Self { port, app_state }
    }

    pub fn get_app_state(&self) -> Arc<AppState> {
        Arc::clone(&self.app_state)
    }

    pub async fn run(self) -> std::io::Result<()> {
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods(Any)
            .allow_headers(Any);

        let router = build_router(Arc::clone(&self.app_state), cors);
        let addr = format!("0.0.0.0:{}", self.port);
        let listener = TcpListener::bind(&addr).await?;

        info!(addr = %addr, "Web 管理后台已启动");
        info!("访问 http://localhost:{}", self.port);

        axum::serve(listener, router).await?;
        Ok(())
    }
}

fn build_router(state: Arc<AppState>, cors: CorsLayer) -> Router {
    Router::new()
        // 认证
        .route("/api/login", post(routes::login))
        // 统计和监控
        .route("/api/stats", get(routes::get_stats))
        .route("/api/keys", get(routes::list_keys))
        .route("/api/connections", get(routes::list_connections))
        .route("/api/trigger-logs", get(routes::get_trigger_logs))
        .route("/api/slowlog", get(routes::get_slowlog))
        .route("/api/audit", get(routes::get_audit_log))
        // 动态配置
        .route("/api/config", get(routes::get_config))
        .route("/api/config", put(routes::update_config))
        .route("/api/config", patch(routes::patch_config))
        // 用户管理
        .route("/api/users", get(routes::list_users).post(routes::create_user))
        .route("/api/users/manage", post(routes::manage_user))
        .route("/api/users/{username}", get(routes::get_user))
        .route("/api/users/{username}/password", put(routes::change_password))
        // 键操作
        .route("/api/key/{key}", get(routes::get_key))
        .route("/api/key", post(routes::handle_write))
        // 触发器
        .route("/api/triggers", get(routes::list_triggers).post(routes::create_trigger))
        .route("/api/triggers/{id}/toggle", post(routes::toggle_trigger))
        // 中间件和静态文件
        .layer(cors)
        .layer(axum_middleware::from_fn_with_state(state.clone(), auth_middleware))
        .layer(axum_middleware::from_fn_with_state(state.clone(), slow_query_middleware))
        .layer(axum_middleware::from_fn(logging_middleware))
        .layer(axum_middleware::from_fn_with_state(state.clone(), rate_limit_middleware))
        .fallback_service(ServeDir::new("static"))
        .with_state(state)
}

pub struct AppState {
    pub store: Arc<dyn KvStore>,
    pub pubsub: Arc<PubSub>,
    pub manager: Arc<ConnectionManager>,
    pub auth_state: Arc<AuthState>,
    pub trigger_engine: Arc<TriggerEngine>,
    pub slow_queries: RwLock<Vec<SlowQueryRecord>>,
    pub audit_logs: RwLock<Vec<AuditRecord>>,
    pub dynamic_config: RwLock<DynamicConfig>,
    pub rate_limiter: RwLock<Arc<crate::web::middleware::RateLimiter>>,
    pub start_time: std::time::Instant,
}

impl AppState {
    pub fn get_dynamic_config(&self) -> DynamicConfig {
        self.dynamic_config.read().clone()
    }

    pub fn update_dynamic_config(&self, config: DynamicConfig) {
        // 1. 更新触发器超时
        self.trigger_engine.set_timeout(config.trigger_timeout_secs);

        // 2. 更新连接管理器最大连接数
        self.manager.update_max_connections(config.max_connections);

        // 3. 更新限流器
        {
            let mut limiter = self.rate_limiter.write();
            *limiter = Arc::new(crate::web::middleware::RateLimiter::new(
                config.rate_limit_capacity,
                config.rate_limit_refill_rate,
                1,
            ));
        }

        // 4. 更新配置存储
        let mut cfg = self.dynamic_config.write();
        *cfg = config;
    }

    pub fn record_slow_query(&self, command: String, duration_ms: u64, client: String) {
        let record = SlowQueryRecord {
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            command,
            duration_ms,
            client,
        };
        let mut queries = self.slow_queries.write();
        queries.push(record);
        if queries.len() > 1000 {
            let n = queries.len() - 1000;
            queries.drain(0..n);
        }
    }

    pub fn record_audit(&self, username: String, role: String, action: String, detail: String, ip: String) {
        let record = AuditRecord {
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            username,
            role,
            action,
            detail,
            ip,
        };
        let mut logs = self.audit_logs.write();
        logs.push(record);
        if logs.len() > 1000 {
            let n = logs.len() - 1000;
            logs.drain(0..n);
        }
    }
}