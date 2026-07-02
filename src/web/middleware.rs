use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::{
    extract::{Request, State},
    http::{header, StatusCode, Method},
    middleware::Next,
    response::Response,
};
use dashmap::DashMap;
use tracing::{info, debug, warn};

// ==================== 令牌桶限流器 ====================
pub struct RateLimiter {
    buckets: DashMap<String, (AtomicU64, AtomicU64)>,
    capacity: u64,
    refill_rate: u64,
    refill_interval: u64,
}

impl RateLimiter {
    pub fn new(capacity: u64, refill_rate: u64, refill_interval: u64) -> Self {
        Self {
            buckets: DashMap::new(),
            capacity,
            refill_rate,
            refill_interval: refill_interval.max(1),
        }
    }

    pub fn check(&self, key: &str) -> (bool, u64) {
        let now = now_secs();

        let entry = self.buckets
            .entry(key.to_string())
            .or_insert_with(|| (AtomicU64::new(self.capacity), AtomicU64::new(now)));

        let (tokens, last_refill) = &*entry;
        let last = last_refill.load(Ordering::Relaxed);
        let elapsed_secs = now.saturating_sub(last);

        if elapsed_secs >= self.refill_interval {
            let refill_amount = (elapsed_secs / self.refill_interval) * self.refill_rate;
            let current = tokens.load(Ordering::Relaxed);
            let new_tokens = (current.saturating_add(refill_amount)).min(self.capacity);
            tokens.store(new_tokens, Ordering::Relaxed);
            last_refill.store(now, Ordering::Relaxed);
        }

        let current = tokens.load(Ordering::Relaxed);
        if current > 0 {
            tokens.store(current - 1, Ordering::Relaxed);
            (true, current - 1)
        } else {
            (false, 0)
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// ==================== 创建限流器的工厂函数 ====================
pub fn create_rate_limiter(capacity: u64, refill_rate: u64) -> Arc<RateLimiter> {
    Arc::new(RateLimiter::new(capacity, refill_rate, 1))
}

// ==================== 日志中间件 ====================
pub async fn logging_middleware(
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let method = request.method().to_string();
    let uri = request.uri().to_string();

    debug!(method = %method, uri = %uri, "收到 HTTP 请求");

    let response = next.run(request).await;

    let status = response.status();
    info!(method = %method, uri = %uri, status = %status, "HTTP 请求完成");

    Ok(response)
}

// ==================== 限流中间件（从 AppState 动态读取限流器） ====================
pub async fn rate_limit_middleware(
    State(state): State<Arc<crate::web::server::AppState>>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let path = request.uri().path().to_string();

    // 静态文件和登录不限流
    if path.starts_with("/static") || path == "/api/login" || path == "/health" {
        return Ok(next.run(request).await);
    }

    // 获取客户端标识
    let client_ip = request
        .headers()
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("direct")
        .to_string();

    let rate_key = format!("{}:{}", client_ip, path);

    // 从 AppState 动态读取当前限流器
    let limiter = state.rate_limiter.read().clone();
    let (allowed, remaining) = limiter.check(&rate_key);

    if !allowed {
        warn!(
            client = %client_ip,
            path = %path,
            "请求被限流"
        );
        return Err(StatusCode::TOO_MANY_REQUESTS);
    }

    debug!(
        client = %client_ip,
        path = %path,
        remaining = remaining,
        "限流检查通过"
    );

    Ok(next.run(request).await)
}

// ==================== JWT 认证中间件 ====================
pub async fn auth_middleware(
    State(state): State<Arc<crate::web::server::AppState>>,
    mut request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    if request.method() == Method::OPTIONS {
        return Ok(next.run(request).await);
    }

    let path = request.uri().path();

    let public_paths = ["/api/login", "/health"];
    if public_paths.contains(&path) || !path.starts_with("/api/") {
        return Ok(next.run(request).await);
    }

    let auth_header = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());

    let token = match auth_header {
        Some(header_value) => {
            if let Some(stripped) = header_value.strip_prefix("Bearer ") {
                stripped.to_string()
            } else {
                info!("Authorization 头格式错误");
                return Err(StatusCode::UNAUTHORIZED);
            }
        }
        None => {
            info!("请求缺少 Authorization 头");
            return Err(StatusCode::UNAUTHORIZED);
        }
    };

    match state.auth_state.validate_token(&token) {
        Some(claims) => {
            debug!(username = %claims.username, role = %claims.role, "JWT 验证成功");

            let ip = request
                .headers()
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("unknown")
                .to_string();

            state.record_audit(
                claims.username.clone(),
                claims.role.clone(),
                format!("{} {}", request.method(), request.uri().path()),
                String::new(),
                ip,
            );

            request.extensions_mut().insert(claims);
            Ok(next.run(request).await)
        }
        None => {
            info!("JWT 验证失败");
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

// ==================== 慢查询中间件 ====================
pub async fn slow_query_middleware(
    State(state): State<Arc<crate::web::server::AppState>>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let method = request.method().to_string();
    let uri = request.uri().to_string();
    let start = std::time::Instant::now();

    let response = next.run(request).await;

    let elapsed_ms = start.elapsed().as_millis() as u64;

    // 从动态配置读取慢查询阈值
    let config = state.get_dynamic_config();
    if elapsed_ms >= config.slow_query_threshold_ms {
        state.record_slow_query(
            format!("{} {}", method, uri),
            elapsed_ms,
            "web".to_string(),
        );
    }

    Ok(response)
}