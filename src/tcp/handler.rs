use std::sync::Arc;
use std::time::Instant;

use tokio::sync::broadcast;
use tracing::{debug, error, info, warn};

use crate::common::{ConnectionError, SLOW_QUERY_THRESHOLD_MS};
use crate::protocol::RespFrame;
use crate::script::{KvEvent, TriggerEngine};
use crate::storage::KvStore;
use crate::tcp::command::{execute_command, Command};
use crate::tcp::connection::Connection;
use crate::tcp::manager::ConnectionManager;
use crate::tcp::pubsub::PubSub;

/// 驱动单个客户端连接的完整生命周期
pub async fn handle_connection(
    mut conn: Connection,
    store: Arc<dyn KvStore>,
    pubsub: Arc<PubSub>,
    manager: Arc<ConnectionManager>,
    trigger_engine: Option<Arc<TriggerEngine>>,
    // 添加 AppState 用于记录慢查询到 Web
    slow_query_recorder: Option<Arc<dyn Fn(String, u64, String) + Send + Sync>>,
) {
    let peer = conn.peer_addr;
    let conn_id = conn.id.clone();

    // 注册连接
    if let Err(e) = manager.register(&conn_id, &peer.to_string()) {
        let _ = conn
            .write_frame(&RespFrame::error(format!("ERR {}", e)))
            .await;
        return;
    }

    info!(conn_id = %conn_id, peer = %peer, "新连接");

    // 触发 on_connect 事件
    if let Some(ref te) = trigger_engine {
        te.fire_event(KvEvent::Connect { peer: peer.to_string() });
    }

    let result = run_connection_loop(&mut conn, store, pubsub, trigger_engine, slow_query_recorder, &manager).await;

    match result {
        Ok(()) => info!(conn_id = %conn_id, peer = %peer, "连接正常关闭"),
        Err(ConnectionError::Disconnected) => {
            info!(conn_id = %conn_id, peer = %peer, "客户端主动断开")
        }
        Err(ConnectionError::IdleTimeout) => {
            warn!(conn_id = %conn_id, peer = %peer, "连接空闲超时，已断开")
        }
        Err(e) => error!(conn_id = %conn_id, peer = %peer, error = %e, "连接异常"),
    }

    manager.deregister(&conn_id);
}

/// 连接主循环
async fn run_connection_loop(
    conn: &mut Connection,
    store: Arc<dyn KvStore>,
    pubsub: Arc<PubSub>,
    trigger_engine: Option<Arc<TriggerEngine>>,
    slow_query_recorder: Option<Arc<dyn Fn(String, u64, String) + Send + Sync>>,
    manager: &ConnectionManager, // ✅ 新增参数
) -> Result<(), ConnectionError> {
    loop {
        let frame = match conn.read_frame().await? {
            Some(f) => f,
            None => return Err(ConnectionError::Disconnected),
        };

        // 解析命令
        let cmd = match Command::parse(frame) {
            Ok(c) => c,
            Err(e) => {
                let err_msg = format!("ERR {}", e);
                conn.write_frame(&RespFrame::error(&err_msg)).await?;
                continue;
            }
        };

        let cmd_name = cmd.name();
        debug!(cmd = cmd_name, peer = %conn.peer_addr, "收到命令");

        // SUBSCRIBE 需要进入订阅模式（单独处理）
        if let Command::Subscribe(channels) = &cmd {
            match run_subscribe_mode(conn, channels.clone(), pubsub.clone()).await {
                Ok(()) => continue,
                Err(e) => return Err(e),
            }
        }

        // 执行命令并计时（用于慢查询检测）
        let start = Instant::now();
        let response = match execute_command(&cmd, store.as_ref(), pubsub.as_ref()) {
            Ok(r) => {
                // 命令执行成功，触发相应的脚本事件
                if let Some(ref te) = trigger_engine {
                    fire_trigger_events(te, &cmd);
                }
                r
            }
            Err(e) => RespFrame::error(format!("ERR {}", e)),
        };
        let elapsed_ms = start.elapsed().as_millis() as u64;
        
        // 记录慢查询
        conn.record_command(cmd_name, elapsed_ms, SLOW_QUERY_THRESHOLD_MS);
        
        // ✅ 新增：更新连接管理器中的统计信息
        manager.update_stats(&conn.id, cmd_name);
        
        // 同时记录到 Web 慢查询日志
        if elapsed_ms >= SLOW_QUERY_THRESHOLD_MS {
            if let Some(ref recorder) = slow_query_recorder {
                recorder(cmd_name.to_string(), elapsed_ms, conn.peer_addr.to_string());
            }
        }

        conn.write_frame(&response).await?;
    }
}

