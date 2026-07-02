pub mod trigger;
pub use trigger::{KvEvent, Trigger, TriggerLog};

use std::sync::Arc;
use std::time::{Duration, Instant};
use std::thread;
use std::sync::mpsc;

use parking_lot::RwLock;
use rhai::{Engine, Scope};
use tracing::{info, warn};

/// 脚本触发引擎：管理触发器注册、事件派发、Rhai脚本执行
pub struct TriggerEngine {
    triggers: RwLock<Vec<Trigger>>,
    logs: RwLock<Vec<TriggerLog>>,
    timeout_secs: RwLock<u64>,
}

impl TriggerEngine {
    pub fn new() -> Self {
        Self {
            triggers: RwLock::new(Vec::new()),
            logs: RwLock::new(Vec::new()),
            timeout_secs: RwLock::new(5),
        }
    }

    /// 设置触发器超时时间（秒）
    pub fn set_timeout(&self, secs: u64) {
        *self.timeout_secs.write() = secs;
        info!("触发器超时时间设置为 {} 秒", secs);
    }

    /// 注册触发器。先编译脚本验证语法，失败则返回错误。
    pub fn add_trigger(&self, trigger: Trigger) -> Result<(), String> {
        // 验证脚本语法
        let engine = Engine::new();
        engine
            .compile(&trigger.script)
            .map_err(|e| format!("脚本编译失败: {}", e))?;

        let mut triggers = self.triggers.write();
        if triggers.iter().any(|t| t.id == trigger.id) {
            return Err(format!("触发器 ID '{}' 已存在", trigger.id));
        }
        info!(id = %trigger.id, name = %trigger.name, event = %trigger.event_type, "注册触发器");
        triggers.push(trigger);
        Ok(())
    }

    /// 删除触发器
    pub fn remove_trigger(&self, id: &str) -> bool {
        let mut triggers = self.triggers.write();
        let before = triggers.len();
        triggers.retain(|t| t.id != id);
        triggers.len() < before
    }

    /// 切换触发器状态
    pub fn toggle_trigger(&self, id: &str) -> Result<bool, String> {
        let mut triggers = self.triggers.write();
        if let Some(trigger) = triggers.iter_mut().find(|t| t.id == id) {
            trigger.enabled = !trigger.enabled;
            let status = if trigger.enabled { "启用" } else { "停用" };
            info!(id = %id, status = status, "触发器状态已切换");
            Ok(trigger.enabled)
        } else {
            Err(format!("触发器 ID '{}' 不存在", id))
        }
    }

    /// 列出所有触发器
    pub fn list_triggers(&self) -> Vec<Trigger> {
        self.triggers.read().clone()
    }

    /// 获取触发器数量
    pub fn trigger_count(&self) -> usize {
        self.triggers.read().len()
    }

    /// 获取最近 `limit` 条执行日志（最新的在前）
    pub fn get_logs(&self, limit: usize) -> Vec<TriggerLog> {
        self.logs
            .read()
            .iter()
            .rev()
            .take(limit)
            .cloned()
            .collect()
    }

    /// 派发事件：找到匹配的启用触发器，在阻塞线程池中执行脚本（fire-and-forget）
    pub fn fire_event(self: &Arc<Self>, event: KvEvent) {
        let matching: Vec<Trigger> = self
            .triggers
            .read()
            .iter()
            .filter(|t| {
                t.enabled
                    && t.event_type == event.event_type_str()
                    && event.matches_pattern(&t.key_pattern)
            })
            .cloned()
            .collect();

        if matching.is_empty() {
            return;
        }

        let engine_ref = Arc::clone(self);
        // 在 Tokio 阻塞线程池执行，不阻塞异步调度器
        let _ = tokio::task::spawn_blocking(move || {
            for trigger in &matching {
                engine_ref.run_trigger(trigger, &event);
            }
        });
    }

