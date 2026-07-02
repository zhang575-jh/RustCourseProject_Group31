use std::sync::Arc;
use std::time::Duration;

use axum::{
    extract::{State, Path},
    http::StatusCode,
    response::Json,
    Extension,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tracing::info;

use crate::script::{KvEvent, Trigger};
use crate::web::server::AppState;
use crate::web::auth::Claims;

// ── 请求/响应类型 ──

#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

#[derive(Debug, Deserialize)]
pub struct WriteRequest {
    pub action: String,
    pub key: Option<String>,
    pub value: Option<String>,
    pub ttl: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct StatsResponse {
    pub key_count: usize,
    pub connection_count: usize,
    pub channel_count: usize,
    pub memory_usage_bytes: usize,
    pub memory_usage_mb: f64,
    pub uptime_seconds: u64,
    pub slow_query_count: u64,
}

#[derive(Debug, Serialize)]
pub struct ConnectionInfo {
    pub id: String,
    pub peer_addr: String,
    pub connected_duration_secs: u64,
    pub cmd_count: u64,
    pub last_cmd: Option<String>,
}

// ── 路由处理函数 ──

/// 用户登录
pub async fn login(
    State(state): State<Arc<AppState>>,
    Json(req): Json<LoginRequest>,
) -> Result<Json<Value>, StatusCode> {
    match state.auth_state.authenticate(&req.username, &req.password) {
        Some(token) => {
            let users = state.auth_state.users.read();
            let user = users.get(&req.username).unwrap();

            info!(username = %req.username, "用户登录成功");

            state.record_audit(
                user.username.clone(),
                user.role.clone(),
                "LOGIN".to_string(),
                String::new(),
                "web".to_string(),
            );

            Ok(Json(json!({
                "success": true,
                "data": {
                    "token": token,
                    "username": user.username,
                    "role": user.role,
                }
            })))
        }
        None => Ok(Json(json!({
            "success": false,
            "error": "用户名或密码错误"
        }))),
    }
}

/// 获取系统统计信息
pub async fn get_stats(State(state): State<Arc<AppState>>) -> Json<Value> {
    let slow_count = state.slow_queries.read().len() as u64;

    let stats = StatsResponse {
        key_count: state.store.db_size(),
        connection_count: state.manager.connection_count(),
        channel_count: state.pubsub.channel_count(),
        memory_usage_bytes: state.store.memory_usage(),
        memory_usage_mb: state.store.memory_usage() as f64 / 1024.0 / 1024.0,
        uptime_seconds: state.start_time.elapsed().as_secs(),
        slow_query_count: slow_count,
    };

    Json(json!({
        "success": true,
        "data": stats,
    }))
}

/// 列出所有键
pub async fn list_keys(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let keys = state.store.list_keys();

    let key_list: Vec<Value> = keys.into_iter().map(|key| {
        let value = state.store.get(&key).ok().flatten();
        let value_str = value
            .map(|v| String::from_utf8(v).unwrap_or_else(|_| "[二进制数据]".to_string()))
            .unwrap_or_else(|| "(nil)".to_string());
        let ttl = state.store.ttl(&key).unwrap_or(-2);

        json!({
            "key": key,
            "value": value_str,
            "ttl": ttl,
        })
    }).collect();

    let total = key_list.len();

    Json(json!({
        "success": true,
        "data": {
            "keys": key_list,
            "total": total,
        }
    }))
}

/// 获取指定键的值
pub async fn get_key(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> Json<Value> {
    match state.store.get(&key) {
        Ok(Some(value)) => {
            let value_str =
                String::from_utf8(value).unwrap_or_else(|_| "二进制数据".to_string());
            let ttl = state.store.ttl(&key).unwrap_or(-2);

            Json(json!({
                "success": true,
                "data": {
                    "key": key,
                    "value": value_str,
                    "ttl": ttl,
                    "exists": true,
                }
            }))
        }
        Ok(None) => Json(json!({
            "success": true,
            "data": {
                "key": key,
                "value": null,
                "ttl": -2,
                "exists": false,
            }
        })),
        Err(e) => Json(json!({
            "success": false,
            "error": e.to_string(),
        })),
    }
}

/// 统一写操作处理
pub async fn handle_write(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(req): Json<WriteRequest>,
) -> Json<Value> {
    let action = req.action.as_str();
    
    let key = match &req.key {
        Some(k) if !k.is_empty() => k.clone(),
        _ => {
            return Json(json!({
                "success": false,
                "error": "缺少 key 参数"
            }));
        }
    };

    // ✅ 修复：admin 和 user 可以写入，readonly 不能写入
    if claims.role == "readonly" {
        state.record_audit(
            claims.username.clone(),
            claims.role.clone(),
            format!("{}_DENIED", action.to_uppercase()),
            format!("尝试{}键: {}", action, key),
            "web".to_string(),
        );
        return Json(json!({
            "success": false,
            "error": "权限不足，只读用户不能写入"
        }));
    }

    match action {
        "delete" => {
            match state.store.del(&key) {
                Ok(deleted) => {
                    if deleted > 0 {
                        state.trigger_engine.fire_event(KvEvent::Delete { key: key.clone() });
                    }
                    state.record_audit(
                        claims.username.clone(),
                        claims.role.clone(),
                        "DEL_KEY".to_string(),
                        format!("key: {}, deleted: {}", key, deleted > 0),
                        "web".to_string(),
                    );
                    info!(key = %key, "通过 API 删除键");
                    Json(json!({"success": true, "data": {"deleted": deleted > 0}}))
                }
                Err(e) => Json(json!({"success": false, "error": e.to_string()})),
            }
        }
        "edit" | "add" => {
            let value = req.value.unwrap_or_default();
            let ttl = req.ttl.and_then(|t| {
                if t > 0 {
                    Some(Duration::from_secs(t as u64))
                } else {
                    None
                }
            });

            match state.store.set(&key, value.clone().into_bytes(), ttl) {
                Ok(()) => {
                    state.trigger_engine.fire_event(KvEvent::Set {
                        key: key.clone(),
                        value: value.clone(),
                    });
                    let audit_action = if action == "add" { "SET_KEY" } else { "EDIT_KEY" };
                    state.record_audit(
                        claims.username.clone(),
                        claims.role.clone(),
                        audit_action.to_string(),
                        format!("key: {}", key),
                        "web".to_string(),
                    );
                    Json(json!({"success": true, "data": {"key": key, "message": "OK"}}))
                }
                Err(e) => Json(json!({"success": false, "error": e.to_string()})),
            }
        }
        _ => Json(json!({"success": false, "error": format!("unknown action: {}", action)})),
    }
}

/// 列出所有连接
pub async fn list_connections(State(state): State<Arc<AppState>>) -> Json<Value> {
    let connections: Vec<ConnectionInfo> = state
        .manager
        .list_connections()
        .into_iter()
        .map(|c| ConnectionInfo {
            id: c.id,
            peer_addr: c.peer_addr,
            connected_duration_secs: c.registered_at.elapsed().as_secs(),
            cmd_count: c.cmd_count,     // ✅ 从 ConnRecord 读取
            last_cmd: c.last_cmd,       // ✅ 从 ConnRecord 读取
        })
        .collect();

    Json(json!({
        "success": true,
        "data": {
            "connections": connections,
            "total": connections.len(),
        }
    }))
}

/// 获取慢查询日志
pub async fn get_slowlog(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let slow_queries = state.slow_queries.read();

    let queries: Vec<Value> = slow_queries
        .iter()
        .rev()
        .take(100)
        .map(|q| {
            json!({
                "timestamp": q.timestamp,
                "command": q.command,
                "duration_ms": q.duration_ms,
                "client": q.client,
            })
        })
        .collect();

    Json(json!({
        "success": true,
        "data": {
            "slow_queries": queries,
            "total": queries.len(),
        }
    }))
}

/// 获取审计日志
pub async fn get_audit_log(
    State(state): State<Arc<AppState>>,
) -> Json<Value> {
    let logs = state.audit_logs.read();

    let log_list: Vec<Value> = logs
        .iter()
        .rev()
        .take(200)
        .map(|l| {
            json!({
                "timestamp": l.timestamp,
                "username": l.username,
                "role": l.role,
                "action": l.action,
                "detail": l.detail,
                "ip": l.ip,
            })
        })
        .collect();

    Json(json!({
        "success": true,
        "data": {
            "logs": log_list,
            "total": log_list.len(),
        }
    }))
}

/// 触发器操作请求体
#[derive(Debug, Deserialize)]
pub struct TriggerRequest {
    pub action: Option<String>,
    pub name: Option<String>,
    pub event_type: Option<String>,
    pub key_pattern: Option<String>,
    pub script: Option<String>,
    pub id: Option<String>,
}

/// 统一触发器写操作
pub async fn create_trigger(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(req): Json<TriggerRequest>,
) -> Json<Value> {
    // ⚠️ 注意：创建触发器目前只允许 admin
    // 这是一个设计决策——触发器属于系统级配置
    if claims.role != "admin" {
        return Json(json!({"success": false, "error": "permission denied: admin only"}));
    }

    let action = req.action.as_deref().unwrap_or("create");

    match action {
        "delete" => {
            let id = match &req.id {
                Some(i) if !i.is_empty() => i.clone(),
                _ => return Json(json!({"success": false, "error": "missing id"})),
            };
            if state.trigger_engine.remove_trigger(&id) {
                state.record_audit(claims.username, claims.role, "DELETE_TRIGGER".to_string(), format!("id: {}", id), "web".to_string());
                Json(json!({"success": true}))
            } else {
                Json(json!({"success": false, "error": format!("trigger {} not found", id)}))
            }
        }
        _ => {
            let name = match &req.name {
                Some(n) if !n.is_empty() => n.clone(),
                _ => return Json(json!({"success": false, "error": "missing name"})),
            };
            let event_type = req.event_type.clone().unwrap_or_default();
            let valid_events = ["on_set", "on_delete", "on_expire", "on_connect"];
            if !valid_events.contains(&event_type.as_str()) {
                return Json(json!({"success": false, "error": format!("invalid event_type: {}", event_type)}));
            }
            let key_pattern = req.key_pattern.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "*".to_string());
            let script = req.script.clone().unwrap_or_default();

            let id = uuid::Uuid::new_v4().to_string();
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs();
            let trigger = Trigger { id: id.clone(), name: name.clone(), event_type, key_pattern, script, enabled: true, created_at: now };

            match state.trigger_engine.add_trigger(trigger) {
                Ok(()) => {
                    state.record_audit(claims.username, claims.role, "CREATE_TRIGGER".to_string(), format!("id: {}, name: {}", id, name), "web".to_string());
                    Json(json!({"success": true, "data": {"id": id}}))
                }
                Err(e) => Json(json!({"success": false, "error": e})),
            }
        }
    }
}

/// 列出所有触发器
pub async fn list_triggers(State(state): State<Arc<AppState>>) -> Json<Value> {
    let triggers = state.trigger_engine.list_triggers();
    let total = triggers.len();
    Json(json!({
        "success": true,
        "data": { "triggers": triggers, "total": total }
    }))
}

/// 切换触发器启用/停用状态
pub async fn toggle_trigger(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Path(id): Path<String>,
) -> Json<Value> {
    // 触发器的启用/停用属于系统配置，只允许 admin
    if claims.role != "admin" {
        return Json(json!({
            "success": false,
            "error": "permission denied: admin only"
        }));
    }

    match state.trigger_engine.toggle_trigger(&id) {
        Ok(enabled) => {
            state.record_audit(
                claims.username,
                claims.role,
                format!("TOGGLE_TRIGGER_{}", if enabled { "ENABLE" } else { "DISABLE" }),
                format!("id: {}, enabled: {}", id, enabled),
                "web".to_string(),
            );
            Json(json!({
                "success": true,
                "data": {
                    "id": id,
                    "enabled": enabled
                }
            }))
        }
        Err(e) => Json(json!({
            "success": false,
            "error": e
        }))
    }
}

/// 获取触发器执行日志
pub async fn get_trigger_logs(State(state): State<Arc<AppState>>) -> Json<Value> {
    let logs = state.trigger_engine.get_logs(100);
    let total = logs.len();
    Json(json!({
        "success": true,
        "data": {
            "logs": logs,
            "total": total,
        }
    }))
}

/// 获取系统配置 - 从动态配置读取，确保前后端联动
pub async fn get_config(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cfg = state.get_dynamic_config();
    Json(json!({
        "success": true,
        "data": {
            "max_connections": cfg.max_connections,
            "idle_timeout_seconds": 300,
            "max_frame_size_mb": 1,
            "slow_query_threshold_ms": cfg.slow_query_threshold_ms,
            "default_port": 6379,
            "web_port": 8080,
            "rate_limit_enabled": cfg.rate_limit_enabled,
            "rate_limit_capacity": cfg.rate_limit_capacity,
            "rate_limit_refill_rate": cfg.rate_limit_refill_rate,
            "log_level": cfg.log_level,
            "max_key_size": cfg.max_key_size,
            "max_value_size": cfg.max_value_size,
            "enable_triggers": cfg.enable_triggers,
            "trigger_timeout_secs": cfg.trigger_timeout_secs,
        }
    }))
}

// ==================== 动态配置 ====================

use crate::web::server::DynamicConfig;

/// PUT /api/config - 完整更新配置
pub async fn update_config(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(new_config): Json<DynamicConfig>,
) -> Result<Json<Value>, StatusCode> {
    if claims.role != "admin" {
        return Ok(Json(json!({"success": false, "error": "permission denied: admin only"})));
    }

    if new_config.max_connections == 0
        || new_config.max_key_size == 0
        || new_config.max_value_size == 0
    {
        return Ok(Json(json!({"success": false, "error": "max_connections, max_key_size, max_value_size must be > 0"})));
    }

    state.update_dynamic_config(new_config.clone());

    info!(
        "动态配置已更新: rate_limit_enabled={}, log_level={}, slow_query_threshold_ms={}",
        new_config.rate_limit_enabled, new_config.log_level, new_config.slow_query_threshold_ms
    );

    state.record_audit(
        claims.username,
        claims.role,
        "UPDATE_CONFIG".to_string(),
        format!("rate_limit_enabled={}, log_level={}, slow_query_threshold_ms={}", 
            new_config.rate_limit_enabled, new_config.log_level, new_config.slow_query_threshold_ms),
        "web".to_string(),
    );

    Ok(Json(json!({"success": true, "data": new_config, "message": "配置已更新"})))
}

/// PATCH /api/config - 部分更新配置
pub async fn patch_config(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(partial): Json<Value>,
) -> Result<Json<Value>, StatusCode> {
    if claims.role != "admin" {
        return Ok(Json(json!({"success": false, "error": "permission denied: admin only"})));
    }

    let mut current = state.get_dynamic_config();

    if let Some(obj) = partial.as_object() {
        if let Some(v) = obj.get("max_connections").and_then(|v| v.as_u64()) {
            current.max_connections = v as usize;
        }
        if let Some(v) = obj.get("rate_limit_enabled").and_then(|v| v.as_bool()) {
            current.rate_limit_enabled = v;
        }
        if let Some(v) = obj.get("rate_limit_capacity").and_then(|v| v.as_u64()) {
            current.rate_limit_capacity = v;
        }
        if let Some(v) = obj.get("rate_limit_refill_rate").and_then(|v| v.as_u64()) {
            current.rate_limit_refill_rate = v;
        }
        if let Some(v) = obj.get("log_level").and_then(|v| v.as_str()) {
            current.log_level = v.to_string();
        }
        if let Some(v) = obj.get("slow_query_threshold_ms").and_then(|v| v.as_u64()) {
            current.slow_query_threshold_ms = v;
        }
        if let Some(v) = obj.get("max_key_size").and_then(|v| v.as_u64()) {
            current.max_key_size = v as usize;
        }
        if let Some(v) = obj.get("max_value_size").and_then(|v| v.as_u64()) {
            current.max_value_size = v as usize;
        }
        if let Some(v) = obj.get("enable_triggers").and_then(|v| v.as_bool()) {
            current.enable_triggers = v;
        }
        if let Some(v) = obj.get("trigger_timeout_secs").and_then(|v| v.as_u64()) {
            current.trigger_timeout_secs = v;
        }
    }

    state.update_dynamic_config(current.clone());
    state.record_audit(claims.username, claims.role, "PATCH_CONFIG".to_string(), String::new(), "web".to_string());

    Ok(Json(json!({"success": true, "data": current, "message": "配置已部分更新"})))
}

// ==================== 用户管理 ====================

use crate::web::auth::{CreateUserRequest, ChangePasswordRequest};

/// GET /api/users - 列出所有用户
pub async fn list_users(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
) -> Json<Value> {
    if claims.role != "admin" {
        return Json(json!({"success": false, "error": "permission denied: admin only"}));
    }

    let users = state.auth_state.list_users();
    Json(json!({"success": true, "data": {"users": users, "total": users.len()}}))
}

/// GET /api/users/:username - 获取单个用户
pub async fn get_user(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Path(username): Path<String>,
) -> Json<Value> {
    if claims.role != "admin" && claims.username != username {
        return Json(json!({"success": false, "error": "permission denied"}));
    }

    match state.auth_state.get_user(&username) {
        Some(user) => Json(json!({"success": true, "data": user})),
        None => Json(json!({"success": false, "error": format!("用户 '{}' 不存在", username)})),
    }
}

/// POST /api/users - 创建新用户
pub async fn create_user(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(req): Json<CreateUserRequest>,
) -> Json<Value> {
    if claims.role != "admin" {
        return Json(json!({"success": false, "error": "permission denied: admin only"}));
    }

    let role = req.role.unwrap_or_else(|| "user".to_string());

    match state.auth_state.create_user(&req.username, &req.password, &role) {
        Ok(user_info) => {
            state.record_audit(
                claims.username,
                claims.role,
                "CREATE_USER".to_string(),
                format!("username: {}, role: {}", req.username, role),
                "web".to_string(),
            );
            Json(json!({"success": true, "data": user_info}))
        }
        Err(e) => Json(json!({"success": false, "error": e})),
    }
}

#[derive(Debug, Deserialize)]
pub struct UserActionRequest {
    pub action: String,
    pub username: String,
    pub role: Option<String>,
}

/// 统一的用户操作（删除用户 / 更新角色）
pub async fn manage_user(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Json(req): Json<UserActionRequest>,
) -> Json<Value> {
    if claims.role != "admin" {
        return Json(json!({"success": false, "error": "permission denied: admin only"}));
    }

    match req.action.as_str() {
        "delete" => {
            if req.username == claims.username {
                return Json(json!({"success": false, "error": "不能删除自己"}));
            }
            match state.auth_state.delete_user(&req.username) {
                Ok(()) => {
                    state.record_audit(claims.username, claims.role, "DELETE_USER".to_string(), format!("username: {}", req.username), "web".to_string());
                    Json(json!({"success": true, "message": "用户已删除"}))
                }
                Err(e) => Json(json!({"success": false, "error": e})),
            }
        }
        "update_role" => {
            let role = req.role.unwrap_or_else(|| "user".to_string());
            match state.auth_state.update_role(&req.username, &role) {
                Ok(()) => {
                    state.record_audit(claims.username, claims.role, "UPDATE_ROLE".to_string(), format!("username: {}, role: {}", req.username, role), "web".to_string());
                    Json(json!({"success": true, "message": "角色已更新"}))
                }
                Err(e) => Json(json!({"success": false, "error": e})),
            }
        }
        _ => Json(json!({"success": false, "error": format!("unknown action: {}", req.action)})),
    }
}

/// PUT /api/users/:username/password - 修改密码
pub async fn change_password(
    State(state): State<Arc<AppState>>,
    Extension(claims): Extension<Claims>,
    Path(username): Path<String>,
    Json(req): Json<ChangePasswordRequest>,
) -> Json<Value> {
    if claims.role != "admin" && claims.username != username {
        return Json(json!({"success": false, "error": "permission denied"}));
    }

    match state.auth_state.change_password(&username, &req.old_password, &req.new_password) {
        Ok(()) => {
            state.record_audit(
                claims.username,
                claims.role,
                "CHANGE_PASSWORD".to_string(),
                format!("username: {}", username),
                "web".to_string(),
            );
            Json(json!({"success": true, "message": "密码已修改"}))
        }
        Err(e) => Json(json!({"success": false, "error": e})),
    }
}