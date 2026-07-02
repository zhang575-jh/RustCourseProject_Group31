use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use tokio::sync::broadcast;
use tracing::debug;

/// 单个频道消息
#[derive(Debug, Clone)]
pub struct Message {
    pub channel: String,
    pub payload: Vec<u8>,
}

const CHANNEL_CAPACITY: usize = 128;

/// 全局发布订阅管理器：持有各频道的 broadcast Sender。
#[derive(Clone)]
pub struct PubSub {
    channels: Arc<Mutex<HashMap<String, broadcast::Sender<Message>>>>,
}

impl PubSub {
    pub fn new() -> Self {
        Self {
            channels: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// 向指定频道发布消息，返回接收到消息的订阅者数量。
    pub fn publish(&self, channel: &str, payload: Vec<u8>) -> u64 {
        let channels = self.channels.lock().unwrap();
        if let Some(tx) = channels.get(channel) {
            let msg = Message {
                channel: channel.to_string(),
                payload,
            };
            let receivers = tx.receiver_count() as u64;
            let _ = tx.send(msg); // 无订阅者时忽略错误
            debug!(channel = channel, receivers = receivers, "消息已发布");
            receivers
        } else {
            0
        }
    }

    /// 订阅指定频道，返回 Receiver。每次调用订阅同一频道会得到独立的 Receiver。
    pub fn subscribe(&self, channel: &str) -> broadcast::Receiver<Message> {
        let mut channels = self.channels.lock().unwrap();
        let tx = channels
            .entry(channel.to_string())
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0);
        tx.subscribe()
    }

    /// 返回当前活跃频道数。
    pub fn channel_count(&self) -> usize {
        self.channels.lock().unwrap().len()
    }
}

impl Default for PubSub {
    fn default() -> Self {
        Self::new()
    }
}
