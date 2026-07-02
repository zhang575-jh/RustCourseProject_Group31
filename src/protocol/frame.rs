
/// RESP2 帧类型
#[derive(Debug, Clone, PartialEq)]
pub enum RespFrame {
    SimpleString(String),
    Error(String),
    Integer(i64),
    BulkString(Option<Vec<u8>>),
    Array(Option<Vec<RespFrame>>),
}

impl RespFrame {
    pub fn ok() -> Self {
        RespFrame::SimpleString("OK".to_string())
    }

    pub fn pong() -> Self {
        RespFrame::SimpleString("PONG".to_string())
    }

    pub fn null() -> Self {
        RespFrame::BulkString(None)
    }

    pub fn error(msg: impl Into<String>) -> Self {
        RespFrame::Error(msg.into())
    }

    pub fn integer(n: i64) -> Self {
        RespFrame::Integer(n)
    }

    pub fn bulk(data: Vec<u8>) -> Self {
        RespFrame::BulkString(Some(data))
    }

    pub fn array(frames: Vec<RespFrame>) -> Self {
        RespFrame::Array(Some(frames))
    }

    /// 序列化为 RESP2 字节格式
    pub fn serialize(&self) -> Vec<u8> {
        match self {
            RespFrame::SimpleString(s) => {
                let mut out = Vec::with_capacity(s.len() + 3);
                out.push(b'+');
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\r\n");
                out
            }
            RespFrame::Error(s) => {
                let mut out = Vec::with_capacity(s.len() + 3);
                out.push(b'-');
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\r\n");
                out
            }
            RespFrame::Integer(n) => {
                let s = n.to_string();
                let mut out = Vec::with_capacity(s.len() + 3);
                out.push(b':');
                out.extend_from_slice(s.as_bytes());
                out.extend_from_slice(b"\r\n");
                out
            }
            RespFrame::BulkString(Some(data)) => {
                let len_str = data.len().to_string();
                let mut out = Vec::with_capacity(len_str.len() + data.len() + 5);
                out.push(b'$');
                out.extend_from_slice(len_str.as_bytes());
                out.extend_from_slice(b"\r\n");
                out.extend_from_slice(data);
                out.extend_from_slice(b"\r\n");
                out
            }
            RespFrame::BulkString(None) => {
                b"$-1\r\n".to_vec()
            }
            RespFrame::Array(Some(arr)) => {
                let len_str = arr.len().to_string();
                let mut out = Vec::with_capacity(len_str.len() + 3);
                out.push(b'*');
                out.extend_from_slice(len_str.as_bytes());
                out.extend_from_slice(b"\r\n");
                for frame in arr {
                    out.extend_from_slice(&frame.serialize());
                }
                out
            }
            RespFrame::Array(None) => {
                b"*-1\r\n".to_vec()
            }
        }
    }
}