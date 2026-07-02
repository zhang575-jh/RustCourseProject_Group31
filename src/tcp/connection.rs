use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::BytesMut;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tracing::{debug, warn, info};
use uuid::Uuid;

use crate::common::{ConnectionError, BUFFER_SIZE, IDLE_TIMEOUT_SECS};
use crate::protocol::{RespFrame, RespParser};

// ── 连接元数据 ──

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ConnectionMeta {
    pub id: String,
    pub peer_addr: SocketAddr,
    pub connected_at: Instant,
    pub cmd_count: u64,
    pub slow_query_count: u64,
    pub last_cmd: Option<String>,
}

// ── 连接结构体 ──

pub struct Connection {
    stream: TcpStream,
    parser: RespParser,
    read_buf: BytesMut,
    pub id: String,
    pub peer_addr: SocketAddr,
    connected_at: Instant,
    cmd_count: Arc<AtomicU64>,
    slow_query_count: Arc<AtomicU64>,
    last_cmd: Option<String>,
}

impl Connection {
    pub fn new(stream: TcpStream, peer_addr: SocketAddr) -> Self {
        Self {
            stream,
            parser: RespParser::new(),
            read_buf: BytesMut::with_capacity(BUFFER_SIZE),
            id: Uuid::new_v4().to_string(),
            peer_addr,
            connected_at: Instant::now(),
            cmd_count: Arc::new(AtomicU64::new(0)),
            slow_query_count: Arc::new(AtomicU64::new(0)),
            last_cmd: None,
        }
    }

    pub async fn read_frame(&mut self) -> Result<Option<RespFrame>, ConnectionError> {
        if let Some(frame) = self.parser.parse_frame()? {
            return Ok(Some(frame));
        }

        let idle_timeout = Duration::from_secs(IDLE_TIMEOUT_SECS);

        loop {
            let n = match timeout(idle_timeout, self.stream.read_buf(&mut self.read_buf)).await {
                Ok(Ok(0)) => return Ok(None),
                Ok(Ok(n)) => n,
                Ok(Err(e)) => return Err(ConnectionError::Io(e)),
                Err(_) => return Err(ConnectionError::IdleTimeout),
            };

            debug!(conn_id = %self.id, bytes = n, "读取到新数据");

            self.parser.feed(&self.read_buf[self.read_buf.len() - n..]);
            self.read_buf.clear();

            if let Some(frame) = self.parser.parse_frame()? {
                return Ok(Some(frame));
            }
        }
    }

    pub async fn write_frame(&mut self, frame: &RespFrame) -> Result<(), ConnectionError> {
        let bytes = frame.serialize();
        self.stream
            .write_all(&bytes)
            .await
            .map_err(ConnectionError::Io)?;
        self.stream.flush().await.map_err(ConnectionError::Io)?;
        Ok(())
    }

    pub fn record_command(&mut self, cmd_name: &str, elapsed_ms: u64, slow_threshold_ms: u64) {
        self.cmd_count.fetch_add(1, Ordering::Relaxed);
        self.last_cmd = Some(cmd_name.to_string());
        
        // 记录到日志
        info!(
            conn_id = %self.id,
            cmd = cmd_name,
            elapsed_ms = elapsed_ms,
            "命令执行完成"
        );
        
        if elapsed_ms >= slow_threshold_ms {
            self.slow_query_count.fetch_add(1, Ordering::Relaxed);
            warn!(
                conn_id = %self.id,
                peer = %self.peer_addr,
                cmd = cmd_name,
                elapsed_ms = elapsed_ms,
                threshold_ms = slow_threshold_ms,
                "⚠️ 慢查询 detected!"
            );
        }
    }

    #[allow(dead_code)]
    pub fn meta(&self) -> ConnectionMeta {
        ConnectionMeta {
            id: self.id.clone(),
            peer_addr: self.peer_addr,
            connected_at: self.connected_at,
            cmd_count: self.cmd_count.load(Ordering::Relaxed),
            slow_query_count: self.slow_query_count.load(Ordering::Relaxed),
            last_cmd: self.last_cmd.clone(),
        }
    }
}