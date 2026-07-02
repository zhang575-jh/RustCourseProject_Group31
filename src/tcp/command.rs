use std::time::Duration;

use tracing::{info};

use crate::common::{CommandError, StorageError};
use crate::protocol::RespFrame;
use crate::storage::KvStore;
use crate::tcp::pubsub::PubSub;

// ── 命令枚举 ──────────────────────────────────────────────────────────────────

/// 所有支持的命令，持有已解析的参数。
#[derive(Debug, Clone)]
pub enum Command {
    // 连接类
    Ping(Option<String>),
    Echo(String),
    // 通用 KV
    Get(String),
    Set { key: String, value: Vec<u8>, ttl: Option<Duration> },
    Del(Vec<String>),
    Exists(Vec<String>),
    // 过期
    Expire(String, u64),
    Ttl(String),
    Persist(String),
    // 计数
    Incr(String),
    IncrBy(String, i64),
    Decr(String),
    DecrBy(String, i64),
    // PubSub
    Publish(String, Vec<u8>),
    Subscribe(Vec<String>),
    // 服务信息
    Info,
    DbSize,
    FlushAll,
}

// ── 解析帧 → Command ──────────────────────────────────────────────────────────

impl Command {
    /// 将 RESP 数组帧解析为命令。
    pub fn parse(frame: RespFrame) -> Result<Self, CommandError> {
        let args = match frame {
            RespFrame::Array(Some(arr)) => arr,
            _ => return Err(CommandError::InvalidArgType("期望数组帧".to_string())),
        };

        if args.is_empty() {
            return Err(CommandError::InvalidArgType("命令数组为空".to_string()));
        }

        // 第一个元素是命令名
        let cmd_name = match &args[0] {
            RespFrame::BulkString(Some(b)) => String::from_utf8_lossy(b).to_ascii_uppercase(),
            RespFrame::SimpleString(s) => s.to_ascii_uppercase(),
            _ => return Err(CommandError::InvalidArgType("命令名必须是字符串".to_string())),
        };

        // 提取后续参数
        let params = &args[1..];

        match cmd_name.as_str() {
            "PING" => {
                let msg = if params.is_empty() {
                    None
                } else {
                    Some(extract_string(&params[0], "PING msg")?)
                };
                Ok(Command::Ping(msg))
            }
            "ECHO" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Echo(extract_string(&params[0], "ECHO message")?))
            }
            "GET" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Get(extract_string(&params[0], "GET key")?))
            }
            "SET" => {
                if params.len() < 2 {
                    return Err(CommandError::WrongArgCount {
                        cmd: "SET".to_string(),
                        expected: ">= 2".to_string(),
                        actual: params.len(),
                    });
                }
                let key = extract_string(&params[0], "SET key")?;
                let value = extract_bytes(&params[1], "SET value")?;
                let mut ttl = None;
                let mut i = 2;
                while i < params.len() {
                    let opt = extract_string(&params[i], "SET option")?.to_ascii_uppercase();
                    i += 1;
                    match opt.as_str() {
                        "EX" => {
                            if i >= params.len() {
                                return Err(CommandError::InvalidArgType("EX 缺少秒数参数".to_string()));
                            }
                            let secs: u64 = extract_string(&params[i], "EX secs")?
                                .parse()
                                .map_err(|_| CommandError::InvalidArgType("EX 参数必须是正整数".to_string()))?;
                            ttl = Some(Duration::from_secs(secs));
                            i += 1;
                        }
                        "PX" => {
                            if i >= params.len() {
                                return Err(CommandError::InvalidArgType("PX 缺少毫秒数参数".to_string()));
                            }
                            let ms: u64 = extract_string(&params[i], "PX ms")?
                                .parse()
                                .map_err(|_| CommandError::InvalidArgType("PX 参数必须是正整数".to_string()))?;
                            ttl = Some(Duration::from_millis(ms));
                            i += 1;
                        }
                        other => {
                            return Err(CommandError::InvalidArgType(format!("未知 SET 选项: {}", other)));
                        }
                    }
                }
                Ok(Command::Set { key, value, ttl })
            }
            "DEL" => {
                if params.is_empty() {
                    return Err(CommandError::WrongArgCount {
                        cmd: "DEL".to_string(),
                        expected: ">= 1".to_string(),
                        actual: 0,
                    });
                }
                let keys: Result<Vec<_>, _> = params.iter().map(|p| extract_string(p, "DEL key")).collect();
                Ok(Command::Del(keys?))
            }
            "EXISTS" => {
                if params.is_empty() {
                    return Err(CommandError::WrongArgCount {
                        cmd: "EXISTS".to_string(),
                        expected: ">= 1".to_string(),
                        actual: 0,
                    });
                }
                let keys: Result<Vec<_>, _> = params.iter().map(|p| extract_string(p, "EXISTS key")).collect();
                Ok(Command::Exists(keys?))
            }
            "EXPIRE" => {
                require_args(&cmd_name, params, 2)?;
                let key = extract_string(&params[0], "EXPIRE key")?;
                let secs: u64 = extract_string(&params[1], "EXPIRE secs")?
                    .parse()
                    .map_err(|_| CommandError::InvalidArgType("EXPIRE 秒数必须是正整数".to_string()))?;
                Ok(Command::Expire(key, secs))
            }
            "TTL" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Ttl(extract_string(&params[0], "TTL key")?))
            }
            "PERSIST" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Persist(extract_string(&params[0], "PERSIST key")?))
            }
            "INCR" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Incr(extract_string(&params[0], "INCR key")?))
            }
            "INCRBY" => {
                require_args(&cmd_name, params, 2)?;
                let key = extract_string(&params[0], "INCRBY key")?;
                let delta: i64 = extract_string(&params[1], "INCRBY delta")?
                    .parse()
                    .map_err(|_| CommandError::NotInteger)?;
                Ok(Command::IncrBy(key, delta))
            }
            "DECR" => {
                require_args(&cmd_name, params, 1)?;
                Ok(Command::Decr(extract_string(&params[0], "DECR key")?))
            }
            "DECRBY" => {
                require_args(&cmd_name, params, 2)?;
                let key = extract_string(&params[0], "DECRBY key")?;
                let delta: i64 = extract_string(&params[1], "DECRBY delta")?
                    .parse()
                    .map_err(|_| CommandError::NotInteger)?;
                Ok(Command::DecrBy(key, delta))
            }
            "PUBLISH" => {
                require_args(&cmd_name, params, 2)?;
                let channel = extract_string(&params[0], "PUBLISH channel")?;
                let payload = extract_bytes(&params[1], "PUBLISH payload")?;
                Ok(Command::Publish(channel, payload))
            }
            "SUBSCRIBE" => {
                if params.is_empty() {
                    return Err(CommandError::WrongArgCount {
                        cmd: "SUBSCRIBE".to_string(),
                        expected: ">= 1".to_string(),
                        actual: 0,
                    });
                }
                let channels: Result<Vec<_>, _> = params.iter().map(|p| extract_string(p, "SUBSCRIBE channel")).collect();
                Ok(Command::Subscribe(channels?))
            }
            "INFO" => Ok(Command::Info),
            "DBSIZE" => Ok(Command::DbSize),
            "FLUSHALL" => Ok(Command::FlushAll),
            other => Err(CommandError::UnknownCommand(other.to_string())),
        }
    }

    /// 返回命令名称字符串（用于日志和慢查询记录）。
    pub fn name(&self) -> &'static str {
        match self {
            Command::Ping(_) => "PING",
            Command::Echo(_) => "ECHO",
            Command::Get(_) => "GET",
            Command::Set { .. } => "SET",
            Command::Del(_) => "DEL",
            Command::Exists(_) => "EXISTS",
            Command::Expire(_, _) => "EXPIRE",
            Command::Ttl(_) => "TTL",
            Command::Persist(_) => "PERSIST",
            Command::Incr(_) => "INCR",
            Command::IncrBy(_, _) => "INCRBY",
            Command::Decr(_) => "DECR",
            Command::DecrBy(_, _) => "DECRBY",
            Command::Publish(_, _) => "PUBLISH",
            Command::Subscribe(_) => "SUBSCRIBE",
            Command::Info => "INFO",
            Command::DbSize => "DBSIZE",
            Command::FlushAll => "FLUSHALL",
        }
    }
}

