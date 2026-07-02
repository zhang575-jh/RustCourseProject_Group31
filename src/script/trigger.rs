use serde::{Deserialize, Serialize};

/// 已注册的触发器
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Trigger {
    pub id: String,
    pub name: String,
    /// "on_set" | "on_delete" | "on_expire" | "on_connect"
    pub event_type: String,
    /// glob 模式，如 "stock:*" 或 "*"（匹配所有键）
    pub key_pattern: String,
    /// Rhai 脚本代码
    pub script: String,
    pub enabled: bool,
    pub created_at: u64,
}

/// 触发器执行日志 - 添加 Deserialize
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TriggerLog {
    pub trigger_id: String,
    pub trigger_name: String,
    pub event_type: String,
    pub key: String,
    pub timestamp: u64,
    pub success: bool,
    /// 脚本中 log()/print() 的输出
    pub output: Vec<String>,
    pub error: Option<String>,
}

/// KV 数据库事件
#[derive(Debug, Clone)]
pub enum KvEvent {
    Set { key: String, value: String },
    Delete { key: String },
    Expire { key: String, secs: u64 },
    Connect { peer: String },
}

impl KvEvent {
    pub fn event_type_str(&self) -> &'static str {
        match self {
            KvEvent::Set { .. } => "on_set",
            KvEvent::Delete { .. } => "on_delete",
            KvEvent::Expire { .. } => "on_expire",
            KvEvent::Connect { .. } => "on_connect",
        }
    }

    pub fn key(&self) -> &str {
        match self {
            KvEvent::Set { key, .. }
            | KvEvent::Delete { key }
            | KvEvent::Expire { key, .. } => key,
            KvEvent::Connect { peer } => peer,
        }
    }

    /// 脚本中可读取的 `value` 变量
    pub fn value_str(&self) -> String {
        match self {
            KvEvent::Set { value, .. } => value.clone(),
            KvEvent::Delete { .. } => String::new(),
            KvEvent::Expire { secs, .. } => secs.to_string(),
            KvEvent::Connect { .. } => String::new(),
        }
    }

    /// 判断此事件的 key 是否匹配触发器的 glob 模式
    pub fn matches_pattern(&self, pattern: &str) -> bool {
        glob_match(self.key(), pattern)
    }
}

/// 简单 glob 匹配：`*` 匹配任意字符序列，`?` 匹配单个字符
pub fn glob_match(s: &str, pattern: &str) -> bool {
    let s = s.as_bytes();
    let p = pattern.as_bytes();
    let (mut si, mut pi) = (0usize, 0usize);
    let (mut star_pi, mut star_si) = (usize::MAX, 0usize);

    while si < s.len() {
        if pi < p.len() && (p[pi] == b'?' || p[pi] == s[si]) {
            si += 1;
            pi += 1;
        } else if pi < p.len() && p[pi] == b'*' {
            star_pi = pi;
            star_si = si;
            pi += 1;
        } else if star_pi != usize::MAX {
            pi = star_pi + 1;
            star_si += 1;
            si = star_si;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == b'*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::glob_match;

    #[test]
    fn test_glob() {
        assert!(glob_match("stock:apple", "stock:*"));
        assert!(glob_match("stock:apple", "*"));
        assert!(!glob_match("user:alice", "stock:*"));
        assert!(glob_match("abc", "a?c"));
        assert!(glob_match("anything", "*"));
        assert!(glob_match("", "*"));
        assert!(!glob_match("ab", "a"));
    }
}