    /// 在当前线程同步执行一个触发器脚本（带超时中断）
    fn run_trigger(&self, trigger: &Trigger, event: &KvEvent) {
        let timeout_secs = *self.timeout_secs.read();
        let trigger_clone = trigger.clone();
        let event_clone = event.clone();

        // 使用 mpsc channel 实现超时
        let (tx, rx) = mpsc::channel();

        let handle = thread::spawn(move || {
            let mut engine = Engine::new();

            // ── 沙箱限制 ──────────────────────────────────────────────
            engine.set_max_operations(100_000);
            engine.set_max_expr_depths(50, 50);
            engine.set_max_string_size(65_536);
            engine.set_max_array_size(1_000);
            engine.set_max_map_size(1_000);

            // ── 脚本可调用的函数 ──────────────────────────────────────
            let output: Arc<std::sync::Mutex<Vec<String>>> = Arc::new(std::sync::Mutex::new(Vec::new()));

            let out1 = Arc::clone(&output);
            engine.register_fn("log", move |msg: String| {
                if let Ok(mut v) = out1.lock() {
                    v.push(msg);
                }
            });
            let out2 = Arc::clone(&output);
            engine.register_fn("print", move |msg: String| {
                if let Ok(mut v) = out2.lock() {
                    v.push(msg);
                }
            });
            engine.register_fn("parse_int", |s: String| -> i64 {
                s.trim().parse::<i64>().unwrap_or(0)
            });
            engine.register_fn("parse_float", |s: String| -> f64 {
                s.trim().parse::<f64>().unwrap_or(0.0)
            });

            // ── 注入上下文变量 ─────────────────────────────────────────────
            let mut scope = Scope::new();
            scope.push_constant("key", event_clone.key().to_string());
            scope.push_constant("value", event_clone.value_str());
            scope.push_constant("event_type", event_clone.event_type_str().to_string());

            // ── 执行 ─────────────────────────────────────────────────
            let start = Instant::now();
            let result = engine.run_with_scope(&mut scope, &trigger_clone.script);
            let elapsed = start.elapsed();

            let script_output = output.lock().map(|v| v.clone()).unwrap_or_default();

            // 通过 channel 发送结果
            let _ = tx.send((result, script_output, elapsed));
        });

        // 等待结果，超时则强制终止
        let timeout = Duration::from_secs(timeout_secs);
        let result = rx.recv_timeout(timeout);

        let (success, error_msg, script_output) = match result {
            Ok((result, output, elapsed)) => {
                let _elapsed_ms = elapsed.as_millis() as u64;
                match &result {
                    Ok(_) => {
                        if !output.is_empty() {
                            info!(
                                trigger_id = %trigger.id,
                                output = ?output,
                                "触发器执行成功"
                            );
                        } else {
                            info!(trigger_id = %trigger.id, "触发器执行成功");
                        }
                        (true, None, output)
                    }
                    Err(e) => {
                        let err_str = e.to_string();
                        warn!(trigger_id = %trigger.id, error = %err_str, "触发器脚本错误");
                        (false, Some(err_str), output)
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                warn!(
                    trigger_id = %trigger.id,
                    timeout_secs = timeout_secs,
                    "触发器执行超时，已强制中断"
                );
                // 尝试终止线程
                let _ = handle.join();
                (false, Some(format!("执行超时 ({}秒)", timeout_secs)), Vec::new())
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                warn!(trigger_id = %trigger.id, "触发器线程已断开");
                let _ = handle.join();
                (false, Some("线程异常断开".to_string()), Vec::new())
            }
        };

        // 记录日志
        let log_entry = TriggerLog {
            trigger_id: trigger.id.clone(),
            trigger_name: trigger.name.clone(),
            event_type: event.event_type_str().to_string(),
            key: event.key().to_string(),
            timestamp: now_secs(),
            success,
            output: script_output,
            error: error_msg,
        };

        let mut logs = self.logs.write();
        logs.push(log_entry);
        // 最多保留 500 条日志
        if logs.len() > 500 {
            let excess = logs.len() - 500;
            logs.drain(0..excess);
        }
    }

    // ── 持久化方法 ──

    /// 保存所有触发器和日志到存储
    pub fn persist(&self, store: &dyn crate::storage::KvStore) {
        let triggers = self.triggers.read().clone();
        let logs = self.logs.read().clone();
        
        if let Err(e) = store.save_triggers(&triggers) {
            warn!(error = %e, "保存触发器失败");
        }
        if let Err(e) = store.save_trigger_logs(&logs) {
            warn!(error = %e, "保存触发器日志失败");
        }
    }

    /// 从存储加载触发器和日志
    pub fn restore(&self, store: &dyn crate::storage::KvStore) {
        // 加载触发器
        match store.load_triggers() {
            Ok(triggers) => {
                let mut t = self.triggers.write();
                *t = triggers;
                info!("已恢复 {} 个触发器", t.len());
            }
            Err(e) => {
                warn!(error = %e, "加载触发器失败");
            }
        }

        // 加载日志
        match store.load_trigger_logs() {
            Ok(logs) => {
                let mut l = self.logs.write();
                *l = logs;
                info!("已恢复 {} 条触发器日志", l.len());
            }
            Err(e) => {
                warn!(error = %e, "加载触发器日志失败");
            }
        }
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}