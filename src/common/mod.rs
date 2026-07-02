use thiserror::Error;

// ── 常量 ──
pub const DEFAULT_PORT: u16 = 6379;
pub const MAX_CONNECTIONS: usize = 1000;
pub const IDLE_TIMEOUT_SECS: u64 = 300;
pub const MAX_FRAME_SIZE: usize = 1024 * 1024; // 1 MB
pub const SLOW_QUERY_THRESHOLD_MS: u64 = 2;    // 2ms - 与开题报告一致
pub const BUFFER_SIZE: usize = 4096;

// ── 错误类型 ──

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("WRONGTYPE 期望类型: {expected}, 实际类型: {actual}")]
    WrongType {
        expected: String,
        actual: String,
    },

    #[error("内部错误: {0}")]
    Internal(String),

    #[allow(dead_code)]
    #[error("键不存在")]
    KeyNotFound,

    #[allow(dead_code)]
    #[error("值不是整数")]
    NotInteger,
}

#[derive(Debug, Error)]
pub enum CommandError {
    #[error("未知命令: {0}")]
    UnknownCommand(String),

    #[error("参数数量错误: 命令 {cmd} 期望 {expected} 个参数，实际 {actual} 个")]
    WrongArgCount {
        cmd: String,
        expected: String,
        actual: usize,
    },

    #[error("无效参数类型: {0}")]
    InvalidArgType(String),

    #[error("值不是整数")]
    NotInteger,

    #[error("整数溢出")]
    Overflow,

    #[error("存储错误: {0}")]
    Storage(#[from] StorageError),
}

#[derive(Debug, Error)]
pub enum ConnectionError {
    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),

    #[error("协议错误: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("连接空闲超时")]
    IdleTimeout,

    #[error("客户端断开连接")]
    Disconnected,

    #[error("已达最大连接数: {0}")]
    MaxConnectionsReached(usize),
}

// ── 协议错误类型 ──

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("不完整帧")]
    Incomplete,

    #[error("帧过大: 期望最大 {0} 字节，实际 {1} 字节")]
    FrameTooLarge(usize, usize),

    #[allow(dead_code)]
    #[error("无效的 RESP 数据: {0}")]
    InvalidData(String),

    #[error("无效前缀字节: {0}")]
    InvalidPrefix(u8),

    #[error("无效整数: {0}")]
    InvalidInteger(String),

    #[error("无效的行结束符")]
    InvalidLineEnding,
}