// ── 命令执行 ──────────────────────────────────────────────────────────────────

/// 执行非订阅类命令，返回响应帧。
pub fn execute_command(
    cmd: &Command,
    store: &dyn KvStore,
    pubsub: &PubSub,
) -> Result<RespFrame, CommandError> {
    match cmd {
        Command::Ping(msg) => {
            Ok(match msg {
                None => RespFrame::pong(),
                Some(s) => RespFrame::bulk(s.as_bytes().to_vec()),
            })
        }
        Command::Echo(s) => Ok(RespFrame::bulk(s.as_bytes().to_vec())),

        Command::Get(key) => {
            match store.get(key)? {
                Some(val) => Ok(RespFrame::bulk(val)),
                None => Ok(RespFrame::null()),
            }
        }
        Command::Set { key, value, ttl } => {
            store.set(key, value.clone(), *ttl)?;
            info!(key = key, "SET");
            Ok(RespFrame::ok())
        }
        Command::Del(keys) => {
            let mut count: u64 = 0;
            for key in keys {
                count += store.del(key)?;
            }
            info!(keys = ?keys, deleted = count, "DEL");
            Ok(RespFrame::integer(count as i64))
        }
        Command::Exists(keys) => {
            let mut count: u64 = 0;
            for key in keys {
                if store.exists(key)? {
                    count += 1;
                }
            }
            Ok(RespFrame::integer(count as i64))
        }
        Command::Expire(key, secs) => {
            let ok = store.expire(key, Duration::from_secs(*secs))?;
            Ok(RespFrame::integer(if ok { 1 } else { 0 }))
        }
        Command::Ttl(key) => {
            let ttl = store.ttl(key)?;
            Ok(RespFrame::integer(ttl))
        }
        Command::Persist(key) => {
            let ok = store.expire(key, Duration::from_secs(u64::MAX / 2))?;
            Ok(RespFrame::integer(if ok { 1 } else { 0 }))
        }
        Command::Incr(key) => {
            let val = store.incr(key).map_err(map_storage_to_cmd)?;
            Ok(RespFrame::integer(val))
        }
        Command::IncrBy(key, delta) => {
            let val = store.incrby(key, *delta).map_err(map_storage_to_cmd)?;
            Ok(RespFrame::integer(val))
        }
        Command::Decr(key) => {
            let val = store.incrby(key, -1).map_err(map_storage_to_cmd)?;
            Ok(RespFrame::integer(val))
        }
        Command::DecrBy(key, delta) => {
            let val = store.incrby(key, -*delta).map_err(map_storage_to_cmd)?;
            Ok(RespFrame::integer(val))
        }
        Command::Publish(channel, payload) => {
            let count = pubsub.publish(channel, payload.clone());
            Ok(RespFrame::integer(count as i64))
        }
        Command::Subscribe(_) => {
            Err(CommandError::InvalidArgType("SUBSCRIBE 须由连接循环处理".to_string()))
        }
        Command::Info => {
            let info = format!(
                "# Server\r\nredis_version:0.1.0\r\narch_bits:64\r\nos:Linux\r\n\
                 # Clients\r\nconnected_clients:0\r\n\
                 # Stats\r\ntotal_commands_processed:0\r\n"
            );
            Ok(RespFrame::bulk(info.into_bytes()))
        }
        Command::DbSize => {
            Ok(RespFrame::integer(store.db_size() as i64))
        }
        Command::FlushAll => {
            store.flush_all().map_err(map_storage_to_cmd)?;
            Ok(RespFrame::ok())
        }
    }
}