/// 根据成功执行的命令派发相应的 KV 事件
fn fire_trigger_events(te: &Arc<TriggerEngine>, cmd: &Command) {
    match cmd {
        Command::Set { key, value, .. } => {
            te.fire_event(KvEvent::Set {
                key: key.clone(),
                value: String::from_utf8_lossy(value).to_string(),
            });
        }
        Command::Del(keys) => {
            for key in keys {
                te.fire_event(KvEvent::Delete { key: key.clone() });
            }
        }
        Command::Expire(key, secs) => {
            te.fire_event(KvEvent::Expire {
                key: key.clone(),
                secs: *secs,
            });
        }
        Command::FlushAll => {
            te.fire_event(KvEvent::Delete { key: "*".to_string() });
        }
        _ => {}
    }
}

/// 订阅模式循环
async fn run_subscribe_mode(
    conn: &mut Connection,
    channels: Vec<String>,
    pubsub: Arc<PubSub>,
) -> Result<(), ConnectionError> {
    if channels.is_empty() {
        return Ok(());
    }

    // 订阅所有指定频道
    let mut receivers: Vec<(String, broadcast::Receiver<crate::tcp::pubsub::Message>)> = channels
        .iter()
        .map(|ch| (ch.clone(), pubsub.subscribe(ch)))
        .collect();

    // 发送订阅确认
    for (i, ch) in channels.iter().enumerate() {
        let ack = RespFrame::array(vec![
            RespFrame::bulk(b"subscribe".to_vec()),
            RespFrame::bulk(ch.as_bytes().to_vec()),
            RespFrame::integer((i + 1) as i64),
        ]);
        conn.write_frame(&ack).await?;
    }

    // 进入消息分发循环
    loop {
        // 尝试读取客户端命令（非阻塞）
        let client_frame = match conn.read_frame().await {
            Ok(Some(frame)) => Some(frame),
            Ok(None) => {
                return Err(ConnectionError::Disconnected);
            }
            Err(ConnectionError::IdleTimeout) => {
                None
            }
            Err(e) => {
                return Err(e);
            }
        };

        if let Some(frame) = client_frame {
            let cmd_name = match &frame {
                RespFrame::Array(Some(arr)) if !arr.is_empty() => {
                    match &arr[0] {
                        RespFrame::BulkString(Some(b)) => {
                            String::from_utf8_lossy(b).to_ascii_uppercase()
                        }
                        _ => String::new(),
                    }
                }
                _ => String::new(),
            };

            match cmd_name.as_str() {
                "PING" => {
                    conn.write_frame(&RespFrame::pong()).await?;
                }
                "UNSUBSCRIBE" => {
                    let ack = RespFrame::array(vec![
                        RespFrame::bulk(b"unsubscribe".to_vec()),
                        RespFrame::bulk(b"".to_vec()),
                        RespFrame::integer(0),
                    ]);
                    conn.write_frame(&ack).await?;
                    return Ok(());
                }
                _ => {
                    let err = RespFrame::error("ERR 订阅模式下仅支持 SUBSCRIBE/UNSUBSCRIBE/PING");
                    conn.write_frame(&err).await?;
                }
            }
        }

        // 推送所有频道的待发消息
        let mut had_message = false;
        for (ch, rx) in &mut receivers {
            loop {
                match rx.try_recv() {
                    Ok(msg) => {
                        had_message = true;
                        let push = RespFrame::array(vec![
                            RespFrame::bulk(b"message".to_vec()),
                            RespFrame::bulk(msg.channel.as_bytes().to_vec()),
                            RespFrame::bulk(msg.payload),
                        ]);
                        conn.write_frame(&push).await?;
                    }
                    Err(broadcast::error::TryRecvError::Empty) => break,
                    Err(broadcast::error::TryRecvError::Closed) => {
                        warn!(channel = ch, "广播频道已关闭");
                        break;
                    }
                    Err(broadcast::error::TryRecvError::Lagged(n)) => {
                        warn!(channel = ch, lagged = n, "订阅者消息积压，已丢弃部分消息");
                        break;
                    }
                }
            }
        }

        if !had_message {
            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
        }
    }
}