// ── 辅助函数 ──────────────────────────────────────────────────────────────────

fn require_args(cmd: &str, params: &[RespFrame], n: usize) -> Result<(), CommandError> {
    if params.len() < n {
        return Err(CommandError::WrongArgCount {
            cmd: cmd.to_string(),
            expected: n.to_string(),
            actual: params.len(),
        });
    }
    Ok(())
}

fn extract_string(frame: &RespFrame, ctx: &str) -> Result<String, CommandError> {
    match frame {
        RespFrame::BulkString(Some(b)) => {
            String::from_utf8(b.clone())
                .map_err(|_| CommandError::InvalidArgType(format!("{} 不是有效的 UTF-8 字符串", ctx)))
        }
        RespFrame::SimpleString(s) => Ok(s.clone()),
        _ => Err(CommandError::InvalidArgType(format!("{} 必须是字符串", ctx))),
    }
}

fn extract_bytes(frame: &RespFrame, ctx: &str) -> Result<Vec<u8>, CommandError> {
    match frame {
        RespFrame::BulkString(Some(b)) => Ok(b.clone()),
        RespFrame::SimpleString(s) => Ok(s.as_bytes().to_vec()),
        _ => Err(CommandError::InvalidArgType(format!("{} 必须是字节串", ctx))),
    }
}

fn map_storage_to_cmd(e: StorageError) -> CommandError {
    match e {
        StorageError::WrongType { .. } => CommandError::NotInteger,
        StorageError::Internal(s) if s == "overflow" => CommandError::Overflow,
        other => CommandError::Storage(other),
    }
}

// ── 单元测试 ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::RespFrame;
    use crate::storage::MockStore;

    fn make_cmd(parts: &[&str]) -> RespFrame {
        let frames = parts
            .iter()
            .map(|s| RespFrame::bulk(s.as_bytes().to_vec()))
            .collect();
        RespFrame::array(frames)
    }

    fn store() -> MockStore {
        MockStore::new()
    }

    fn pubsub() -> PubSub {
        PubSub::new()
    }

    #[test]
    fn test_ping() {
        let cmd = Command::parse(make_cmd(&["PING"])).unwrap();
        let resp = execute_command(&cmd, &store(), &pubsub()).unwrap();
        assert_eq!(resp, RespFrame::SimpleString("PONG".to_string()));
    }

    #[test]
    fn test_ping_with_msg() {
        let cmd = Command::parse(make_cmd(&["PING", "hello"])).unwrap();
        let resp = execute_command(&cmd, &store(), &pubsub()).unwrap();
        assert_eq!(resp, RespFrame::bulk(b"hello".to_vec()));
    }

    #[test]
    fn test_set_get() {
        let s = store();
        let p = pubsub();
        let set_cmd = Command::parse(make_cmd(&["SET", "foo", "bar"])).unwrap();
        execute_command(&set_cmd, &s, &p).unwrap();
        let get_cmd = Command::parse(make_cmd(&["GET", "foo"])).unwrap();
        let resp = execute_command(&get_cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::bulk(b"bar".to_vec()));
    }

    #[test]
    fn test_get_missing() {
        let cmd = Command::parse(make_cmd(&["GET", "missing"])).unwrap();
        let resp = execute_command(&cmd, &store(), &pubsub()).unwrap();
        assert_eq!(resp, RespFrame::null());
    }

    #[test]
    fn test_del() {
        let s = store();
        let p = pubsub();
        let _ = Command::parse(make_cmd(&["SET", "a", "1"])).map(|c| execute_command(&c, &s, &p));
        let del = Command::parse(make_cmd(&["DEL", "a", "b"])).unwrap();
        let resp = execute_command(&del, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(1));
    }

    #[test]
    fn test_incr_decr() {
        let s = store();
        let p = pubsub();
        for i in 1..=3i64 {
            let cmd = Command::parse(make_cmd(&["INCR", "n"])).unwrap();
            let resp = execute_command(&cmd, &s, &p).unwrap();
            assert_eq!(resp, RespFrame::integer(i));
        }
        let cmd = Command::parse(make_cmd(&["DECRBY", "n", "2"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(1));
    }

    #[test]
    fn test_incr_wrong_type() {
        let s = store();
        let p = pubsub();
        let set = Command::parse(make_cmd(&["SET", "k", "not_int"])).unwrap();
        execute_command(&set, &s, &p).unwrap();
        let incr = Command::parse(make_cmd(&["INCR", "k"])).unwrap();
        assert!(execute_command(&incr, &s, &p).is_err());
    }

    #[test]
    fn test_expire_ttl() {
        let s = store();
        let p = pubsub();
        let set = Command::parse(make_cmd(&["SET", "k", "v"])).unwrap();
        execute_command(&set, &s, &p).unwrap();
        let exp = Command::parse(make_cmd(&["EXPIRE", "k", "100"])).unwrap();
        let resp = execute_command(&exp, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(1));
        let ttl = Command::parse(make_cmd(&["TTL", "k"])).unwrap();
        let resp = execute_command(&ttl, &s, &p).unwrap();
        if let RespFrame::Integer(n) = resp {
            assert!(n > 0 && n <= 100);
        } else {
            panic!("期望 Integer 响应");
        }
    }

    #[test]
    fn test_set_with_ex() {
        let cmd = Command::parse(make_cmd(&["SET", "k", "v", "EX", "60"])).unwrap();
        if let Command::Set { ttl, .. } = cmd {
            assert_eq!(ttl, Some(Duration::from_secs(60)));
        } else {
            panic!("解析失败");
        }
    }

    #[test]
    fn test_unknown_command() {
        let cmd = Command::parse(make_cmd(&["UNKNOWN"]));
        assert!(matches!(cmd, Err(CommandError::UnknownCommand(_))));
    }

    #[test]
    fn test_publish() {
        let s = store();
        let p = pubsub();
        let _rx = p.subscribe("test-channel");
        let cmd = Command::parse(make_cmd(&["PUBLISH", "test-channel", "hello"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(1));
    }

    #[test]
    fn test_dbsize() {
        let s = store();
        let p = pubsub();
        // 空数据库
        let cmd = Command::parse(make_cmd(&["DBSIZE"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(0));

        // 添加一个键
        let set = Command::parse(make_cmd(&["SET", "k", "v"])).unwrap();
        execute_command(&set, &s, &p).unwrap();
        let cmd = Command::parse(make_cmd(&["DBSIZE"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(1));
    }

    #[test]
    fn test_flushall() {
        let s = store();
        let p = pubsub();
        // 添加键
        let set = Command::parse(make_cmd(&["SET", "k", "v"])).unwrap();
        execute_command(&set, &s, &p).unwrap();
        // 清空
        let cmd = Command::parse(make_cmd(&["FLUSHALL"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::ok());
        // 验证
        let cmd = Command::parse(make_cmd(&["DBSIZE"])).unwrap();
        let resp = execute_command(&cmd, &s, &p).unwrap();
        assert_eq!(resp, RespFrame::integer(0));
    }
}